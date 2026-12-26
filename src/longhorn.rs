//! Longhorn, replicated storage: its release manifest with our settings put in.
use crate::config::Config;
use crate::nodes;
use crate::ops;
use crate::run::{Runner, capture};
use crate::storage;
use crate::tools;
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::time::{Duration, Instant};

/// The storage class Longhorn keeps itself, from a ConfigMap of the manifest.
pub const CLASS: &str = "longhorn";
/// The version tried with the patched VM images.
pub const VERSION: &str = "1.13.1";
const NAMESPACE: [&str; 2] = ["-n", "longhorn-system"];
const TIMEOUT: Duration = Duration::from_secs(15 * 60);

/// What is in the cluster now.
#[derive(Default)]
pub struct Live {
    /// Empty if Longhorn is not installed.
    pub version: String,
    pub nodes: usize,
    /// Nodes without the iSCSI client. Longhorn cannot attach volumes there.
    pub no_iscsi: Vec<String>,
    pub in_vm: bool,
}

pub fn url(cfg: &Config) -> String {
    let version = cfg.longhorn_version.trim_start_matches('v');
    let release = if version == "latest" { "latest/download".into() } else { format!("download/v{version}") };
    format!("https://github.com/longhorn/longhorn/releases/{release}/longhorn.yaml")
}

pub fn read(cfg: &Config) -> Result<Live> {
    ops::ensure_running(cfg)?;
    let nodes = nodes::names(&cfg.profile)?;
    let mut no_iscsi = vec![];
    for node in &nodes {
        let check = "command -v iscsiadm || echo missing";
        if capture("minikube", &["-p", &cfg.profile, "ssh", "-n", node, "--", check])?.contains("missing") {
            no_iscsi.push(node.clone());
        }
    }
    let image = "jsonpath={.spec.template.spec.containers[0].image}";
    let get = ["--context", &cfg.profile, "get", "--ignore-not-found", "-o", image, "daemonset", "longhorn-manager"];
    let image = capture("kubectl", &[&get[..], &NAMESPACE].concat())?;
    let version = image.rsplit_once(":v").map_or("", |(_, v)| v.trim()).to_string();
    Ok(Live { version, nodes: nodes.len(), no_iscsi, in_vm: storage::in_vm(cfg) })
}

/// Why installing `wanted` cannot work, `latest` being unknown until it is downloaded.
pub fn obstacle(live: &Live, wanted: &str) -> Option<String> {
    if !live.no_iscsi.is_empty() {
        return Some(format!(
            "Longhorn needs the iSCSI client, which is missing on {}. Create the cluster with the patched VM image",
            live.no_iscsi.join(", ")
        ));
    }
    let number = |v: &str| tools::parse(v.trim_start_matches('v').split('-').next()?);
    let (old, new) = (number(&live.version)?, number(wanted)?);
    let one_step = new >= old && new.0 == old.0 && new.1 <= old.1 + 1;
    (!one_step).then(|| {
        format!("Longhorn {} cannot become {wanted}: it is upgraded one minor version at a time and never downgraded", live.version)
    })
}

/// Settings that work, but maybe not as expected.
pub fn warnings(cfg: &Config, live: &Live) -> Vec<String> {
    let mut out = vec![];
    if cfg.longhorn_replicas as usize > live.nodes {
        out.push(format!(
            "{} copies need as many nodes, the cluster has {}: volumes will work, but stay degraded",
            cfg.longhorn_replicas, live.nodes
        ));
    }
    if live.in_vm && !format!("{}/", cfg.longhorn_data_path).starts_with("/data/") {
        out.push("Only folders in /data are on the disk of the VM: volumes elsewhere can be lost when the cluster stops".into());
    }
    if cfg.longhorn_default && cfg.addons.iter().any(|a| a == "default-storageclass") {
        out.push(format!("{CLASS} is the only default until the next start: deselect the default-storageclass addon"));
    }
    out
}

/// Replaces the value of `key` in the part of the manifest that starts at `from`.
fn set(manifest: &mut String, from: &str, key: &str, value: &str) -> Result<()> {
    let wrong = || format!("this version of Longhorn has an unexpected manifest: no {key} in {from}");
    let start = manifest.find(from).with_context(wrong)?;
    let end = manifest[start..].find("\n---").map_or(manifest.len(), |i| start + i);
    let key = format!(" {key}: ");
    let at = start + manifest[start..end].find(&key).with_context(wrong)? + key.len();
    let line_end = manifest[at..].find('\n').map_or(manifest.len(), |i| at + i);
    manifest.replace_range(at..line_end, value);
    Ok(())
}

fn customize(mut manifest: String, cfg: &Config) -> Result<String> {
    let class = "\n  name: longhorn-storageclass\n";
    set(&mut manifest, class, "storageclass.kubernetes.io/is-default-class", &format!("\"{}\"", cfg.longhorn_default))?;
    set(&mut manifest, class, "reclaimPolicy", &format!("\"{}\"", cfg.longhorn_reclaim))?;
    set(&mut manifest, class, "numberOfReplicas", &format!("\"{}\"", cfg.longhorn_replicas))?;
    let more = format!(
        "|-\n    default-data-path: \"{}\"\n    default-replica-count: \"{}\"",
        cfg.longhorn_data_path, cfg.longhorn_replicas
    );
    set(&mut manifest, "\n  name: longhorn-default-setting\n", "default-setting.yaml", &more)?;
    Ok(manifest)
}

/// Whether Longhorn has made its class with our settings.
fn class_ready(cfg: &Config, class: &Value) -> bool {
    class["reclaimPolicy"] == *cfg.longhorn_reclaim
        && class["parameters"]["numberOfReplicas"] == *cfg.longhorn_replicas.to_string()
        && storage::is_default(class) == cfg.longhorn_default
}

pub fn install(cfg: &Config, r: &Runner) -> Result<()> {
    let live = read(cfg)?;
    r.log(format!("Downloading {}", url(cfg)));
    let manifest = tools::fetch(&url(cfg)).context("cannot download Longhorn")?;
    // Known only now for `latest`.
    let version = manifest.split("app.kubernetes.io/version: v").nth(1).and_then(|t| t.lines().next()).unwrap_or_default().to_string();
    if let Some(why) = obstacle(&live, &version) {
        bail!(why);
    }
    r.log(format!("Longhorn {version}"));
    warnings(cfg, &live).iter().for_each(|w| r.log(format!("WARNING: {w}")));
    ops::apply(cfg, r, &customize(manifest, cfg)?)?;

    r.log("Waiting until Longhorn is ready. The first time it downloads its images, which takes minutes");
    let status = |target: &str| {
        ops::kubectl(cfg, r, &[&NAMESPACE[..], &["rollout", "status", target, "--timeout=15m"]].concat(), None)
    };
    status("daemonset/longhorn-manager")?;
    // Longhorn creates its driver and its class itself, some time later.
    let started = Instant::now();
    loop {
        let get = ["--context", &cfg.profile, "get", "--ignore-not-found", "-o", "name", "daemonset", "longhorn-csi-plugin"];
        let driver = capture("kubectl", &[&get[..], &NAMESPACE].concat())?;
        let classes = storage::live(cfg)?;
        if !driver.is_empty() && classes.iter().any(|c| storage::name_of(c) == CLASS && class_ready(cfg, c)) {
            break;
        }
        ensure!(started.elapsed() < TIMEOUT, "Longhorn did not become ready, see: kubectl -n longhorn-system get pods");
        std::thread::sleep(Duration::from_secs(5));
    }
    status("daemonset/longhorn-csi-plugin")?;
    if cfg.longhorn_default {
        storage::only_default(cfg, r, CLASS)?;
    }
    r.log(format!("Longhorn {version} is ready: use the storage class {CLASS}"));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = r#"apiVersion: v1
kind: ConfigMap
metadata:
  name: longhorn-default-setting
data:
  default-setting.yaml: |-
    priority-class: "longhorn-critical"
---
kind: ConfigMap
metadata:
  name: longhorn-storageclass
data:
  storageclass.yaml: |
    metadata:
      annotations:
        storageclass.kubernetes.io/is-default-class: "true"
    reclaimPolicy: "Delete"
    parameters:
      numberOfReplicas: "3"
      fsType: "ext4"
---
kind: Other
reclaimPolicy: "Delete"
"#;

    #[test]
    fn settings_go_into_the_manifest() {
        let cfg = Config { longhorn_replicas: 2, longhorn_reclaim: "Retain".into(), ..Config::default() };
        let out = customize(MANIFEST.into(), &cfg).unwrap();
        for text in [
            "yaml: |-\n    default-data-path: \"/data/longhorn\"\n    default-replica-count: \"2\"\n    priority-class: \"longhorn-critical\"\n---",
            "is-default-class: \"false\"\n    reclaimPolicy: \"Retain\"\n",
            "numberOfReplicas: \"2\"\n      fsType: \"ext4\"\n---\nkind: Other\nreclaimPolicy: \"Delete\"\n",
        ] {
            assert!(out.contains(text), "missing {text} in {out}");
        }
        assert!(customize(MANIFEST.replace("numberOfReplicas", "replicas"), &cfg).is_err());
    }

    #[test]
    fn impossible_installs_are_explained() {
        let live = |version: &str| Live { version: version.into(), nodes: 1, ..Live::default() };
        for (old, new, fine) in [
            ("", "1.13.1", true),
            ("1.13.1", "1.13.1", true),
            ("1.12.2", "1.13.1", true),
            ("1.11.0", "1.13.1", false),
            ("1.13.1", "1.13.0", false),
            ("1.13.1", "latest", true),
        ] {
            assert_eq!(obstacle(&live(old), new).is_none(), fine, "{old} {new}");
        }
        let bare = Live { no_iscsi: vec!["mk".into()], ..live("") };
        assert!(obstacle(&bare, "1.13.1").unwrap().contains("missing on mk"));
    }

    #[test]
    fn risky_settings_are_warned_about() {
        let live = Live { nodes: 1, in_vm: true, ..Live::default() };
        let mut cfg = Config::default();
        assert!(warnings(&cfg, &live).is_empty());
        cfg.longhorn_replicas = 3;
        cfg.longhorn_data_path = "/database".into();
        cfg.longhorn_default = true;
        assert_eq!(warnings(&cfg, &live).len(), 3);
    }
}
