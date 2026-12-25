//! Live details of the running cluster, grouped for display.
use crate::config::Config;
use crate::nodes::{self, Node};
use crate::run::capture;
use crate::settings::{BLUE, CYAN, GREEN, ORANGE, PURPLE, Rgb, YELLOW};
use anyhow::Result;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Debug)]
pub struct Row {
    pub name: String,
    pub value: String,
    /// Used share from 0 to 1, drawn as a bar.
    pub usage: Option<f32>,
}

#[derive(Clone, Debug)]
pub struct Section {
    pub title: &'static str,
    pub color: Rgb,
    pub rows: Vec<Row>,
}

fn row(name: impl Into<String>, value: impl Into<String>) -> Row {
    Row { name: name.into(), value: value.into(), usage: None }
}

/// Kubernetes quantity such as `250m`, `16Gi` or `123456n` as a plain number.
pub fn quantity(text: &str) -> f64 {
    let digits = text.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let scale = match &text[digits.len()..] {
        "n" => 1e-9,
        "u" => 1e-6,
        "m" => 1e-3,
        "k" => 1e3,
        "M" => 1e6,
        "G" => 1e9,
        "T" => 1e12,
        "Ki" => 1024.0,
        "Mi" => 1024f64.powi(2),
        "Gi" => 1024f64.powi(3),
        "Ti" => 1024f64.powi(4),
        _ => 1.0,
    };
    digits.parse::<f64>().unwrap_or(0.0) * scale
}

/// Reads the nodes and the detail sections. `profile` is the minikube profile file, `vms` the
/// status of each VM.
pub fn read(cfg: &Config, profile: &Value, vms: &[Value]) -> Result<(Vec<Node>, Vec<Section>)> {
    let ctx = ["--context", cfg.profile.as_str()];
    let kinds = "nodes,namespaces,pods,deployments,statefulsets,daemonsets,services,ingresses,persistentvolumeclaims";
    let get = |args: &[&str]| capture("kubectl", &[&ctx, args].concat());
    let objects: Value = serde_json::from_str(&get(&["get", kinds, "-A", "-o", "json"])?)?;
    // Absent until metrics-server runs.
    let metrics = get(&["get", "--raw", "/apis/metrics.k8s.io/v1beta1/nodes"]).ok();
    let metrics = metrics.and_then(|m| serde_json::from_str(&m).ok()).unwrap_or_default();
    let nodes =
        nodes::build(&cfg.profile, profile, vms, &objects, &metrics, |node| nodes::read_disk(&cfg.profile, node));
    let sections = build(&objects, &nodes);
    Ok((nodes, sections))
}

fn build(objects: &Value, nodes: &[Node]) -> Vec<Section> {
    let empty = vec![];
    let items = objects["items"].as_array().unwrap_or(&empty);
    let of = |kind: &'static str| items.iter().filter(move |i| i["kind"] == kind);
    let text = |v: &Value| v.as_str().unwrap_or("?").to_string();
    let name = |i: &Value| format!("{}/{}", text(&i["metadata"]["namespace"]), text(&i["metadata"]["name"]));
    let mut out = vec![];

    let mut usage = vec![];
    for node in nodes {
        for (label, value, share) in node.meters() {
            let label = if nodes.len() > 1 { format!("{label}, {}", node.name) } else { label.to_string() };
            usage.push(Row { usage: Some(share), ..row(label, value) });
        }
    }
    if nodes.iter().all(|n| n.cpu.is_none()) {
        usage.push(row("CPU, memory", "needs metrics-server"));
    }
    out.push(Section { title: "Usage", color: GREEN, rows: usage });

    let rows = nodes.iter().map(|n| {
        let problems: String = n.problems.iter().map(|p| format!(", {p}")).collect();
        row(&n.name, format!("{}, {}{problems}", n.state(), n.role()))
    });
    out.push(Section { title: "Nodes", color: BLUE, rows: rows.collect() });

    let mut phases = BTreeMap::<String, usize>::new();
    let mut troubled = vec![];
    for pod in of("Pod") {
        let phase = text(&pod["status"]["phase"]);
        let containers = pod["status"]["containerStatuses"].as_array().unwrap_or(&empty);
        if phase != "Succeeded" && (phase != "Running" || containers.iter().any(|c| c["ready"] != true)) {
            let reason = containers.iter().find_map(|c| c["state"]["waiting"]["reason"].as_str());
            troubled.push(row(name(pod), reason.unwrap_or(if phase == "Running" { "not ready" } else { &phase })));
        }
        *phases.entry(phase).or_default() += 1;
    }
    let phases: Vec<_> = phases.iter().map(|(p, n)| format!("{n} {}", p.to_lowercase())).collect();
    let mut workloads = vec![row("Pods", phases.join(", "))];
    for (label, kind) in [
        ("Deployments", "Deployment"),
        ("StatefulSets", "StatefulSet"),
        ("DaemonSets", "DaemonSet"),
        ("Services", "Service"),
        ("Namespaces", "Namespace"),
    ] {
        workloads.push(row(label, of(kind).count().to_string()));
    }
    out.push(Section { title: "Workloads", color: PURPLE, rows: workloads });
    if !troubled.is_empty() {
        out.push(Section { title: "Pods with problems", color: ORANGE, rows: troubled });
    }

    let ingresses: Vec<_> = of("Ingress")
        .map(|i| {
            let rules = i["spec"]["rules"].as_array().unwrap_or(&empty);
            let hosts: Vec<_> = rules.iter().map(|r| r["host"].as_str().unwrap_or("*")).collect();
            row(name(i), hosts.join(", "))
        })
        .collect();
    if !ingresses.is_empty() {
        out.push(Section { title: "Ingresses", color: CYAN, rows: ingresses });
    }
    let claims: Vec<_> = of("PersistentVolumeClaim")
        .map(|c| {
            let size = text(&c["spec"]["resources"]["requests"]["storage"]);
            let class = c["spec"]["storageClassName"].as_str().unwrap_or("default class");
            row(name(c), format!("{size}, {class}, {}", text(&c["status"]["phase"])))
        })
        .collect();
    if !claims.is_empty() {
        out.push(Section { title: "Volume claims", color: YELLOW, rows: claims });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn quantities() {
        for (text, n) in [("250m", 0.25), ("8", 8.0), ("2Ki", 2048.0), ("500000000n", 0.5), ("1G", 1e9)] {
            assert!((quantity(text) - n).abs() < 1e-9, "{text}");
        }
    }

    #[test]
    fn summarises_objects() {
        let pod = |name: &str, phase: &str, status: Value| {
            json!({"kind": "Pod", "metadata": {"namespace": "d", "name": name},
                   "status": {"phase": phase, "containerStatuses": [status]}})
        };
        let objects = json!({"items": [
            pod("ok", "Running", json!({"ready": true})),
            pod("done", "Succeeded", json!({"ready": false})),
            pod("bad", "Pending", json!({"ready": false, "state": {"waiting": {"reason": "ImagePullBackOff"}}})),
            {"kind": "Ingress", "metadata": {"namespace": "d", "name": "web"}, "spec": {"rules": [{"host": "a.test"}]}},
        ]});
        let quarter = Some(nodes::Usage { used: 1.0, total: 4.0 });
        let node = Node {
            name: "n1".into(),
            vm: "Running".into(),
            problems: vec!["DiskPressure".into()],
            cpu: quarter.clone(),
            memory: quarter.clone(),
            disk: quarter,
            ..Node::default()
        };
        let s = build(&objects, &[node]);
        let find = |title: &str| s.iter().find(|x| x.title == title).unwrap_or_else(|| panic!("no {title}"));
        assert_eq!(find("Usage").rows.iter().map(|r| r.usage.unwrap()).collect::<Vec<_>>(), [0.25, 0.25, 0.25, 0.0]);
        assert!(find("Nodes").rows.iter().any(|r| r.value.ends_with("DiskPressure")));
        assert_eq!(find("Workloads").rows[0].value, "1 pending, 1 running, 1 succeeded");
        assert_eq!(find("Pods with problems").rows.len(), 1);
        assert_eq!(find("Pods with problems").rows[0].value, "ImagePullBackOff");
        assert_eq!(find("Ingresses").rows[0].value, "a.test");
        assert!(!s.iter().any(|x| x.title == "Volume claims"));
    }
}
