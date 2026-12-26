//! What an action is about to do, shown before it runs, and the settings it uses.
use crate::config::Config;
use crate::ingress_dns;
use crate::longhorn;
use crate::ops::{self, Action};
use crate::root::{DNSMASQ_IP, NM_CONF, RESOLV, RESOLV_BACKUP};
use crate::storage;
use crate::tools;
use crate::update;
use anyhow::Result;
use serde_json::Value;
use std::collections::BTreeMap;

/// What the plan needs to know about the cluster. Read once, so that the plan can follow every
/// change of the settings without asking the cluster again.
#[derive(Default)]
pub struct Facts {
    addons: BTreeMap<String, bool>,
    classes: Vec<Value>,
    dns_image: String,
    dns_ip: String,
    in_vm: bool,
    in_memory: Vec<&'static str>,
    disk: u64,
    longhorn: longhorn::Live,
    package: update::Package,
}

#[derive(Default)]
pub struct Plan {
    pub steps: Vec<String>,
    pub warnings: Vec<String>,
}

/// Keys of the settings an action uses, or `None` if it runs without a plan.
pub fn settings_of(action: &Action) -> Option<&'static [&'static str]> {
    Some(match action {
        Action::Addons => &["addons", "ingress_dns"],
        Action::StorageClasses => &["storage_classes"],
        Action::Longhorn => {
            &["longhorn_version", "longhorn_data_path", "longhorn_replicas", "longhorn_reclaim", "longhorn_default"]
        }
        Action::MetricsServer => &["metrics_server"],
        Action::DnsSetup => &["domains"],
        Action::DnsRestore | Action::Update(_) => &[],
        Action::ServiceAccount => &["service_account", "token_duration", "token_file"],
        Action::ApiCheck => &["token_file"],
        Action::DiskExtend { .. } => &["disk_gb"],
        _ => return None,
    })
}

impl Facts {
    /// Slow: asks minikube and the cluster. Changes nothing.
    pub fn read(action: &Action, cfg: &Config) -> Result<Self> {
        let mut facts = Self::default();
        match action {
            Action::Addons => {
                facts.addons = ops::addon_list(cfg)?;
                facts.in_vm = storage::in_vm(cfg);
                facts.in_memory = storage::not_on_disk(cfg)?;
                facts.dns_image = ingress_dns::pod(cfg, "{.spec.containers[0].image}")?;
            }
            Action::StorageClasses => facts.classes = storage::live(cfg)?,
            Action::Longhorn => facts.longhorn = longhorn::read(cfg)?,
            Action::DnsSetup => facts.dns_ip = ingress_dns::pod(cfg, "{.status.podIP}")?,
            Action::DiskExtend { .. } => facts.disk = ops::disk(cfg)?.1,
            Action::Update(_) => facts.package = update::installed_as()?,
            _ => {}
        }
        Ok(facts)
    }
}

pub fn plan(action: &Action, cfg: &Config, facts: &Facts) -> Plan {
    let p = &cfg.profile;
    let mut plan = Plan::default();
    let mut step = |text: String| plan.steps.push(text);
    let mut warn = |text: String| plan.warnings.push(text);
    match action {
        Action::Addons => {
            let (off, wanted) = ops::addon_changes(cfg, &facts.addons);
            let is_on = |name: &&str| facts.addons.get(*name) == Some(&true);
            let (kept, new): (Vec<_>, Vec<_>) = wanted.into_iter().partition(is_on);
            if !off.is_empty() {
                step(format!("Disable: {}", off.join(", ")));
            }
            step("Enable the ingress controller (ingress), if it is off".into());
            if !new.is_empty() {
                step(format!("Enable: {}", new.join(", ")));
            }
            if !kept.is_empty() {
                step(format!("Apply again, already enabled: {}", kept.join(", ")));
            }
            let to_disk = storage::to_disk(cfg, facts.in_vm);
            if !to_disk.is_empty() {
                step(format!("Keep volumes on the disk of the VM, in /data, so that they survive a stop: {}", to_disk.join(", ")));
            }
            for addon in to_disk.iter().filter(|a| facts.in_memory.contains(a)) {
                warn(match *addon {
                    "csi-hostpath-driver" => "Existing csi-hostpath-driver volumes are copied to the disk. Stop the pods that \
                                              use them first: what they write during and after the copy is lost".into(),
                    _ => format!("Existing {addon} volumes stay in memory and are lost when the cluster stops"),
                });
            }
            let kind = &cfg.ingress_dns;
            if ingress_dns::replaced(cfg, &facts.dns_image) {
                step(format!("Delete the DNS pod with image {} and run the {kind} one", facts.dns_image));
                warn("The address of the DNS pod may change: run \"Set up DNS\" afterwards".into());
            } else {
                step(format!("Apply the {kind} ingress DNS"));
            }
            for name in new.iter().filter(|n| !facts.addons.contains_key(**n)) {
                warn(format!("minikube has no addon {name:?}, this will fail: deselect it"));
            }
        }
        Action::StorageClasses => {
            storage::steps(cfg, &facts.classes).iter().for_each(|s| step(s.to_string()));
            if plan.steps.is_empty() {
                plan.steps.push("Nothing: no class is selected and mkctl added none before".into());
            } else {
                plan.steps.push("Existing volumes stay as they are".into());
            }
            plan.warnings.extend(cfg.storage_classes.iter().filter_map(|c| c.warning(&cfg.addons)));
        }
        Action::Update(release) => update::steps(release, facts.package).into_iter().for_each(step),
        Action::Longhorn => {
            let live = &facts.longhorn;
            let installed = !live.version.is_empty();
            if installed {
                step(format!("Longhorn {} is installed: apply it again with these settings", live.version));
            }
            step(format!("Download and apply {}", longhorn::url(cfg)));
            step(format!("Keep volumes in {} of each node", cfg.longhorn_data_path));
            let copies = if cfg.longhorn_replicas == 1 { "1 copy".into() } else { format!("{} copies", cfg.longhorn_replicas) };
            let default = if cfg.longhorn_default { ", the only default class" } else { "" };
            step(format!(
                "Make the storage class {} with {copies} of each volume, reclaim policy {}{default}",
                longhorn::CLASS, cfg.longhorn_reclaim
            ));
            step("Wait until it is ready, up to 15 minutes. The first time it downloads its images".into());
            if installed {
                step("Existing volumes stay in their folder and keep their number of copies and reclaim policy".into());
            }
            longhorn::obstacle(live, &cfg.longhorn_version).into_iter().for_each(|why| warn(format!("This will fail. {why}")));
            longhorn::warnings(cfg, live).into_iter().for_each(warn);
        }
        Action::MetricsServer => {
            step(format!("Download and apply {}", ops::metrics_server_url(cfg)));
            step("Add --kubelet-insecure-tls to it, because minikube nodes have self-signed certificates".into());
            step("CPU and memory figures appear about a minute later".into());
        }
        Action::DnsSetup => {
            let ip = if facts.dns_ip.is_empty() { "its address" } else { &facts.dns_ip };
            step("Wait until the DNS pod in the cluster is ready, up to 3 minutes".into());
            step("Ask for the administrator password, unless sudo works without one".into());
            for d in &cfg.domains {
                step(format!("Send names under .{d} to {ip}: {}/{d}.conf", ops::DNSMASQ_DIR));
            }
            step(format!("Make NetworkManager run dnsmasq ({NM_CONF}) and restart it"));
            step(format!("Point {RESOLV} at {DNSMASQ_IP}; the first original is kept in {RESOLV_BACKUP}"));
            step("Switch off systemd-resolved".into());
            warn("This changes name resolution of this computer. The network may drop for a few seconds.".into());
            warn("To drop a domain, run \"Restore system DNS\" before removing it from the list, or its file stays".into());
            if facts.dns_ip.is_empty() {
                warn("There is no running DNS pod in the cluster: run \"Apply addons\" first".into());
            }
            if cfg.domains.is_empty() {
                warn("No domains are listed, so nothing will be sent to the cluster".into());
            }
        }
        Action::DnsRestore => {
            step("Ask for the administrator password, unless sudo works without one".into());
            let files: Vec<_> = cfg.domains.iter().map(|d| format!("{}/{d}.conf", ops::DNSMASQ_DIR)).collect();
            step(format!("Delete {}", files.into_iter().chain([NM_CONF.to_string()]).collect::<Vec<_>>().join(", ")));
            step("Switch on systemd-resolved".into());
            step(format!("Point {RESOLV} at systemd-resolved and restart NetworkManager"));
            warn("Domains of the cluster stop working on this computer. The network may drop for a few seconds.".into());
        }
        Action::ServiceAccount => {
            let name = &cfg.service_account;
            let file = std::path::absolute(cfg.token_path()).unwrap_or_else(|_| cfg.token_path());
            step(format!("Create service account {name} in kube-system of \"{p}\", if there is none"));
            step(format!("Give it the cluster-admin role ({name}-cluster-admin-crb)"));
            step(format!("Issue a token valid for {}", cfg.token_duration));
            step(format!("Save the token to {}, readable only by you", tools::short(&file)));
            if file.exists() {
                warn("That file exists and will be overwritten".into());
            }
            warn("Whoever has the token controls the whole cluster until it expires".into());
        }
        Action::ApiCheck => {
            let file = std::path::absolute(cfg.token_path()).unwrap_or_else(|_| cfg.token_path());
            step(format!("Read the token from {}; it is not shown", tools::short(&file)));
            step(format!("Ask the API of \"{p}\" for the list of ingresses with this token and show the answer"));
            step("Nothing is changed".into());
            if !file.exists() {
                warn("There is no such file: run \"Create admin token\" first".into());
            }
        }
        Action::DiskExtend { size_gb, backup } => {
            let size = size_gb.unwrap_or(cfg.disk_gb);
            let now = facts.disk as f64 / (1u64 << 30) as f64;
            step(format!("Stop \"{p}\""));
            step("Ask for the administrator password, unless sudo works without one".into());
            if *backup {
                step("Copy the disk to a .bak file next to it".into());
                warn(format!("The copy can take up to {now:.0} GiB and is not deleted afterwards"));
            } else {
                warn("NO backup will be made: if growing fails, the data in the cluster may be lost".into());
            }
            step(format!("Grow the disk, its partition and file system from {now:.1} to {size} GiB"));
            step(format!("Start \"{p}\" and show the new size"));
            if size << 30 <= facts.disk {
                warn(format!("The disk is already {now:.1} GiB and can only grow: enter a larger size"));
            }
        }
        _ => {}
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::MENU;
    use crate::settings;

    #[test]
    fn everything_but_the_cluster_itself_has_a_plan() {
        let cfg = Config::default();
        for (group, _, actions) in MENU {
            for action in *actions {
                let keys = settings_of(action);
                assert_eq!(keys.is_none(), *group == "Cluster", "{action:?}");
                assert_eq!(plan(action, &cfg, &Facts::default()).steps.is_empty(), keys.is_none(), "{action:?}");
                keys.unwrap_or_default().iter().for_each(|k| assert!(settings::field(k).is_some(), "{k}"));
            }
        }
    }

    #[test]
    fn an_update_shows_its_steps_first() {
        let update = Action::Update(crate::update::tests::release("9.9.9"));
        assert_eq!(settings_of(&update), Some(&[][..]));
        assert!(plan(&update, &Config::default(), &Facts::default()).steps[0].contains("mkctl-9.9.9-linux"));
    }

    #[test]
    fn addon_plan_tells_changes_from_what_is_on() {
        let addons = ["yakd", "a", "b"].iter().map(|n| (n.to_string(), *n != "b")).collect();
        let facts = Facts { addons, dns_image: "kicbase/minikube-ingress-dns:0.0.4".into(), ..Facts::default() };
        let cfg = Config { addons: ["a", "b", "typo"].map(String::from).into(), ..Config::default() };
        let plan = plan(&Action::Addons, &cfg, &facts);
        let steps = plan.steps.join("\n");
        for text in ["Disable: yakd", "Enable: b, typo", "already enabled: a", "run the patched one"] {
            assert!(steps.contains(text), "missing {text} in {steps}");
        }
        assert!(plan.warnings.iter().any(|w| w.contains("no addon \"typo\"")));
    }

    #[test]
    fn addon_plan_moves_volumes_to_the_disk_of_a_vm() {
        let mut cfg = Config::default();
        let mut facts = Facts { in_vm: true, in_memory: vec!["csi-hostpath-driver"], ..Facts::default() };
        let of = |cfg: &Config, facts: &Facts| {
            let plan = plan(&Action::Addons, cfg, facts);
            let has = |list: &[String], text| list.iter().any(|s| s.contains(text));
            (has(&plan.steps, "in /data"), has(&plan.warnings, "are copied to the disk"))
        };
        assert_eq!(of(&cfg, &facts), (true, true));
        facts.in_memory.clear();
        assert_eq!(of(&cfg, &facts), (true, false));
        facts.in_vm = false;
        assert_eq!(of(&cfg, &facts), (false, false));
        facts.in_vm = true;
        cfg.addons.retain(|a| a != "csi-hostpath-driver");
        assert_eq!(of(&cfg, &facts), (false, false));
    }

    #[test]
    fn disk_plan_follows_size_and_backup() {
        let cfg = Config { disk_gb: 20, ..Config::default() };
        let facts = Facts { disk: 30 << 30, ..Facts::default() };
        let small = plan(&Action::DiskExtend { size_gb: None, backup: false }, &cfg, &facts);
        assert!(small.warnings.iter().any(|w| w.contains("only grow")) && small.warnings[0].contains("NO backup"));
        let good = plan(&Action::DiskExtend { size_gb: Some(40), backup: true }, &cfg, &facts);
        assert!(good.steps.iter().any(|s| s.contains("from 30.0 to 40 GiB")) && good.warnings.len() == 1);
    }
}
