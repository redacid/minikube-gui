//! What a new cluster can be made of: the versions of Kubernetes, and the VM image each choice stands for.
use crate::ops::NO_VM;
use crate::run::capture;
use crate::settings::file_path;
use crate::tools::{Asset, Tool, parse, short};
use crate::vm_image;
use anyhow::{Context, Result, ensure};
use std::collections::BTreeMap;
use std::path::Path;

type Version = (u32, u32, u32);

pub struct Offers {
    /// Published stable versions this minikube can start, newest first.
    pub kubernetes: Result<Vec<String>, String>,
    /// The newest version this minikube was released with. It starts later ones too, but does not know them.
    known: Option<Version>,
    /// File name of the image of minikube itself.
    standard: Result<String, String>,
    /// The version of minikube and the patched image for it.
    patched: Result<(String, Asset), String>,
}

/// A line about the chosen value of a setting.
#[derive(Debug, PartialEq)]
pub struct Note {
    pub text: String,
    pub warning: bool,
}

impl Offers {
    /// Slow: asks minikube and GitHub.
    pub fn read() -> Self {
        let text = |e: anyhow::Error| format!("{e:#}");
        std::thread::scope(|s| {
            let published = s.spawn(|| Tool::Kubectl.available());
            let standard = s.spawn(|| standard_image(&capture("minikube", &["start", "--help"])?));
            let patched = s.spawn(vm_image::find_patched);
            let known = capture("minikube", &["config", "defaults", "kubernetes-version"]).map(|out| known_versions(&out));
            let published = published.join().expect("reading versions does not panic");
            let known = known.unwrap_or_default();
            Self {
                kubernetes: startable(published, &known).map_err(text),
                known: known.iter().max().copied(),
                standard: standard.join().expect("reading the help does not panic").map_err(text),
                patched: patched.join().expect("reading releases does not panic").map_err(text),
            }
        })
    }

    pub fn failed(&self) -> bool {
        self.kubernetes.is_err() || self.standard.is_err() || self.patched.is_err()
    }

    /// What to say about a setting, given the values of the form.
    pub fn note(&self, key: &str, values: &BTreeMap<&'static str, String>) -> Option<Note> {
        let value = |key: &str| values.get(key).map_or("", String::as_str);
        let (text, warning) = match key {
            "kubernetes_version" => self.version_note(value(key))?,
            "vm_image" | "iso_url" => self.image_note(value("vm_image"), value("iso_url"), value("driver")),
            _ => return None,
        };
        Some(Note { text, warning })
    }

    fn version_note(&self, version: &str) -> Option<(String, bool)> {
        let list = match &self.kubernetes {
            Ok(list) => list,
            Err(e) => return Some((format!("Cannot list the versions: {e}"), true)),
        };
        if !list.iter().any(|v| v == version.trim_start_matches('v')) {
            return Some((format!("{version:?} is not a published version that this minikube can start"), true));
        }
        let (a, b, c) = self.known.filter(|known| parse(version).is_some_and(|v| v > *known))?;
        Some((format!("Kubernetes {version} is newer than {a}.{b}.{c}, the last one your minikube knows, so they were not tested together"), false))
    }

    pub fn image_note(&self, kind: &str, own: &str, driver: &str) -> (String, bool) {
        if NO_VM.contains(&driver) {
            return (format!("The {driver} driver starts no VM, so no image is used"), false);
        }
        let used = |image: String| (format!("Will be used: {image}"), false);
        match (kind, &self.standard, &self.patched) {
            ("own", ..) if own.is_empty() => ("Choose a file or type an address of your image".into(), true),
            ("own", ..) => match file_path(own) {
                Some(file) if !Path::new(&file).is_file() => (format!("There is no file {}", short(Path::new(&file))), true),
                Some(file) => used(short(Path::new(&file))),
                None => used(own.into()),
            },
            ("patched", _, Ok((minikube, image))) => {
                let here = vm_image::cache_file(image).exists();
                let state = if here { "already downloaded" } else { "downloaded at deploy" };
                used(format!("{}, for minikube {minikube}, {state}", image.name()))
            }
            ("patched", _, Err(e)) => (format!("Cannot tell the patched image: {e}"), true),
            (_, Ok(image), _) => used(format!("{image}, the one of minikube")),
            (_, Err(e), _) => (format!("Cannot tell the image of minikube: {e}"), true),
        }
    }
}

/// Published versions that are not too old for this minikube. Without the network, the ones minikube knows.
fn startable(published: Result<Vec<String>>, known: &[Version]) -> Result<Vec<String>> {
    let mut all = match published {
        Err(e) if known.is_empty() => return Err(e),
        published => published.unwrap_or_default().iter().filter_map(|v| parse(v)).collect::<Vec<_>>(),
    };
    all.extend(known);
    all.sort_unstable_by(|a, b| b.cmp(a));
    all.dedup();
    all.retain(|v| known.iter().min().is_none_or(|oldest| v >= oldest));
    ensure!(!all.is_empty(), "the version list is empty");
    Ok(all.into_iter().map(|(a, b, c)| format!("{a}.{b}.{c}")).collect())
}

/// From lines such as `* v1.35.1`, without previews.
fn known_versions(out: &str) -> Vec<Version> {
    out.lines().filter_map(|l| parse(l.trim_start_matches(['*', ' ', 'v']).trim_end())).collect()
}

/// minikube names its image only in the default of the option. The number may differ from its own version.
fn standard_image(help: &str) -> Result<String> {
    let default = help.split_once("--iso-url=[").and_then(|(_, rest)| rest.split([',', ']']).next());
    let name = default.and_then(|url| url.rsplit('/').next()).filter(|n| n.ends_with(".iso"));
    Ok(name.context("minikube does not tell its image")?.to_string())
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn offers() -> Offers {
        let asset = Asset { url: "https://example.test/minikube-v1.38.1-mkctl.1-amd64.iso".into(), sha256: String::new(), size: 1 };
        Offers {
            kubernetes: Ok(["1.37.3", "1.37.2", "1.35.1"].map(String::from).into()),
            known: Some((1, 35, 1)),
            standard: Ok("minikube-v1.38.0-amd64.iso".into()),
            patched: Ok(("1.38.1".into(), asset)),
        }
    }

    #[test]
    fn versions_are_published_and_not_too_old() {
        let known = known_versions("* v1.35.1\n* v1.35.0-rc.1\n* v1.28.0\n");
        assert_eq!(known, [(1, 35, 1), (1, 28, 0)]);
        let published = || Ok(["1.37.3", "1.35.1", "1.28.0", "1.27.9"].map(String::from).into());
        assert_eq!(startable(published(), &known).unwrap(), ["1.37.3", "1.35.1", "1.28.0"]);
        assert_eq!(startable(published(), &[]).unwrap().len(), 4);
        assert_eq!(startable(Err(anyhow::anyhow!("no network")), &known).unwrap(), ["1.35.1", "1.28.0"]);
        assert!(startable(Err(anyhow::anyhow!("no network")), &[]).is_err());
    }

    #[test]
    fn the_image_of_minikube_is_read_from_its_help() {
        let help = "    --iso-url=[https://a.test/iso/minikube-v1.38.0-amd64.iso,https://b.test/x.iso]:\n\tLocations";
        assert_eq!(standard_image(help).unwrap(), "minikube-v1.38.0-amd64.iso");
        assert!(standard_image("--iso-url=[]:").is_err());
    }

    #[test]
    fn notes_name_the_image_and_doubtful_versions() {
        let offers = offers();
        let image = |kind, own, driver| offers.image_note(kind, own, driver);
        assert!(image("standard", "", "kvm2").0.contains("minikube-v1.38.0-amd64.iso"));
        assert!(image("patched", "https://example.test/a.iso", "").0.contains("minikube-v1.38.1-mkctl.1-amd64.iso"));
        assert_eq!(image("own", "https://example.test/a.iso", ""), ("Will be used: https://example.test/a.iso".into(), false));
        assert!(image("own", "", "").1 && image("own", "file:///no/such.iso", "").1);
        assert!(image("patched", "", "docker").0.contains("no image"));
        assert_eq!(offers.version_note("1.35.1"), None);
        assert!(offers.version_note("1.37.3").unwrap().0.contains("newer than 1.35.1"));
        assert!(offers.version_note("1.37.99").unwrap().1);
    }
}
