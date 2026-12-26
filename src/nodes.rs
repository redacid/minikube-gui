//! Cluster nodes: their resources, adding and deleting them.
use crate::config::Config;
use crate::images::human_size;
use crate::info::quantity;
use crate::ingress_dns;
use crate::ops;
use crate::run::{Runner, capture};
use crate::vm_image;
use anyhow::{Context, Result, ensure};
use serde_json::Value;

pub const MAX_ADD: u32 = 5;
/// The least minikube itself accepts for a cluster VM.
pub const MIN_MEMORY_MB: u64 = 1800;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NewNodes {
    pub count: u32,
    pub control_plane: bool,
    pub cpus: u32,
    pub memory_mb: u64,
}

impl Default for NewNodes {
    fn default() -> Self {
        Self { count: 1, control_plane: false, cpus: 4, memory_mb: 4096 }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Usage {
    pub used: f64,
    pub total: f64,
}

impl Usage {
    pub fn share(&self) -> f32 {
        if self.total > 0.0 { (self.used / self.total) as f32 } else { 0.0 }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Node {
    pub name: String,
    pub ip: String,
    /// The node the cluster was created with. It only goes away with the whole cluster.
    pub primary: bool,
    pub control_plane: bool,
    /// VM state as minikube reports it.
    pub vm: String,
    pub ready: bool,
    /// Pressure conditions that are on.
    pub problems: Vec<String>,
    /// `None` without metrics-server or while the node is down.
    pub cpu: Option<Usage>,
    pub memory: Option<Usage>,
    pub disk: Option<Usage>,
    pub pods: Usage,
    pub cpu_requests: f64,
    pub memory_requests: f64,
    /// Versions and the like, as name and value.
    pub facts: Vec<(&'static str, String)>,
}

impl Node {
    pub fn role(&self) -> &'static str {
        if self.control_plane { "control plane" } else { "worker" }
    }

    pub fn state(&self) -> &str {
        match (self.vm.as_str(), self.ready) {
            ("Running", true) => "Ready",
            ("Running", false) => "NOT READY",
            (other, _) => other,
        }
    }

    /// Label, text and share of each known resource.
    pub fn meters(&self) -> Vec<(&'static str, String, f32)> {
        let bytes = |u: &Usage| format!("{} of {}", human_size(u.used as u64), human_size(u.total as u64));
        let cpu = self.cpu.iter().map(|u| ("CPU", format!("{:.2} of {} cores", u.used, u.total), u.share()));
        let memory = self.memory.iter().map(|u| ("Memory", bytes(u), u.share()));
        let disk = self.disk.iter().map(|u| ("VM disk", bytes(u), u.share()));
        let pods = ("Pods", format!("{} of {}", self.pods.used, self.pods.total), self.pods.share());
        cpu.chain(memory).chain(disk).chain([pods]).collect()
    }

    pub fn requests(&self) -> String {
        format!("{:.2} cores, {}", self.cpu_requests, human_size(self.memory_requests as u64))
    }
}

/// Name minikube and Kubernetes use for a node of the profile file.
fn full_name(profile: &str, node: &Value) -> String {
    match node["Name"].as_str().unwrap_or_default() {
        "" => profile.to_string(),
        name if name == profile => name.to_string(),
        name => format!("{profile}-{name}"),
    }
}

/// `profile` is the minikube profile file, `vms` its status per node, `disk` reads `df` of a node.
pub fn build(
    profile_name: &str,
    profile: &Value,
    vms: &[Value],
    objects: &Value,
    metrics: &Value,
    disk: impl Fn(&str) -> Option<String> + Sync,
) -> Vec<Node> {
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let text = |v: &Value| v.as_str().unwrap_or("?").to_string();
    let items = list(&objects["items"]);
    let mut nodes: Vec<Node> = list(&profile["Nodes"])
        .iter()
        .enumerate()
        .map(|(i, record)| {
            let name = full_name(profile_name, record);
            let vm = vms.iter().find(|v| v["Name"] == name.as_str()).map_or("Unknown".into(), |v| text(&v["Host"]));
            let mut node = Node {
                ip: text(&record["IP"]),
                primary: i == 0,
                control_plane: record["ControlPlane"] == true,
                vm,
                name,
                ..Node::default()
            };
            let find = |v: &Value| v["metadata"]["name"] == node.name.as_str();
            let Some(object) = items.iter().find(|v| v["kind"] == "Node" && find(v)) else { return node };
            for condition in list(&object["status"]["conditions"]).iter().filter(|c| c["status"] == "True") {
                match text(&condition["type"]).as_str() {
                    "Ready" => node.ready = true,
                    other => node.problems.push(other.to_string()),
                }
            }
            let read = |v: &Value, key: &str| quantity(v[key].as_str().unwrap_or("0"));
            let capacity = &object["status"]["capacity"];
            if let Some(live) = list(&metrics["items"]).iter().find(|m| find(m)) {
                let usage = |key| Some(Usage { used: read(&live["usage"], key), total: read(capacity, key) });
                (node.cpu, node.memory) = (usage("cpu"), usage("memory"));
            }
            node.pods.total = read(capacity, "pods");
            for pod in items.iter().filter(|p| p["kind"] == "Pod" && p["spec"]["nodeName"] == node.name.as_str()) {
                if matches!(pod["status"]["phase"].as_str(), Some("Succeeded" | "Failed")) {
                    continue;
                }
                node.pods.used += 1.0;
                for container in list(&pod["spec"]["containers"]) {
                    node.cpu_requests += read(&container["resources"]["requests"], "cpu");
                    node.memory_requests += read(&container["resources"]["requests"], "memory");
                }
            }
            let info = &object["status"]["nodeInfo"];
            node.facts = vec![
                ("Capacity", format!("{} cores, {}", read(capacity, "cpu"), human_size(read(capacity, "memory") as u64))),
                ("Kubelet", text(&info["kubeletVersion"])),
                ("Runtime", text(&info["containerRuntimeVersion"]).replace("://", " ")),
                ("System", format!("{}, kernel {}", text(&info["osImage"]), text(&info["kernelVersion"]))),
                ("Joined", text(&object["metadata"]["creationTimestamp"]).replace(['T', 'Z'], " ").trim().to_string()),
            ];
            node
        })
        .collect();
    // One SSH session per node, all at once.
    std::thread::scope(|s| {
        for node in nodes.iter_mut().filter(|n| n.vm == "Running") {
            let disk = &disk;
            s.spawn(move || node.disk = disk(&node.name).and_then(|out| parse_df(&out)));
        }
    });
    nodes
}

fn parse_df(out: &str) -> Option<Usage> {
    let numbers: Vec<f64> = out.split_whitespace().filter_map(|w| w.parse().ok()).collect();
    if let [total, used] = numbers[..] { Some(Usage { used, total }) } else { None }
}

pub fn read_disk(profile: &str, node: &str) -> Option<String> {
    capture("minikube", &["-p", profile, "ssh", "-n", node, "--", "df -B1 --output=size,used /mnt/vda1"]).ok()
}

/// minikube only adds control planes to clusters that already have several.
pub fn can_add_control_plane(nodes: &[Node]) -> bool {
    nodes.iter().filter(|n| n.control_plane).count() > 1
}

/// Full names, the primary node first.
pub fn names(profile_name: &str) -> Result<Vec<String>> {
    let profile = ops::profile_config(profile_name).with_context(|| format!("profile {profile_name:?} does not exist"))?;
    Ok(profile["Nodes"].as_array().into_iter().flatten().map(|n| full_name(profile_name, n)).collect())
}

/// `minikube node add` takes the VM size from the profile, and saves the profile with the addon
/// records cleared and, for the first added node, the memory changed. So the wanted size goes in
/// before, and the original values go back after, also when adding failed.
pub fn add(cfg: &Config, r: &Runner, new: NewNodes) -> Result<()> {
    ensure!((1..=MAX_ADD).contains(&new.count), "add from 1 to {MAX_ADD} nodes at a time");
    ensure!(new.cpus > 0, "a node needs at least one CPU");
    ensure!(new.memory_mb >= MIN_MEMORY_MB, "a node needs at least {MIN_MEMORY_MB} MB of memory");
    let p = cfg.profile.as_str();
    let before = ops::profile_config(p).with_context(|| format!("profile {p:?} does not exist"))?;
    let (cpus, memory) = ops::primary_size(p, &before);
    let image = vm_image::of_cluster(&ops::machine(p), &before)?;
    // Set, this variable keeps minikube from replacing the size with its own default.
    let env = format!("MINIKUBE_MEMORY={}", new.memory_mb);
    let role = format!("--control-plane={}", new.control_plane);
    (0..new.count).try_for_each(|_| {
        ops::update_profile(p, |v| {
            v["CPUs"] = new.cpus.into();
            v["Memory"] = new.memory_mb.into();
            if !image.is_empty() {
                v["MinikubeISO"] = image.clone().into();
            }
        })?;
        let added = r.run("env", &[&env, "minikube", "-p", p, "node", "add", &role]);
        let restored = ops::update_profile(p, |v| {
            v["CPUs"] = cpus.clone();
            v["Memory"] = memory.clone();
            v["Addons"] = before["Addons"].clone();
        });
        added.and(restored)
    })
}

fn check_removable(names: &[String], node: &str) -> Result<()> {
    ensure!(names.iter().any(|n| n == node), "no node {node:?}, there are: {}", names.join(", "));
    ensure!(names[0] != node, "{node} is the primary node: it can only be deleted with the whole cluster");
    Ok(())
}

pub fn remove(cfg: &Config, r: &Runner, node: &str) -> Result<()> {
    check_removable(&names(&cfg.profile)?, node)?;
    // The DNS pod has no controller, so nothing would recreate it elsewhere.
    let pod = ["-n", "kube-system", "get", ingress_dns::POD, "-o", "jsonpath={.spec.nodeName}"];
    let had_dns = capture("kubectl", &[&["--context", cfg.profile.as_str()], &pod[..]].concat()).is_ok_and(|n| n == node);
    // minikube refuses to delete a node that never joined, because Kubernetes does not know it.
    let known = capture("kubectl", &["--context", &cfg.profile, "get", "nodes", "-o", "name"])?;
    if !known.lines().any(|l| l.strip_prefix("node/") == Some(node)) {
        r.log(format!("{node} never joined the cluster, registering it so that it can be deleted"));
        ops::apply(cfg, r, &format!("{{apiVersion: v1, kind: Node, metadata: {{name: {node}}}}}"))?;
    }
    r.run("minikube", &["-p", &cfg.profile, "node", "delete", node])?;
    ensure!(!names(&cfg.profile)?.iter().any(|n| n == node), "minikube still lists {node}");
    if had_dns {
        // Its record outlives the node for minutes, and applying the same pod again would change nothing.
        let delete = ["-n", "kube-system", "delete", ingress_dns::POD, "--ignore-not-found", "--force", "--grace-period=0"];
        r.run("kubectl", &[&["--context", cfg.profile.as_str()], &delete[..]].concat())?;
        ingress_dns::run(cfg, r)?;
        r.log("The ingress DNS pod was on that node and has been recreated. Run \"Set up DNS\" to use its new address.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn joins_minikube_and_kubernetes_data() {
        let profile = json!({"Nodes": [
            {"Name": "", "IP": "10.0.0.1", "ControlPlane": true},
            {"Name": "m02", "IP": "10.0.0.2", "ControlPlane": false},
            {"Name": "m03", "IP": "10.0.0.3", "ControlPlane": false},
        ]});
        let vms = [json!({"Name": "mk", "Host": "Running"}), json!({"Name": "mk-m02", "Host": "Running"}), json!({"Name": "mk-m03", "Host": "Stopped"})];
        let node = |name: &str, ready: &str| {
            json!({"kind": "Node", "metadata": {"name": name}, "status": {
                "capacity": {"cpu": "4", "memory": "8Gi", "pods": "110"},
                "conditions": [{"type": "Ready", "status": ready}, {"type": "DiskPressure", "status": "True"}]}})
        };
        let pod = |on: &str, phase: &str| {
            json!({"kind": "Pod", "metadata": {"name": "p"}, "status": {"phase": phase}, "spec": {"nodeName": on,
                "containers": [{"resources": {"requests": {"cpu": "250m", "memory": "1Gi"}}}, {}]}})
        };
        let objects = json!({"items": [
            node("mk", "True"), node("mk-m02", "False"),
            pod("mk", "Running"), pod("mk", "Running"), pod("mk", "Succeeded"), pod("mk-m02", "Pending"),
        ]});
        let metrics = json!({"items": [{"metadata": {"name": "mk"}, "usage": {"cpu": "1", "memory": "2Gi"}}]});
        let nodes = build("mk", &profile, &vms, &objects, &metrics, |n| Some(format!("Size Used\n100 {}", n.len())));

        assert_eq!(nodes.iter().map(|n| n.name.as_str()).collect::<Vec<_>>(), ["mk", "mk-m02", "mk-m03"]);
        assert_eq!(nodes.iter().map(Node::state).collect::<Vec<_>>(), ["Ready", "NOT READY", "Stopped"]);
        assert_eq!(nodes.iter().map(|n| n.primary).collect::<Vec<_>>(), [true, false, false]);
        assert_eq!(nodes[0].cpu.as_ref().unwrap().share(), 0.25);
        assert_eq!(nodes[0].disk, Some(Usage { used: 2.0, total: 100.0 }));
        assert_eq!((nodes[0].pods.used, nodes[0].cpu_requests), (2.0, 0.5));
        assert_eq!((nodes[1].cpu.is_none(), nodes[1].pods.used), (true, 1.0));
        assert_eq!(nodes[1].problems, ["DiskPressure"]);
        assert!(nodes[2].disk.is_none());
        assert!(!can_add_control_plane(&nodes));
    }

    #[test]
    fn primary_and_unknown_nodes_are_not_removable() {
        let names = ["mk", "mk-m02"].map(String::from);
        assert!(check_removable(&names, "mk-m02").is_ok());
        assert!(check_removable(&names, "mk").unwrap_err().to_string().contains("primary"));
        assert!(check_removable(&names, "m02").is_err());
        assert!(check_removable(&names, "--all").is_err());
    }
}
