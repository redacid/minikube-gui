//! kubectl and minikube on this computer: what is installed, what can be, and installing it.
use crate::config::Config;
use crate::images::human_size;
use crate::ops;
use crate::run::{Runner, capture};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// A folder where the system looks for commands.
pub struct SearchDir {
    pub path: PathBuf,
    /// Which of our tools it holds.
    pub tools: Vec<Tool>,
    /// Installing there needs no password.
    pub own: bool,
}

impl SearchDir {
    pub fn note(&self) -> String {
        let system = ["/usr/bin", "/usr/sbin", "/bin", "/sbin"].iter().any(|d| Path::new(d) == self.path);
        let mut notes = vec![match self.own {
            true => "only for you, no password",
            false if system => "managed by system packages, asks for a password",
            false => "asks for a password",
        }
        .to_string()];
        if !self.tools.is_empty() {
            notes.push(format!("has {}", self.tools.iter().map(|t| t.name()).collect::<Vec<_>>().join(" and ")));
        }
        notes.join(", ")
    }
}

/// The folders of PATH in search order: the first one that has a command wins.
pub fn search_dirs() -> Vec<SearchDir> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut seen = vec![];
    let mut dirs = vec![];
    for path in std::env::split_paths(&path).filter(|p| p.is_absolute()) {
        // /bin is usually a link to /usr/bin.
        let real = path.canonicalize().unwrap_or_else(|_| path.clone());
        if !seen.contains(&real) {
            seen.push(real);
            let tools = TOOLS.into_iter().filter(|t| path.join(t.name()).is_file()).collect();
            dirs.push(SearchDir { tools, own: is_own(&path), path });
        }
    }
    dirs
}

/// Why commands installed into `dir` would not be the ones used.
pub fn dir_warnings(dirs: &[SearchDir], dir: &str) -> Vec<String> {
    let dir = expand(dir);
    let real = dir.canonicalize().unwrap_or_else(|_| dir.clone());
    let Some(at) = dirs.iter().position(|d| d.path == dir || d.path == real) else {
        return vec![format!("{} is not searched for commands: add it to PATH", short(&dir))];
    };
    let earlier = dirs[..at].iter().flat_map(|d| d.tools.iter().map(move |t| (d, t)));
    earlier.map(|(d, t)| format!("{} from {} is found first and stays in use", t.name(), short(&d.path))).collect()
}

/// Replaces a leading `~/` with the home folder.
pub fn expand(dir: &str) -> PathBuf {
    match (dir.strip_prefix("~/"), std::env::home_dir()) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => dir.into(),
    }
}

/// A path for people: the home folder as `~`. `expand` turns it back.
pub fn short(path: &Path) -> String {
    match std::env::home_dir().and_then(|home| Some(path.strip_prefix(home).ok()?.to_path_buf())) {
        Some(rest) if !rest.as_os_str().is_empty() => format!("~/{}", rest.display()),
        _ => path.display().to_string(),
    }
}

/// Whether this user owns the folder, or the closest existing one above it, and may write there.
pub fn is_own(dir: &Path) -> bool {
    let me = std::fs::metadata("/proc/self").map(|m| m.uid());
    let found = dir.ancestors().find_map(|d| std::fs::metadata(d).ok());
    matches!((me, found), (Ok(me), Some(m)) if me == 0 || (m.uid() == me && m.mode() & 0o200 != 0))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tool {
    Kubectl,
    Minikube,
}

pub const TOOLS: [Tool; 2] = [Tool::Kubectl, Tool::Minikube];

impl Tool {
    pub fn name(self) -> &'static str {
        match self {
            Self::Kubectl => "kubectl",
            Self::Minikube => "minikube",
        }
    }

    fn url(self, version: &str) -> String {
        match self {
            Self::Kubectl => format!("https://dl.k8s.io/release/v{version}/bin/linux/amd64/kubectl"),
            Self::Minikube => {
                format!("https://storage.googleapis.com/minikube/releases/v{version}/minikube-linux-amd64")
            }
        }
    }

    /// Published stable versions, newest first.
    pub fn available(self) -> Result<Vec<String>> {
        let (url, field, prefix, oldest) = match self {
            // Older kubectl has no SHA-256 checksum to verify.
            Self::Kubectl => {
                let url = "https://api.github.com/repos/kubernetes/kubernetes/git/matching-refs/tags/v1.";
                (url, "ref", "refs/tags/v", (1, 16, 0))
            }
            Self::Minikube => ("https://storage.googleapis.com/minikube/releases.json", "name", "v", (1, 0, 0)),
        };
        let list: Vec<Value> = serde_json::from_str(&fetch(url)?).context("reading the version list")?;
        let names = list.iter().filter_map(|v| v[field].as_str()?.strip_prefix(prefix));
        let mut versions: Vec<_> = names.filter_map(parse).filter(|v| *v >= oldest).collect();
        versions.sort_unstable_by(|a, b| b.cmp(a));
        ensure!(!versions.is_empty(), "the version list is empty");
        Ok(versions.into_iter().map(|(a, b, c)| format!("{a}.{b}.{c}")).collect())
    }

    fn latest(self) -> Result<String> {
        match self {
            Self::Kubectl => clean(&fetch("https://dl.k8s.io/release/stable.txt")?),
            Self::Minikube => Ok(self.available()?.remove(0)),
        }
    }

    pub fn version_of(self, path: &Path) -> Result<String> {
        let path = path.to_str().context("path is not UTF-8")?;
        let (args, pointer): (&[&str], _) = match self {
            Self::Kubectl => (&["version", "--client", "-o", "json"], "/clientVersion/gitVersion"),
            Self::Minikube => (&["version", "-o", "json"], "/minikubeVersion"),
        };
        let out: Value = serde_json::from_str(&capture(path, args)?)?;
        clean(out.pointer(pointer).and_then(Value::as_str).context("no version in the output")?)
    }
}

pub struct ToolInfo {
    pub tool: Tool,
    /// Every copy in PATH; the first one is used.
    pub copies: Vec<(PathBuf, String)>,
    pub available: Result<Vec<String>, String>,
    /// Kubernetes version of the cluster, or of the settings if there is none.
    pub cluster: String,
}

impl ToolInfo {
    pub fn version(&self) -> Option<&str> {
        self.copies.first().map(|(_, version)| version.as_str())
    }

    /// Versions containing the typed text. All of them once it is a complete version.
    pub fn matching(&self, typed: &str) -> Vec<&str> {
        let all: Vec<&str> = self.available.iter().flatten().map(String::as_str).collect();
        if all.contains(&typed) { all } else { all.into_iter().filter(|v| v.starts_with(typed)).collect() }
    }

    /// Why `version` may not suit the cluster.
    pub fn warning(&self, version: &str) -> Option<String> {
        let ((_, own, _), (_, cluster, _)) = (parse(version)?, parse(&self.cluster)?);
        (self.tool == Tool::Kubectl && own.abs_diff(cluster) > 1).then(|| {
            let range = format!("1.{} to 1.{}", cluster.saturating_sub(1), cluster + 1);
            format!("Kubernetes {} supports kubectl {range}", self.cluster)
        })
    }
}

pub fn read(cfg: &Config) -> Vec<ToolInfo> {
    let profile = ops::profile_config(&cfg.profile).unwrap_or_default();
    let cluster = profile["KubernetesConfig"]["KubernetesVersion"].as_str().unwrap_or(&cfg.kubernetes_version);
    let cluster = cluster.trim_start_matches('v');
    std::thread::scope(|s| {
        let jobs = TOOLS.map(|tool| {
            s.spawn(move || ToolInfo {
                tool,
                copies: copies(tool),
                available: tool.available().map_err(|e| format!("{e:#}")),
                cluster: cluster.to_string(),
            })
        });
        jobs.into_iter().map(|j| j.join().expect("reading tools does not panic")).collect()
    })
}

fn copies(tool: Tool) -> Vec<(PathBuf, String)> {
    let mut seen = vec![];
    for file in search_dirs().iter().filter(|d| d.tools.contains(&tool)).map(|d| d.path.join(tool.name())) {
        let real = file.canonicalize().unwrap_or_else(|_| file.clone());
        if !seen.iter().any(|(_, r)| *r == real) {
            seen.push((file, real));
        }
    }
    let version = |file: &Path| tool.version_of(file).unwrap_or_else(|_| "unknown version".into());
    seen.into_iter().map(|(file, _)| (file.clone(), version(&file))).collect()
}

/// Installs the given versions with one password prompt. A version is a number or `latest`.
pub fn install(cfg: &Config, r: &Runner, wanted: &[(Tool, String)]) -> Result<()> {
    let target = expand(&cfg.install_dir);
    let dir = PathBuf::from(capture("mktemp", &["-d"])?);
    let result = (|| {
        let mut args = vec!["-D".to_string(), "-m".into(), "755".into(), "-t".into()];
        args.push(target.to_str().context("install folder is not UTF-8")?.into());
        let mut versions = vec![];
        for (tool, version) in wanted {
            let version = if version == "latest" { tool.latest()? } else { clean(version)? };
            args.push(download(r, *tool, &version, &dir)?);
            versions.push((*tool, version));
        }
        if is_own(&target) { r.run("install", &args)? } else { r.run_root("install", &args)? }
        for (tool, version) in versions {
            let file = target.join(tool.name());
            // Very old releases cannot print their version as JSON; the checksum was right anyway.
            if let Ok(installed) = tool.version_of(&file) {
                ensure!(installed == version, "{} reports version {installed} instead of {version}", short(&file));
            }
            r.log(format!("{} {version} is in {}", tool.name(), short(&file)));
        }
        for warning in dir_warnings(&search_dirs(), &cfg.install_dir) {
            r.log(format!("WARNING: {warning}"));
        }
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(dir);
    result
}

/// Downloads into `dir` and checks the published SHA-256.
fn download(r: &Runner, tool: Tool, version: &str, dir: &Path) -> Result<String> {
    let url = tool.url(version);
    let sum = fetch(&format!("{url}.sha256")).with_context(|| format!("{} {version} is not available", tool.name()))?;
    let sum = sum.split_whitespace().next().context("empty checksum")?;
    let file = dir.join(tool.name()).to_str().context("path is not UTF-8")?.to_string();
    r.run("curl", &["-fsSL", &url, "-o", &file])?;
    r.run_with_input("sha256sum", &["-c", "-"], Some(&format!("{sum}  {file}\n")))?;
    Ok(file)
}

/// A file of a release in our repository on GitHub.
#[derive(Clone, Debug, PartialEq)]
pub struct Asset {
    pub url: String,
    pub sha256: String,
    pub size: u64,
}

impl Asset {
    /// `None` for anything unexpected: the name becomes a file name.
    pub fn find(release: &Value, suffix: &str) -> Option<Self> {
        let tag = release["tag_name"].as_str()?;
        let asset = release["assets"].as_array()?.iter().find(|a| a["name"].as_str().is_some_and(|n| n.ends_with(suffix)))?;
        let url = asset["browser_download_url"].as_str()?;
        let file = url.strip_prefix(&format!("https://github.com/{}/releases/download/{tag}/", env!("MKCTL_REPO")))?;
        let sha256 = asset["digest"].as_str()?.strip_prefix("sha256:")?;
        let plain = file.chars().all(|c| c.is_ascii_alphanumeric() || "-._".contains(c)) && !file.starts_with('.');
        (plain && sha256.len() == 64 && sha256.chars().all(|c| c.is_ascii_hexdigit())).then(|| Self {
            url: url.into(),
            sha256: sha256.into(),
            size: asset["size"].as_u64().unwrap_or(0),
        })
    }

    pub fn name(&self) -> &str {
        self.url.rsplit('/').next().unwrap_or_default()
    }

    /// Whether `file` is this one.
    pub fn is(&self, file: &Path) -> Result<bool> {
        let out = capture("sha256sum", &["--", file.to_str().context("path is not UTF-8")?])?;
        // A backslash in front marks an escaped file name.
        Ok(out.trim_start_matches('\\').split_whitespace().next() == Some(&self.sha256))
    }

    pub fn download(&self, r: &Runner, to: &Path) -> Result<()> {
        r.log(format!("Downloading {}, {}", self.name(), human_size(self.size)));
        r.run("curl", &["-fsSL", &self.url, "-o", to.to_str().context("path is not UTF-8")?])?;
        ensure!(self.is(to)?, "the checksum of the downloaded {} is wrong, try again", self.name());
        r.log("The checksum is right");
        Ok(())
    }
}

pub fn fetch(url: &str) -> Result<String> {
    capture("curl", &["-fsSL", "--max-time", "20", url])
}

/// The number without `v`. Rejects anything that could change the download address.
pub fn clean(version: &str) -> Result<String> {
    let version = version.trim().trim_start_matches('v');
    let (number, suffix) = version.split_once('-').unwrap_or((version, ""));
    let plain = suffix.chars().all(|c| c.is_ascii_alphanumeric() || c == '.');
    ensure!(parse(number).is_some() && plain, "{version:?} is not a version such as 1.37.3");
    Ok(version.to_string())
}

/// A stable version as numbers.
pub fn parse(version: &str) -> Option<(u32, u32, u32)> {
    let mut parts = version.split('.').map(|p| p.parse().ok());
    let v = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(v)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn sample(tool: Tool) -> ToolInfo {
        ToolInfo {
            tool,
            copies: vec![("/usr/local/bin/x".into(), "1.37.3".into())],
            available: Ok(["1.38.0", "1.37.3", "1.37.2", "1.35.1"].map(String::from).into()),
            cluster: "1.37.3".into(),
        }
    }

    #[test]
    fn earlier_folders_win() {
        let dir = |path: &str, tools: &[Tool]| SearchDir { path: path.into(), tools: tools.to_vec(), own: false };
        let dirs = [dir("/a", &[]), dir("/b", &[Tool::Kubectl]), dir("/c", &TOOLS)];
        assert!(dir_warnings(&dirs, "/a").is_empty() && dir_warnings(&dirs, "/b").is_empty());
        assert_eq!(dir_warnings(&dirs, "/c"), ["kubectl from /b is found first and stays in use"]);
        assert!(dir_warnings(&dirs, "/d")[0].contains("add it to PATH"));
        assert_eq!(dirs[2].note(), "asks for a password, has kubectl and minikube");
    }

    #[test]
    fn home_is_shown_as_a_tilde() {
        let file = std::env::home_dir().unwrap().join("bin/x");
        assert_eq!((short(&file).as_str(), expand("~/bin/x")), ("~/bin/x", file));
        assert_eq!(short(Path::new("/usr/local/bin")), "/usr/local/bin");
    }

    #[test]
    fn versions_are_checked() {
        assert_eq!(clean("v1.37.3\n").unwrap(), "1.37.3");
        assert_eq!(clean("1.39.0-beta.0").unwrap(), "1.39.0-beta.0");
        for bad in ["", "1.37", "latest", "1.2.3/../x", "1.2.3-a/b", "1.2.3.4"] {
            assert!(clean(bad).is_err(), "{bad}");
        }
        assert!(parse("1.10.0") > parse("1.9.9"));
    }

    #[test]
    fn typing_narrows_the_list() {
        let info = sample(Tool::Kubectl);
        assert_eq!(info.matching("1.37"), ["1.37.3", "1.37.2"]);
        assert_eq!(info.matching("1.37.2").len(), 4);
    }

    #[test]
    fn only_distant_kubectl_is_warned_about() {
        assert!(sample(Tool::Kubectl).warning("1.38.0").is_none());
        assert!(sample(Tool::Kubectl).warning("1.35.1").unwrap().contains("1.36 to 1.38"));
        assert!(sample(Tool::Minikube).warning("1.35.1").is_none());
    }
}
