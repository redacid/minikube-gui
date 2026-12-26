//! New versions of mkctl itself: finding, verifying and installing them.
use crate::github;
use crate::run::{Runner, capture};
use crate::tools::{Asset, is_own, parse, short};
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

/// A published version newer than this one.
#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    /// Page with the list of changes.
    pub page: String,
    assets: Vec<(Package, Asset)>,
}

/// How this copy was installed, and so how it is replaced.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Package {
    Deb,
    Rpm,
    /// A single file from the archive.
    #[default]
    File,
}

impl Package {
    /// End of the name of its file in a release. Releases are built only for x86_64.
    fn suffix(self) -> &'static str {
        match self {
            Self::Deb => "_amd64.deb",
            Self::Rpm => ".x86_64.rpm",
            Self::File => "-linux-x86_64.tar.gz",
        }
    }

    fn of(exe: &Path) -> Self {
        let owner = |program, args: &[&str]| capture(program, &[args, &[&exe.to_string_lossy()]].concat()).unwrap_or_default();
        if owner("dpkg-query", &["-S"]).starts_with("mkctl:") {
            Self::Deb
        } else if owner("rpm", &["-qf", "--qf", "%{NAME}"]) == "mkctl" {
            Self::Rpm
        } else {
            Self::File
        }
    }
}

/// The file of this program. Linux marks the path of a running program that was replaced, by us or by the system.
pub fn exe() -> Result<PathBuf> {
    let path = std::env::current_exe()?;
    let replaced = path.to_str().and_then(|p| p.strip_suffix(" (deleted)")).map(PathBuf::from);
    Ok(replaced.filter(|_| !path.exists()).unwrap_or(path))
}

/// How the running copy was installed. Asks the package managers.
pub fn installed_as() -> Result<Package> {
    Ok(Package::of(&exe()?))
}

/// The newest version, if it is newer than this one.
pub fn check() -> Result<Option<Release>> {
    let list = github::get(concat!("repos/", env!("MKCTL_REPO"), "/releases?per_page=100"));
    let list: Vec<Value> = serde_json::from_str(&list.context("cannot check for a new version of mkctl")?)?;
    Ok(newest(&list, CURRENT))
}

/// The same repository also has releases of VM images; their tags do not parse as a version.
fn newest(list: &[Value], current: &str) -> Option<Release> {
    let version = |r: &Value| parse(r["tag_name"].as_str()?.strip_prefix('v')?);
    let stable = list.iter().filter(|r| r["draft"] != true && r["prerelease"] != true);
    let (version, release) = stable.filter_map(|r| Some((version(r)?, r))).max_by_key(|(v, _)| *v)?;
    let assets = [Package::Deb, Package::Rpm, Package::File];
    (Some(version) > parse(current)).then(|| Release {
        version: format!("{}.{}.{}", version.0, version.1, version.2),
        page: format!("https://github.com/{}/releases/tag/{}", env!("MKCTL_REPO"), release["tag_name"].as_str().unwrap_or_default()),
        assets: assets.into_iter().filter_map(|p| Some((p, Asset::find(env!("MKCTL_REPO"), release, p.suffix())?))).collect(),
    })
}

/// What `install` does, for people.
pub fn steps(release: &Release, package: Package) -> Vec<String> {
    let file = release.asset(package).map_or("the new version".into(), |a| a.name().to_string());
    let exe = exe().unwrap_or_default();
    let mut steps = vec![format!("Download {file} from GitHub and check its SHA-256")];
    if package != Package::File || !exe.parent().is_some_and(is_own) {
        steps.push("Ask for the administrator password, unless sudo works without one".into());
    }
    steps.push(match package {
        Package::File => format!("Replace {}", short(&exe)),
        _ => "Install the package over the current one with the package manager of the system".into(),
    });
    steps.push("Settings and clusters stay as they are. The new version works after mkctl is started again".into());
    steps
}

impl Release {
    fn asset(&self, package: Package) -> Option<&Asset> {
        self.assets.iter().find(|(p, _)| *p == package).map(|(_, a)| a)
    }
}

pub fn install(r: &Runner, release: &Release) -> Result<()> {
    let exe = exe()?;
    let path = exe.to_str().context("executable path is not UTF-8")?;
    let package = Package::of(&exe);
    // cargo would take the replaced file for its own fresh build.
    ensure!(!cfg!(debug_assertions), "this is a development build: update the source code instead");
    ensure!(std::env::consts::ARCH == "x86_64", "releases are built only for x86_64: build this version from source");
    let asset = release.asset(package).with_context(|| format!("mkctl {} has no file for this system: {}", release.version, release.page))?;
    let dir = PathBuf::from(capture("mktemp", &["-d"])?);
    let result = (|| {
        let file = dir.join(asset.name());
        asset.download(r, &file)?;
        let file = file.to_str().context("path is not UTF-8")?;
        match package {
            Package::Deb => r.run_root("apt-get", &["install", "-y", file])?,
            Package::Rpm => match ["dnf", "zypper", "yum"].into_iter().find(|p| has(p)) {
                // Our packages are not signed; the checksum was verified above.
                Some("zypper") => r.run_root("zypper", &["--non-interactive", "install", "--allow-unsigned-rpm", file])?,
                Some(program) => r.run_root(program, &["install", "-y", file])?,
                None => r.run_root("rpm", &["-U", file])?,
            },
            Package::File => {
                r.run("tar", &["-xzf", file, "-C", dir.to_str().context("path is not UTF-8")?, "mkctl"])?;
                let new = dir.join("mkctl");
                // Before the working copy is gone: it may need newer system libraries.
                expect_version(&new, &release.version)?;
                let args = ["-m", "755", "-T", new.to_str().context("path is not UTF-8")?, path];
                if exe.parent().is_some_and(is_own) { r.run("install", &args)? } else { r.run_root("install", &args)? }
            }
        }
        expect_version(&exe, &release.version)
    })();
    let _ = std::fs::remove_dir_all(dir);
    result?;
    r.log(format!("mkctl {} is installed. Start mkctl again to use it", release.version));
    Ok(())
}

fn has(program: &str) -> bool {
    ["/usr/bin", "/bin"].iter().any(|d| Path::new(d).join(program).exists())
}

fn expect_version(file: &Path, version: &str) -> Result<()> {
    let found = capture(&file.to_string_lossy(), &["--version"]).context("the new version does not start")?;
    if found != format!("mkctl {version}") {
        bail!("{} reports {found:?} instead of version {version}", short(file));
    }
    Ok(())
}

/// Starts the program again as it was started, for after an update.
pub fn restart() -> Result<Command> {
    let mut command = Command::new(exe()?);
    command.args(std::env::args_os().skip(1));
    Ok(command)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use serde_json::json;

    pub fn release(version: &str) -> Release {
        newest(&[published(&format!("v{version}"))], "0.0.1").unwrap()
    }

    fn published(tag: &str) -> Value {
        let asset = |name: String| {
            let url = format!("https://github.com/{}/releases/download/{tag}/{name}", env!("MKCTL_REPO"));
            json!({"name": name, "browser_download_url": url, "digest": format!("sha256:{}", "a".repeat(64)), "size": 5})
        };
        let v = tag.trim_start_matches('v');
        let names = [format!("mkctl-{v}-1.x86_64.rpm"), format!("mkctl-{v}-linux-x86_64.tar.gz"), format!("mkctl_{v}_amd64.deb")];
        json!({"tag_name": tag, "draft": false, "prerelease": false, "assets": names.map(asset)})
    }

    #[test]
    fn only_newer_stable_versions_are_offered() {
        let mut beta = published("v3.0.0");
        beta["prerelease"] = true.into();
        // Compared as numbers, in any order, without the VM images.
        let list = [published("iso-v9.9.9-1"), published("v0.9.0"), published("v0.10.0"), beta, published("v0.2.0")];
        let found = newest(&list, "0.9.0").unwrap();
        assert_eq!(found.version, "0.10.0");
        assert_eq!(found.asset(Package::Deb).unwrap().name(), "mkctl_0.10.0_amd64.deb");
        assert_eq!(found.asset(Package::Rpm).unwrap().name(), "mkctl-0.10.0-1.x86_64.rpm");
        assert_eq!(found.asset(Package::File).unwrap().name(), "mkctl-0.10.0-linux-x86_64.tar.gz");
        assert_eq!(newest(&list, "0.10.0"), None);
        assert_eq!(newest(&list, "0.11.0"), None);
        assert_eq!(newest(&[], "0.1.0"), None);
    }

    #[test]
    fn steps_follow_the_kind_of_installation() {
        let text = |p| steps(&release("1.2.3"), p).join("\n");
        assert!(text(Package::Deb).contains("mkctl_1.2.3_amd64.deb") && text(Package::Deb).contains("password"));
        assert!(text(Package::File).contains("Replace ") && !text(Package::File).contains("package manager"));
    }
}
