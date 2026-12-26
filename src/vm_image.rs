//! The image the VMs start from: the one of minikube, the patched one from our releases, or a file of the user.
use crate::config::Config;
use crate::images::human_size;
use crate::ops::{self, NO_VM};
use crate::run::{Runner, capture};
use crate::settings::{file_path, file_url};
use crate::tools::{Tool, fetch, parse, short};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::path::Path;

pub const KINDS: &[&str] = &["standard", "patched", "own"];
/// GitHub repository with the releases of the patched images, from `.cargo/config.toml`.
const REPO: &str = env!("MKCTL_ISO_REPO");

#[derive(Debug, PartialEq)]
struct Patched {
    /// The minikube it was built for.
    version: (u32, u32, u32),
    revision: u32,
    url: String,
    sha256: String,
    size: u64,
}

impl Patched {
    fn name(&self) -> &str {
        self.url.rsplit('/').next().unwrap_or_default()
    }

    /// `None` for releases of mkctl itself and for anything unexpected: the name becomes a file name.
    fn from_release(release: &Value) -> Option<Self> {
        let tag = release["tag_name"].as_str()?;
        let (version, revision) = tag.strip_prefix("iso-v")?.rsplit_once('-')?;
        let asset = release["assets"].as_array()?.iter().find(|a| a["name"].as_str().is_some_and(|n| n.ends_with(".iso")))?;
        let url = asset["browser_download_url"].as_str()?;
        let file = url.strip_prefix(&format!("https://github.com/{REPO}/releases/download/{tag}/"))?;
        let sha256 = asset["digest"].as_str()?.strip_prefix("sha256:")?;
        let plain = file.chars().all(|c| c.is_ascii_alphanumeric() || "-._".contains(c)) && !file.starts_with('.');
        (plain && sha256.len() == 64 && sha256.chars().all(|c| c.is_ascii_hexdigit())).then_some(Self {
            version: parse(version)?,
            revision: revision.parse().ok()?,
            url: url.into(),
            sha256: sha256.into(),
            size: asset["size"].as_u64().unwrap_or(0),
        })
    }
}

/// The image for exactly this minikube, or else for the newest patch version of the same minor one, whose image
/// differs only in fixes. Of several revisions the newest.
fn choose(images: Vec<Patched>, (major, minor, patch): (u32, u32, u32)) -> Option<Patched> {
    let same_minor = images.into_iter().filter(|i| (i.version.0, i.version.1) == (major, minor));
    same_minor.max_by_key(|i| (i.version.2 == patch, i.version.2, i.revision))
}

/// What `minikube start` gets as `--iso-url`; empty for its own image. Downloads and verifies the patched one.
pub fn prepare(cfg: &Config, r: &Runner) -> Result<String> {
    match cfg.vm_image.as_str() {
        "own" => Ok(cfg.iso_url.clone()),
        "patched" if NO_VM.contains(&cfg.driver.as_str()) => {
            r.log(format!("The {} driver starts no VM, so the patched VM image is not used", cfg.driver));
            Ok(String::new())
        }
        "patched" => patched(r),
        _ => Ok(String::new()),
    }
}

fn patched(r: &Runner) -> Result<String> {
    let minikube = Tool::Minikube.version_of(Path::new("minikube"))?;
    let version = parse(minikube.split('-').next().unwrap_or_default()).context("unexpected version of minikube")?;
    let list = fetch(&format!("https://api.github.com/repos/{REPO}/releases?per_page=100"));
    let list: Vec<Value> = serde_json::from_str(&list.context("cannot list the patched VM images")?)?;
    let images: Vec<_> = list.iter().filter_map(Patched::from_release).collect();
    let mut offered: Vec<_> = images.iter().map(|i| i.version).collect();
    offered.sort_unstable_by(|a, b| b.cmp(a));
    offered.dedup();
    let image = choose(images, version).with_context(|| {
        let offered: Vec<_> = offered.iter().map(|(a, b, c)| format!("{a}.{b}.{c}")).collect();
        format!(
            "there is no patched VM image for minikube {minikube}, only for {}. Install one of these versions, or choose the \
             standard image",
            offered.join(", ")
        )
    })?;
    r.log(format!("Patched VM image for minikube {minikube}: {}", image.name()));

    // minikube looks here by the file name before it downloads, and does not verify images that are not its own.
    let dir = ops::minikube_home().join("cache/iso/amd64");
    let file = dir.join(image.name());
    let sum = |path: &Path| -> Result<String> {
        let out = capture("sha256sum", &["--", path.to_str().context("path is not UTF-8")?])?;
        // A backslash in front marks an escaped file name.
        Ok(out.trim_start_matches('\\').split_whitespace().next().unwrap_or_default().to_string())
    };
    if file.exists() && sum(&file)? == image.sha256 {
        r.log(format!("Already downloaded to {}, the checksum is right", short(&file)));
        return Ok(image.url);
    }
    std::fs::create_dir_all(&dir)?;
    let part = dir.join(format!("{}.{}.part", image.name(), std::process::id()));
    let result = (|| {
        r.log(format!("Downloading {}, this can take a few minutes", human_size(image.size)));
        r.run("curl", &["-fsSL", &image.url, "-o", part.to_str().context("path is not UTF-8")?])?;
        ensure!(sum(&part)? == image.sha256, "the checksum of the downloaded VM image is wrong, try again");
        r.log("The checksum is right");
        Ok(std::fs::rename(&part, &file)?)
    })();
    let _ = std::fs::remove_file(&part);
    result.map(|()| image.url)
}

/// Address of the image the primary VM was created from, empty if there is no VM. The profile alone can be wrong:
/// every plain `minikube start` writes the standard image there. New nodes start from what the profile says.
fn address<'a>(machine: &'a Value, profile: &'a Value) -> &'a str {
    if NO_VM.contains(&profile["Driver"].as_str().unwrap_or_default()) {
        return "";
    }
    machine["Driver"]["Boot2DockerURL"].as_str().or_else(|| profile["MinikubeISO"].as_str()).unwrap_or_default()
}

fn base(url: &str) -> &str {
    url.rsplit('/').next().unwrap_or_default()
}

/// File name of the image, for people.
pub fn name(machine: &Value, profile: &Value) -> String {
    base(address(machine, profile)).replace("%20", " ")
}

/// Image to give to minikube for this cluster. If the local copy is gone, the address it came from, if known.
pub fn of_cluster(machine: &Value, profile: &Value) -> Result<String> {
    let image = address(machine, profile);
    let Some(file) = file_path(image).filter(|f| !Path::new(f).exists()) else { return Ok(image.into()) };
    let source = profile["MinikubeISO"].as_str().unwrap_or_default();
    ensure!(
        base(source) == base(image) && file_path(source).is_none(),
        "the VM image of this cluster is gone, put it back: {}",
        short(Path::new(&file))
    );
    Ok(source.into())
}

/// Applies the command line option: a kind, or the address or path of an image.
pub fn set(cfg: &mut Config, image: &str) -> Result<()> {
    if KINDS.contains(&image) {
        cfg.vm_image = image.into();
    } else {
        cfg.vm_image = "own".into();
        cfg.iso_url = if image.contains("://") {
            image.into()
        } else {
            let path = std::fs::canonicalize(image).with_context(|| format!("VM image {image:?}"))?;
            file_url(path.to_str().context("path is not UTF-8")?)
        };
    }
    cfg.validate()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn release(tag: &str, file: &str, digest: &str) -> Value {
        let url = format!("https://github.com/{REPO}/releases/download/{tag}/{file}");
        json!({"tag_name": tag, "assets": [
            {"name": format!("{file}.sha256"), "browser_download_url": "x", "digest": "sha256:0"},
            {"name": file, "browser_download_url": url, "digest": digest, "size": 5},
        ]})
    }

    #[test]
    fn only_expected_releases_are_images() {
        let good = format!("sha256:{}", "a1".repeat(32));
        let image = Patched::from_release(&release("iso-v1.38.1-2", "minikube-v1.38.1.iso", &good)).unwrap();
        assert_eq!((image.version, image.revision, image.name()), ((1, 38, 1), 2, "minikube-v1.38.1.iso"));
        assert_eq!(image.sha256, "a1".repeat(32));
        for (tag, file, digest) in [
            ("v0.1.1", "a.iso", good.as_str()),
            ("iso-v1.38-1", "a.iso", &good),
            ("iso-v1.38.1-1", "../../a.iso", &good),
            ("iso-v1.38.1-1", ".iso", &good),
            ("iso-v1.38.1-1", "a.iso", "sha256:abc"),
            ("iso-v1.38.1-1", "a.iso", "md5:abc"),
        ] {
            assert!(Patched::from_release(&release(tag, file, digest)).is_none(), "{tag} {file} {digest}");
        }
        let mut elsewhere = release("iso-v1.38.1-1", "a.iso", &good);
        elsewhere["assets"][1]["browser_download_url"] = "https://example.test/a.iso".into();
        assert!(Patched::from_release(&elsewhere).is_none());
    }

    #[test]
    fn the_image_follows_the_version_of_minikube() {
        let image = |version, revision| Patched { version, revision, url: String::new(), sha256: String::new(), size: 0 };
        let pick = |version| {
            let all = vec![image((1, 38, 1), 1), image((1, 38, 1), 2), image((1, 38, 3), 1), image((1, 39, 0), 1)];
            choose(all, version).map(|i| (i.version, i.revision))
        };
        assert_eq!(pick((1, 38, 1)), Some(((1, 38, 1), 2)));
        assert_eq!(pick((1, 38, 0)), Some(((1, 38, 3), 1)));
        assert_eq!(pick((1, 39, 0)), Some(((1, 39, 0), 1)));
        assert_eq!(pick((1, 40, 0)), None);
    }

    #[test]
    fn a_cluster_keeps_its_image() {
        let here = file_url(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"));
        let machine = |url: &str| json!({"Driver": {"Boot2DockerURL": url}});
        let profile = |iso: &str| json!({"Driver": "kvm2", "MinikubeISO": iso});
        let standard = profile("https://example.test/standard.iso");
        assert_eq!(of_cluster(&machine(&here), &standard).unwrap(), here);
        assert_eq!(name(&machine("file:///x/my%20own.iso"), &standard), "my own.iso");
        // The local copy is gone: downloaded again only if the profile still names the same image.
        let error = of_cluster(&machine("file:///none/ours.iso"), &standard).unwrap_err().to_string();
        assert!(error.contains("/none/ours.iso"), "{error}");
        let ours = "https://example.test/ours.iso";
        assert_eq!(of_cluster(&machine("file:///none/ours.iso"), &profile(ours)).unwrap(), ours);
        assert_eq!(of_cluster(&Value::Null, &json!({"Driver": "docker", "MinikubeISO": ours})).unwrap(), "");
    }

    #[test]
    fn the_option_takes_a_kind_an_address_or_a_file() {
        let mut cfg = Config::default();
        set(&mut cfg, "patched").unwrap();
        assert_eq!((cfg.vm_image.as_str(), cfg.iso_url.as_str()), ("patched", ""));
        set(&mut cfg, "https://example.test/a.iso").unwrap();
        assert_eq!((cfg.vm_image.as_str(), cfg.iso_url.as_str()), ("own", "https://example.test/a.iso"));
        set(&mut cfg, concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml")).unwrap();
        assert!(cfg.iso_url.starts_with("file:///") && cfg.iso_url.ends_with("/Cargo.toml"));
        assert!(set(&mut cfg, "no-such-file.iso").is_err());
    }
}
