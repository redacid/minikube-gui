use crate::ai;
use crate::longhorn;
use crate::storage::{self, StorageClass};
use crate::vm_image;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

pub const INGRESS_DNS_KINDS: &[&str] = &["patched", "native"];

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub profile: String,
    pub kubernetes_version: String,
    pub memory: String,
    pub cpus: u32,
    pub disk_gb: u64,
    pub driver: String,
    pub container_runtime: String,
    pub cni: String,
    /// `standard`, `patched` (ours) or `own`, which is `iso_url`.
    pub vm_image: String,
    pub iso_url: String,
    pub extra_start_args: Vec<String>,
    /// Domains the host resolves through the in-cluster ingress DNS.
    pub domains: Vec<String>,
    /// `patched` (ours) or `native` (the `ingress-dns` addon of minikube).
    pub ingress_dns: String,
    /// Version of metrics-server, or `latest`.
    pub metrics_server: String,
    /// Enabled in addition to `ingress`, which the DNS setup depends on.
    pub addons: Vec<String>,
    pub service_account: String,
    pub token_duration: String,
    pub token_file: PathBuf,
    /// Where kubectl, minikube and other tools are installed: an absolute path, or one starting with `~/`.
    pub install_dir: String,
    /// Look for a new version of mkctl at the start of the window or the text interface, and every hour.
    pub check_updates: bool,
    /// For more requests to GitHub than it allows without one. A secret: never print it.
    pub github_token: String,
    /// Who answers in the assistant, see `ai::PROVIDERS`.
    pub ai_provider: String,
    /// Empty for the default of the provider.
    pub ai_model: String,
    /// Address of the API, empty for the official one.
    pub ai_url: String,
    /// Key of the API. A secret: never print it.
    pub ai_key: String,
    pub storage_classes: Vec<StorageClass>,
    /// Install Longhorn as a part of `deploy`.
    pub longhorn: bool,
    /// Version of Longhorn, or `latest`.
    pub longhorn_version: String,
    /// Folder on the nodes where Longhorn keeps the volumes.
    pub longhorn_data_path: String,
    /// Copies of each volume, on different nodes.
    pub longhorn_replicas: u32,
    /// `Delete` or `Retain`.
    pub longhorn_reclaim: String,
    /// Make the class of Longhorn the default.
    pub longhorn_default: bool,
    /// Any other `minikube start` flags, by name without the dashes.
    pub flags: BTreeMap<String, Value>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            profile: "minikube".into(),
            kubernetes_version: "1.37.3".into(),
            memory: "16G".into(),
            cpus: 8,
            disk_gb: 30,
            driver: "kvm2".into(),
            container_runtime: "containerd".into(),
            cni: "flannel".into(),
            vm_image: "standard".into(),
            iso_url: String::new(),
            extra_start_args: vec![],
            domains: vec!["minikube".into(), "local.domain".into()],
            ingress_dns: "patched".into(),
            metrics_server: "latest".into(),
            addons: ["default-storageclass", "volumesnapshots", "csi-hostpath-driver", "storage-provisioner"]
                .map(String::from)
                .to_vec(),
            service_account: "mkctl-admin".into(),
            token_duration: "8760h".into(),
            token_file: "sa-token.txt".into(),
            install_dir: "/usr/local/bin".into(),
            check_updates: true,
            github_token: String::new(),
            ai_provider: "claude".into(),
            ai_model: String::new(),
            ai_url: String::new(),
            ai_key: String::new(),
            storage_classes: storage::defaults(),
            longhorn: false,
            longhorn_version: longhorn::VERSION.into(),
            longhorn_data_path: "/data/longhorn".into(),
            longhorn_replicas: 1,
            longhorn_reclaim: "Delete".into(),
            longhorn_default: false,
            flags: BTreeMap::new(),
        }
    }
}

/// Letters, digits, `-` and `.`, starting with a letter or digit. These values end up in
/// command arguments, YAML and root-owned file names.
pub fn is_dns_name(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_alphanumeric())
        && !s.contains("..")
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
}

impl Config {
    /// Explicit path, else the user's own settings, else defaults. Never a file in the current folder:
    /// it may come from someone else, and the settings choose the VM image and the programs to run.
    pub fn load(explicit: Option<&Path>) -> Result<Self> {
        let path = explicit.map(Path::to_path_buf).or_else(|| user_path().filter(|p| p.exists()));
        let Some(path) = path else {
            crate::github::set_token("");
            return Ok(Self::default());
        };
        let text = std::fs::read_to_string(&path).with_context(|| format!("reading {}", crate::tools::short(&path)))?;
        let cfg = Self::parse(&text).with_context(|| format!("in {}", crate::tools::short(&path)))?;
        crate::github::set_token(&cfg.github_token);
        Ok(cfg)
    }

    /// Where `save` writes: the explicit path, or the user's own settings.
    pub fn save_path(explicit: Option<&Path>) -> Result<PathBuf> {
        explicit.map(Path::to_path_buf).or_else(user_path).context("home directory is unknown")
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        self.validate()?;
        // Private, because docker-env may hold proxy credentials, and there may be a token.
        let write = || write_private(path, toml::to_string(self)?);
        write().with_context(|| format!("saving {}", crate::tools::short(path)))
    }

    fn parse(text: &str) -> Result<Self> {
        let mut cfg: Self = toml::from_str(text)?;
        // Files written before there was a choice.
        if !cfg.iso_url.is_empty() && !toml::from_str::<toml::Table>(text)?.contains_key("vm_image") {
            cfg.vm_image = "own".into();
        }
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn token_path(&self) -> PathBuf {
        crate::tools::expand(&self.token_file.to_string_lossy())
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(is_dns_name(&self.profile), "invalid profile name {:?}", self.profile);
        ensure!(is_dns_name(&self.service_account), "invalid service account name {:?}", self.service_account);
        ensure!(crate::github::is_token(&self.github_token), "a GitHub token has only letters, digits and _");
        ensure!(ai::PROVIDERS.contains(&self.ai_provider.as_str()), "ai_provider is one of {}", ai::PROVIDERS.join(", "));
        ensure!(!self.ai_model.starts_with('-') && !self.ai_model.contains(char::is_whitespace), "invalid model {:?}", self.ai_model);
        ensure!(self.ai_url.is_empty() || ai::is_url(&self.ai_url), "the address of the API starts with https:// or http://");
        ensure!(ai::is_key(&self.ai_key), "the key of the API has a character that no key has");
        ensure!(is_dns_name(&self.kubernetes_version), "invalid Kubernetes version {:?}", self.kubernetes_version);
        ensure!(self.cpus > 0 && self.disk_gb > 0, "CPUs and disk size must be above zero");
        let unit = self.memory.trim_start_matches(|c: char| c.is_ascii_digit());
        ensure!(
            unit.len() < self.memory.len() && ["", "b", "k", "kb", "m", "mb", "g", "gb"].contains(&&*unit.to_lowercase()),
            "invalid memory size {:?}, use for example 16G or 8192mb",
            self.memory
        );
        ensure!(!self.token_duration.is_empty(), "token lifetime is empty");
        ensure!(!self.token_file.as_os_str().is_empty(), "token file is empty");
        ensure!(
            crate::tools::expand(&self.install_dir).is_absolute(),
            "install folder must be a full path such as /usr/local/bin or ~/.local/bin"
        );
        ensure!(
            INGRESS_DNS_KINDS.contains(&self.ingress_dns.as_str()),
            "ingress_dns is one of {}",
            INGRESS_DNS_KINDS.join(", ")
        );
        ensure!(
            vm_image::KINDS.contains(&self.vm_image.as_str()),
            "vm_image is one of {}",
            vm_image::KINDS.join(", ")
        );
        ensure!(self.vm_image != "own" || !self.iso_url.is_empty(), "choose a file or an address for your own VM image");
        // It becomes a part of an address.
        ensure!(
            self.metrics_server == "latest" || crate::tools::clean(&self.metrics_server).is_ok(),
            "metrics-server version is a number such as 0.8.0, or latest"
        );
        storage::validate(&self.storage_classes)?;
        ensure!(
            self.longhorn_version == "latest" || crate::tools::clean(&self.longhorn_version).is_ok(),
            "Longhorn version is a number such as {}, or latest",
            longhorn::VERSION
        );
        // It goes into YAML and is a folder on the nodes.
        let path = &self.longhorn_data_path;
        ensure!(
            path.len() > 1 && path.starts_with('/') && !path.contains("..")
                && path.chars().all(|c| c.is_ascii_alphanumeric() || "/-_.".contains(c)),
            "Longhorn data folder is a full path on the nodes such as /data/longhorn"
        );
        // The limit of Longhorn.
        ensure!((1..=20).contains(&self.longhorn_replicas), "Longhorn keeps from 1 to 20 copies of a volume");
        ensure!(
            storage::RECLAIM.contains(&self.longhorn_reclaim.as_str()),
            "longhorn_reclaim is one of {}",
            storage::RECLAIM.join(", ")
        );
        ensure!(
            !self.longhorn_default || !self.storage_classes.iter().any(|c| c.enabled && c.default),
            "only one storage class can be the default: the one of Longhorn or one of yours"
        );
        for d in &self.domains {
            ensure!(is_dns_name(d), "invalid domain {d:?}");
        }
        for name in self.flags.keys() {
            ensure!(
                name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') && !name.starts_with('-'),
                "invalid flag name {name:?}, write it without the leading dashes"
            );
        }
        Ok(())
    }
}

/// `$XDG_CONFIG_HOME/mkctl/config.toml`, normally under `~/.config`.
/// Written aside and renamed, so a failure cannot leave half a file.
pub fn write_private(path: &Path, content: impl AsRef<[u8]>) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let _ = std::fs::remove_file(&tmp);
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp)?;
    file.write_all(content.as_ref())?;
    file.sync_all()?;
    Ok(std::fs::rename(&tmp, path)?)
}

fn user_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute());
    Some(base.or_else(|| Some(std::env::home_dir()?.join(".config")))?.join("mkctl/config.toml"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_unsafe_and_unknown_values() {
        for bad in ["domains = ['../../etc/x']", "domains = ['a b']", "profile = '--all'", "ingress_dns = 'x'", "vm_image = 'x'", "vm_image = 'own'", "metrics_server = '../x'", "longhorn_version = '../x'", "longhorn_data_path = 'data'", "longhorn_data_path = '/a\" b'", "longhorn_replicas = 0", "longhorn_reclaim = 'x'", "profle = 'x'"] {
            assert!(Config::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn an_iso_from_older_settings_stays_in_use() {
        let kind = |text| Config::parse(text).unwrap().vm_image;
        assert_eq!(kind("iso_url = 'file:///a.iso'"), "own");
        assert_eq!(kind("vm_image = 'patched'\niso_url = 'file:///a.iso'"), "patched");
        assert_eq!(kind("iso_url = ''"), "standard");
    }

    #[test]
    fn saves_privately_and_loads_back() {
        let dir = std::env::temp_dir().join(format!("mkctl-config-{}", std::process::id()));
        let path = dir.join("new/config.toml");
        let mut cfg = Config { cpus: 3, ..Config::default() };
        cfg.flags.insert("nodes".into(), 2.into());
        cfg.flags.insert("docker-env".into(), serde_json::json!(["A=b"]));
        cfg.save(&path).unwrap();
        cfg.save(&path).unwrap();
        let mode = std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&path).unwrap().permissions());
        let loaded = Config::load(Some(&path)).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!(loaded, cfg);
        assert_eq!(mode & 0o777, 0o600);
    }
}
