//! Everything the application can do. The interfaces only pick an `Action` and show its output.
use crate::config::Config;
use crate::images::{self, Image, human_size};
use crate::info::{self, Section};
use crate::ingress_dns;
use crate::longhorn;
use crate::nodes::{self, NewNodes, Node};
use crate::run::{Runner, capture};
use crate::storage;
use crate::update::{self, Release};
use crate::vm_image;
use crate::tools::{self, Tool};
use crate::settings::{BLUE, CYAN, GREEN, ORANGE, PINK, PURPLE, RED, Rgb, SLATE, TEAL, YELLOW};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::Write;
use std::net::Ipv4Addr;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

pub const DNSMASQ_DIR: &str = "/etc/NetworkManager/dnsmasq.d";

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Deploy,
    Start,
    Stop,
    Destroy,
    NodeAdd(NewNodes),
    /// Any node but the primary one, by its full name.
    NodeRemove(String),
    Addons,
    StorageClasses,
    Longhorn,
    MetricsServer,
    DnsSetup,
    DnsRestore,
    ServiceAccount,
    ApiCheck,
    /// Grows to `size_gb`, or to `disk_gb` from the config.
    DiskExtend { size_gb: Option<u64>, backup: bool },
    /// Versions are numbers or `latest`.
    InstallTools(Vec<(Tool, String)>),
    /// Replaces mkctl itself.
    Update(Release),
    ImagePull(String),
    /// Copies images from the local Docker.
    ImageLoad(Vec<String>),
    ImageLoadArchive(PathBuf),
    ImageRemove(Vec<Image>),
}

/// How an action looks in the interfaces.
pub struct Icon {
    /// In the fonts of the window. A test checks it.
    pub symbol: &'static str,
    /// For terminals: one cell wide and in most fonts.
    pub plain: &'static str,
    pub color: Rgb,
}

/// Drivers that do not start VMs of minikube.
pub const NO_VM: [&str; 6] = ["docker", "podman", "none", "native", "ssh", "generic"];

/// Managed by mkctl itself: `ingress` is always on, `ingress-dns` follows its own setting.
const OWN_ADDONS: [&str; 2] = ["ingress", "ingress-dns"];

/// Menu shared by the TUI and the GUI.
pub const MENU: &[(&str, Rgb, &[Action])] = &[
    ("Cluster", BLUE, &[Action::Deploy, Action::Start, Action::Stop, Action::Destroy]),
    ("Components", YELLOW, &[Action::Addons, Action::StorageClasses, Action::Longhorn, Action::MetricsServer]),
    ("Host DNS", CYAN, &[Action::DnsSetup, Action::DnsRestore]),
    ("Access", RED, &[Action::ServiceAccount, Action::ApiCheck]),
    ("Host", ORANGE, &[Action::DiskExtend { size_gb: None, backup: true }]),
];

impl Action {
    pub fn title(&self) -> &'static str {
        match self {
            Self::Deploy => "Deploy new cluster",
            Self::Start => "Start",
            Self::Stop => "Stop",
            Self::Destroy => "Destroy",
            Self::NodeAdd(_) => "Add nodes",
            Self::NodeRemove(_) => "Delete node",
            Self::Addons => "Apply addons",
            Self::StorageClasses => "Apply storage classes",
            Self::Longhorn => "Install Longhorn",
            Self::MetricsServer => "Install metrics-server",
            Self::DnsSetup => "Set up DNS",
            Self::DnsRestore => "Restore system DNS",
            Self::ServiceAccount => "Create admin token",
            Self::ApiCheck => "Check API with token",
            Self::DiskExtend { .. } => "Extend VM disk",
            Self::InstallTools(_) => "Install tools",
            Self::Update(_) => "Update mkctl",
            Self::ImagePull(_) => "Pull image",
            Self::ImageLoad(_) => "Load images from Docker",
            Self::ImageLoadArchive(_) => "Load image archive",
            Self::ImageRemove(_) => "Delete images",
        }
    }

    pub fn icon(&self) -> Icon {
        let (symbol, plain, color) = match self {
            Self::Deploy => ("🚀", "✚", BLUE),
            Self::Start => ("▶", "▶", GREEN),
            Self::Stop => ("⏹", "■", ORANGE),
            Self::Destroy | Self::NodeRemove(_) | Self::ImageRemove(_) => ("🗑", "✖", RED),
            Self::NodeAdd(_) => ("➕", "✚", GREEN),
            Self::Addons => ("🔌", "◆", YELLOW),
            Self::StorageClasses => ("🗄", "≡", PINK),
            Self::Longhorn => ("🐮", "●", TEAL),
            Self::MetricsServer => ("📊", "▲", ORANGE),
            Self::DnsSetup => ("🌐", "◎", CYAN),
            Self::DnsRestore => ("↩", "↩", SLATE),
            Self::ServiceAccount => ("🔑", "◇", YELLOW),
            Self::ApiCheck => ("✔", "✔", GREEN),
            Self::DiskExtend { .. } => ("💽", "↑", PURPLE),
            Self::Update(_) => ("⬆", "↑", GREEN),
            Self::InstallTools(_) | Self::ImagePull(_) => ("⬇", "↓", CYAN),
            Self::ImageLoad(_) => ("📥", "↓", ORANGE),
            Self::ImageLoadArchive(_) => ("📦", "↓", PURPLE),
        };
        Icon { symbol, plain, color }
    }

    /// Question to ask first, for actions that lose data or are hard to undo.
    pub fn confirmation(&self, cfg: &Config) -> Option<String> {
        let p = &cfg.profile;
        match self {
            Self::Destroy => Some(format!("Delete cluster \"{p}\" and all its data? This cannot be undone.")),
            Self::NodeRemove(node) => Some(format!(
                "Delete node \"{node}\" and its VM? Its pods move to other nodes, data stored on it is lost."
            )),
            Self::DiskExtend { size_gb, backup } => Some(format!(
                "Stop \"{p}\" and grow its disk to {} GiB? {}",
                size_gb.unwrap_or(cfg.disk_gb),
                if *backup { "A backup copy is made next to the disk first." } else { "NO backup will be made." }
            )),
            Self::Addons => Some(format!(
                "Enable the addons selected in Settings and disable all others in \"{p}\"?"
            )),
            Self::StorageClasses => Some(format!(
                "Apply the storage classes selected in Settings to \"{p}\" and delete the ones mkctl added before that \
                 are no longer selected? Existing volumes stay."
            )),
            Self::ImageRemove(images) => {
                let mut names: Vec<_> = images.iter().take(8).map(Image::name).collect();
                let more = format!("and {} more", images.len().saturating_sub(8));
                if images.len() > 8 {
                    names.push(&more);
                }
                let size = human_size(images.iter().map(|i| i.size).sum());
                Some(format!("Delete {} images ({size}) from \"{p}\"?\n{}", images.len(), names.join("\n")))
            }
            _ => None,
        }
    }
}

pub fn execute(action: Action, cfg: &Config, r: &Runner) -> Result<()> {
    let p = cfg.profile.as_str();
    if let Action::ImagePull(_) | Action::ImageLoad(_) | Action::ImageLoadArchive(_) | Action::ImageRemove(_) = action {
        ensure_running(cfg)?;
    }
    match action {
        Action::Deploy => deploy(cfg, r),
        Action::Start => {
            ensure!(profile_config(p).is_some(), "profile {p:?} does not exist: deploy it first");
            start(p, r)
        }
        Action::Stop => r.run("minikube", &["stop", "-p", p]),
        Action::Destroy => r.run("minikube", &["delete", "-p", p]),
        Action::NodeAdd(new) => nodes::add(cfg, r, new),
        Action::NodeRemove(node) => nodes::remove(cfg, r, &node),
        Action::Addons => addons(cfg, r),
        Action::StorageClasses => storage::apply(cfg, r),
        Action::Longhorn => longhorn::install(cfg, r),
        Action::MetricsServer => metrics_server(cfg, r),
        Action::DnsSetup => dns_setup(cfg, r),
        Action::DnsRestore => {
            let mut args = vec!["dns-restore".to_string()];
            args.extend(cfg.domains.iter().cloned());
            root_helper(r, &args)
        }
        Action::ServiceAccount => service_account(cfg, r),
        Action::ApiCheck => api_check(cfg, r),
        Action::DiskExtend { size_gb, backup } => disk_extend(cfg, r, size_gb.unwrap_or(cfg.disk_gb), backup),
        Action::InstallTools(wanted) => tools::install(cfg, r, &wanted),
        Action::Update(release) => update::install(r, &release),
        Action::ImagePull(reference) => images::pull(cfg, r, &reference),
        Action::ImageLoad(references) => images::load(cfg, r, &references),
        Action::ImageLoadArchive(path) => images::load_archive(cfg, r, &path),
        Action::ImageRemove(list) => images::remove(cfg, r, &list),
    }
}

/// Re-runs this binary as root for one hidden `root` subcommand, so there is one password prompt.
fn root_helper(r: &Runner, args: &[String]) -> Result<()> {
    let exe = update::exe()?;
    let mut all = vec!["root".to_string()];
    all.extend_from_slice(args);
    r.run_root(exe.to_str().context("executable path is not UTF-8")?, &all)
}

pub fn kubectl(cfg: &Config, r: &Runner, args: &[&str], input: Option<&str>) -> Result<()> {
    let mut all = vec!["--context", cfg.profile.as_str()];
    all.extend_from_slice(args);
    r.run_with_input("kubectl", &all, input)
}

pub fn apply(cfg: &Config, r: &Runner, manifest: &str) -> Result<()> {
    kubectl(cfg, r, &["apply", "-f", "-"], Some(manifest))
}

fn start_args(cfg: &Config, iso_url: &str) -> Vec<String> {
    let mut args = vec!["start".to_string()];
    for (name, value) in [
        ("profile", cfg.profile.clone()),
        ("memory", cfg.memory.clone()),
        ("cpus", cfg.cpus.to_string()),
        ("disk-size", format!("{}g", cfg.disk_gb)),
        ("kubernetes-version", cfg.kubernetes_version.clone()),
        ("driver", cfg.driver.clone()),
        ("container-runtime", cfg.container_runtime.clone()),
        ("cni", cfg.cni.clone()),
        ("iso-url", iso_url.to_string()),
    ] {
        if !value.is_empty() {
            args.push(format!("--{name}={value}"));
        }
    }
    for (name, value) in &cfg.flags {
        // Lists repeat the flag: items such as extra-config values may contain commas.
        for item in value.as_array().map_or(std::slice::from_ref(value), Vec::as_slice) {
            let text = item.as_str().map_or_else(|| item.to_string(), String::from);
            args.push(format!("--{name}={text}"));
        }
    }
    args.extend(cfg.extra_start_args.iter().cloned());
    args
}

/// Starts an existing cluster. Without an image minikube would write its own into the profile, and download it.
fn start(p: &str, r: &Runner) -> Result<()> {
    let profile = profile_config(p).unwrap_or_default();
    let image = vm_image::of_cluster(&machine(p), &profile).ok().filter(|i| !i.is_empty());
    let image = image.map(|i| format!("--iso-url={i}"));
    r.run("minikube", &["start", "-p", p].into_iter().chain(image.as_deref()).collect::<Vec<_>>())
}

fn deploy(cfg: &Config, r: &Runner) -> Result<()> {
    // `minikube start` with other settings would reconfigure an existing cluster in place.
    ensure!(
        profile_config(&cfg.profile).is_none(),
        "profile {:?} already exists: start or destroy it, or run the remaining steps separately \
         (addons, storage classes, metrics-server, DNS)",
        cfg.profile
    );
    // Better now than after the cluster is made.
    ensure!(
        !cfg.longhorn || !(cfg.vm_image == "standard" || ["docker", "podman"].contains(&cfg.driver.as_str())),
        "Longhorn needs the patched VM image and a driver with VMs such as kvm2: change vm_image, or switch off longhorn"
    );
    let iso_url = vm_image::prepare(cfg, r)?;
    r.run("minikube", &start_args(cfg, &iso_url))?;
    let longhorn = cfg.longhorn.then_some(Action::Longhorn);
    let steps = [Action::Addons, Action::StorageClasses].into_iter().chain(longhorn);
    for step in steps.chain([Action::MetricsServer, Action::DnsSetup]) {
        r.log(format!("== {}", step.title()));
        execute(step, cfg, r)?;
    }
    Ok(())
}

/// Every addon this minikube offers, except our own, and whether it is on.
pub fn addon_list(cfg: &Config) -> Result<BTreeMap<String, bool>> {
    let out = capture("minikube", &["addons", "list", "-p", &cfg.profile, "-o", "json"])?;
    let all: BTreeMap<String, Value> = serde_json::from_str(&out).context("reading the addon list")?;
    Ok(all
        .into_iter()
        .filter(|(name, _)| !OWN_ADDONS.contains(&name.as_str()))
        .map(|(name, v)| (name, v["Status"] == "enabled"))
        .collect())
}

/// Addons to disable and to enable, given which are on now.
pub fn addon_changes<'a>(cfg: &'a Config, known: &'a BTreeMap<String, bool>) -> (Vec<&'a str>, Vec<&'a str>) {
    let wanted: Vec<_> = cfg.addons.iter().map(String::as_str).filter(|a| !OWN_ADDONS.contains(a)).collect();
    let on = known.iter().filter(|(_, on)| **on).map(|(name, _)| name.as_str());
    (on.filter(|name| !wanted.contains(name)).collect(), wanted)
}

fn addons(cfg: &Config, r: &Runner) -> Result<()> {
    let known = addon_list(cfg)?;
    let (unwanted, wanted) = addon_changes(cfg, &known);
    for addon in &wanted {
        ensure!(known.contains_key(*addon), "minikube has no addon {addon:?}");
    }
    let set = |verb, addon: &str| r.run("minikube", &["-p", &cfg.profile, "addons", verb, addon]);
    unwanted.into_iter().try_for_each(|addon| set("disable", addon))?;
    set("enable", "ingress")?;
    wanted.into_iter().try_for_each(|addon| set("enable", addon))?;
    storage::move_to_disk(cfg, r)?;
    ingress_dns::run(cfg, r)
}

pub fn metrics_server_url(cfg: &Config) -> String {
    let version = cfg.metrics_server.trim_start_matches('v');
    let release = if version == "latest" { "latest/download".into() } else { format!("download/v{version}") };
    format!("https://github.com/kubernetes-sigs/metrics-server/releases/{release}/components.yaml")
}

fn metrics_server(cfg: &Config, r: &Runner) -> Result<()> {
    kubectl(cfg, r, &["apply", "-f", &metrics_server_url(cfg)], None)?;
    let patch = r#"[{"op":"add","path":"/spec/template/spec/containers/0/args/-","value":"--kubelet-insecure-tls"}]"#;
    kubectl(cfg, r, &["-n", "kube-system", "patch", "deployment", "metrics-server", "--type=json", "-p", patch], None)
}

fn dns_setup(cfg: &Config, r: &Runner) -> Result<()> {
    let pod = ingress_dns::POD;
    kubectl(cfg, r, &["-n", "kube-system", "wait", "--for=condition=Ready", pod, "--timeout=180s"], None)?;
    let ip = ingress_dns::pod(cfg, "{.status.podIP}")?;
    let ip: Ipv4Addr = ip.parse().with_context(|| format!("unexpected DNS pod address {ip:?}"))?;
    let mut args = vec!["dns-apply".to_string(), ip.to_string()];
    args.extend(cfg.domains.iter().cloned());
    root_helper(r, &args)
}

fn service_account(cfg: &Config, r: &Runner) -> Result<()> {
    let name = &cfg.service_account;
    let manifest = format!(
        "apiVersion: v1
kind: ServiceAccount
metadata: {{name: {name}, namespace: kube-system}}
---
apiVersion: rbac.authorization.k8s.io/v1
kind: ClusterRoleBinding
metadata: {{name: {name}-cluster-admin-crb}}
roleRef: {{apiGroup: rbac.authorization.k8s.io, kind: ClusterRole, name: cluster-admin}}
subjects: [{{kind: ServiceAccount, name: {name}, namespace: kube-system}}]
"
    );
    apply(cfg, r, &manifest)?;
    let duration = format!("--duration={}", cfg.token_duration);
    let token =
        capture("kubectl", &["--context", &cfg.profile, "-n", "kube-system", "create", "token", name, &duration])?;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(cfg.token_path())
        .with_context(|| format!("writing {}", tools::short(&cfg.token_path())))?;
    // `mode` only applies to new files.
    file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    writeln!(file, "{token}")?;
    r.log(format!("Token saved to {}", tools::short(&cfg.token_path())));
    Ok(())
}

fn api_check(cfg: &Config, r: &Runner) -> Result<()> {
    let token = std::fs::read_to_string(cfg.token_path())
        .with_context(|| format!("no token in {}: create it first", tools::short(&cfg.token_path())))?;
    let view = ["config", "view", "--minify", "--context", &cfg.profile, "-o"];
    let get = |path| capture("kubectl", &[&view[..], &[path]].concat());
    let server = get("jsonpath={.clusters[0].cluster.server}")?;
    let ca = get("jsonpath={.clusters[0].cluster.certificate-authority}")?;
    // The header goes through stdin to keep the token out of the process list and the log.
    r.run_with_input(
        "curl",
        &["-sS", "--fail-with-body", "--cacert", &ca, "-H", "@-", &format!("{server}/apis/networking.k8s.io/v1/ingresses")],
        Some(&format!("Authorization: Bearer {}\n", token.trim())),
    )
}

/// The disk of the VM and its size in bytes, if it is one that can be extended.
pub fn disk(cfg: &Config) -> Result<(PathBuf, u64)> {
    let p = cfg.profile.as_str();
    let profile = profile_config(p).with_context(|| format!("profile {p:?} does not exist"))?;
    ensure!(profile["Driver"] == "kvm2", "only the kvm2 driver is supported");
    ensure!(profile["Nodes"].as_array().is_some_and(|n| n.len() == 1), "only single-node clusters are supported");
    let disk = minikube_home().join(format!("machines/{p}/{p}.rawdisk"));
    let size = std::fs::metadata(&disk).with_context(|| format!("reading {}", disk.display()))?.len();
    Ok((disk, size))
}

fn disk_extend(cfg: &Config, r: &Runner, size_gb: u64, backup: bool) -> Result<()> {
    let p = cfg.profile.as_str();
    let (disk, current) = disk(cfg)?;
    ensure!(
        size_gb << 30 > current,
        "disk is already {:.1} GiB, it can only grow (requested {size_gb} GiB)",
        current as f64 / (1u64 << 30) as f64
    );

    r.run("minikube", &["stop", "-p", p])?;
    // Resizing the file system under a running VM would corrupt it.
    let host = host_state(p);
    ensure!(host == "Stopped", "VM is not stopped (state: {host}), disk left untouched");

    let mut args = vec!["disk-grow".to_string(), disk.to_string_lossy().into_owned(), size_gb.to_string()];
    if backup {
        args.push("--backup".into());
    }
    root_helper(r, &args)?;
    update_profile(p, |v| v["DiskSize"] = (size_gb * 1024).into())?;
    start(p, r)?;
    r.run("minikube", &["-p", p, "ssh", "--", "df", "-h", "/mnt/vda1"])
}

pub fn minikube_home() -> PathBuf {
    let base = std::env::var_os("MINIKUBE_HOME").map(PathBuf::from).or_else(std::env::home_dir).unwrap_or_default();
    if base.ends_with(".minikube") { base } else { base.join(".minikube") }
}

fn profile_path(profile: &str) -> PathBuf {
    minikube_home().join(format!("profiles/{profile}/config.json"))
}

pub fn profile_config(profile: &str) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(profile_path(profile)).ok()?).ok()
}

/// Changes the profile file minikube keeps for the cluster.
pub fn update_profile(profile: &str, change: impl FnOnce(&mut Value)) -> Result<()> {
    let mut value = profile_config(profile).with_context(|| format!("profile {profile:?} does not exist"))?;
    change(&mut value);
    let path = profile_path(profile);
    let tmp = path.with_extension("json.mkctl");
    std::fs::write(&tmp, serde_json::to_string_pretty(&value)?)?;
    std::fs::rename(&tmp, &path).with_context(|| format!("saving {}", path.display()))
}

/// What minikube keeps about one VM, or nothing.
pub fn machine(name: &str) -> Value {
    let path = minikube_home().join(format!("machines/{name}/config.json"));
    std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// CPUs and memory of the primary VM. The profile alone can be wrong: `minikube node add`
/// overwrites the memory there.
pub fn primary_size(name: &str, profile: &Value) -> (Value, Value) {
    let machine = machine(name);
    let pick = |vm: &Value, own: &Value| if vm.as_u64().is_some_and(|n| n > 0) { vm.clone() } else { own.clone() };
    (pick(&machine["Driver"]["CPU"], &profile["CPUs"]), pick(&machine["Driver"]["Memory"], &profile["Memory"]))
}

/// Status of every VM, the primary node first. One broken node makes minikube print `null` for the
/// whole cluster, so then each node is asked about separately.
fn vm_status(profile: &str) -> Vec<Value> {
    // Exits non-zero for a stopped cluster but still prints JSON: an object for one node, an array
    // for several.
    let ask = |extra: &[&str]| -> Value {
        let args = [&["status", "-p", profile, "-o", "json"], extra].concat();
        let out = std::process::Command::new("minikube").args(args).output();
        out.ok().and_then(|o| serde_json::from_slice(&o.stdout).ok()).unwrap_or_default()
    };
    match ask(&[]) {
        Value::Array(nodes) => nodes,
        Value::Null => {
            let names = nodes::names(profile).unwrap_or_default();
            names.iter().map(|n| ask(&["-n", n])).filter(Value::is_object).collect()
        }
        node => vec![node],
    }
}

/// Why nothing can be asked of the cluster now, in words for the user. `None` while it runs.
pub fn down(cfg: &Config) -> Option<String> {
    let p = &cfg.profile;
    if profile_config(p).is_none() {
        return Some(format!("There is no cluster \"{p}\" yet: deploy it first."));
    }
    let vms = vm_status(p);
    let state = |key: &str| vms.first().and_then(|v| v[key].as_str()).unwrap_or("Unknown");
    let stopped = ["Host", "APIServer"].into_iter().any(|key| state(key) != "Running");
    stopped.then(|| format!("The cluster \"{p}\" is not running: start it first."))
}

pub fn ensure_running(cfg: &Config) -> Result<()> {
    down(cfg).map_or(Ok(()), |why| Err(anyhow::Error::msg(why)))
}

fn host_state(profile: &str) -> String {
    vm_status(profile).first().and_then(|v| v["Host"].as_str()).unwrap_or("Unknown").to_string()
}

#[derive(Clone, Debug, Default)]
pub struct Status {
    pub running: bool,
    pub rows: Vec<(&'static str, String)>,
    pub warnings: Vec<String>,
    /// Live details, empty while the cluster is down.
    pub sections: Vec<Section>,
    pub nodes: Vec<Node>,
    /// Addons minikube offers and whether they are on, or why they cannot be listed.
    pub addons: Option<Result<BTreeMap<String, bool>, String>>,
}

pub fn status(cfg: &Config) -> Status {
    let mut s = Status { addons: Some(addon_list(cfg).map_err(|e| format!("{e:#}"))), ..Status::default() };
    s.rows.push(("Profile", cfg.profile.clone()));
    let Some(profile) = profile_config(&cfg.profile) else {
        s.rows.push(("State", "not deployed".into()));
        return s;
    };
    let vms = vm_status(&cfg.profile);
    let live = vms.first().cloned().unwrap_or_default();
    let text = |v: &Value| v.as_str().unwrap_or("Unknown").to_string();
    s.running = live["Host"] == "Running";
    s.rows.push(("Host", text(&live["Host"])));
    s.rows.push(("API server", text(&live["APIServer"])));
    describe(cfg, &profile, Path::new(DNSMASQ_DIR), &mut s);
    if s.running {
        match info::read(cfg, &profile, &vms) {
            Ok((nodes, sections)) => (s.nodes, s.sections) = (nodes, sections),
            Err(e) => s.warnings.push(format!("Cannot read cluster details: {e:#}")),
        }
        if let Some(Ok(addons)) = &s.addons {
            let on: Vec<_> = addons.iter().filter(|(_, on)| **on).map(|(name, _)| name.as_str()).collect();
            s.rows.push(("Addons", format!("ingress, {}", on.join(", ")).trim_end_matches(", ").to_string()));
        }
    }
    s
}

/// Static facts from the minikube profile, and where they differ from our config.
fn describe(cfg: &Config, profile: &Value, dns_dir: &Path, s: &mut Status) {
    let k8s = &profile["KubernetesConfig"];
    let version = k8s["KubernetesVersion"].as_str().unwrap_or("?").trim_start_matches('v').to_string();
    let runtime = k8s["ContainerRuntime"].as_str().unwrap_or("?").to_string();
    let disk_mb = profile["DiskSize"].as_u64().unwrap_or(0);
    let nodes = profile["Nodes"].as_array().cloned().unwrap_or_default();
    let ips: Vec<&str> = nodes.iter().filter_map(|n| n["IP"].as_str()).collect();

    if version != cfg.kubernetes_version {
        s.warnings.push(format!("Kubernetes is {version}, config says {}", cfg.kubernetes_version));
    }
    if !cfg.container_runtime.is_empty() && runtime != cfg.container_runtime {
        s.warnings.push(format!("Runtime is {runtime}, config says {}", cfg.container_runtime));
    }
    if disk_mb < cfg.disk_gb * 1000 {
        s.warnings.push(format!("Disk is {disk_mb} MB, config says {} GB", cfg.disk_gb));
    }
    for d in &cfg.domains {
        let conf = std::fs::read_to_string(dns_dir.join(format!("{d}.conf"))).unwrap_or_default();
        match conf.trim().rsplit_once('/') {
            None => s.warnings.push(format!("DNS for .{d} is not set up")),
            Some((_, ip)) if !ips.contains(&ip) => {
                s.warnings.push(format!("DNS for .{d} points to {ip}, which is not a cluster node"));
            }
            _ => {}
        }
    }
    let field = |v: &Value| v.as_str().unwrap_or("?").to_string();
    s.rows.push(("Driver", format!("{}, CNI {}", field(&profile["Driver"]), field(&k8s["CNI"]))));
    let image = vm_image::name(&machine(&cfg.profile), profile);
    if !image.is_empty() {
        s.rows.push(("VM image", image));
    }
    if let Some(ip) = ips.first() {
        s.rows.push(("API address", format!("https://{ip}:{}", nodes[0]["Port"].as_u64().unwrap_or(8443))));
    }
    s.rows.push(("Kubernetes", version));
    s.rows.push(("Runtime", runtime));
    s.rows.push(("Nodes", ips.join(", ")));
    let (cpus, memory) = primary_size(&cfg.profile, profile);
    let label = if nodes.len() > 1 { "Primary VM" } else { "Resources" };
    s.rows.push((label, format!("{cpus} CPU, {memory} MB RAM, {disk_mb} MB disk")));
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn describe_reports_drift_and_stale_dns() {
        let dir = std::env::temp_dir().join(format!("mkctl-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("ok.test.conf"), "server=/.ok.test/10.0.0.1\n").unwrap();
        std::fs::write(dir.join("old.test.conf"), "server=/.old.test/10.0.0.9\n").unwrap();
        let cfg = Config {
            domains: ["ok.test", "old.test", "none.test"].map(String::from).to_vec(),
            ..Config::default()
        };
        let profile = json!({
            "DiskSize": 30720, "CPUs": 8, "Memory": 16384, "Nodes": [{"IP": "10.0.0.1"}],
            "KubernetesConfig": {"KubernetesVersion": "v1.37.3", "ContainerRuntime": "docker"}
        });
        let mut s = Status::default();
        describe(&cfg, &profile, &dir, &mut s);
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!(s.warnings.len(), 3, "{:?}", s.warnings);
        assert!(s.warnings[0].contains("docker"));
        assert!(s.warnings[1].contains("10.0.0.9"));
        assert!(s.warnings[2].contains(".none.test is not set up"));
    }

    #[test]
    fn data_losing_actions_need_confirmation() {
        let cfg = Config::default();
        for (_, _, actions) in MENU {
            for a in *actions {
                let risky = matches!(a, Action::Destroy | Action::Addons | Action::StorageClasses | Action::DiskExtend { .. });
                assert_eq!(a.confirmation(&cfg).is_some(), risky, "{a:?}");
            }
        }
    }

    #[test]
    fn start_args_follow_config() {
        let mut cfg = Config::default();
        assert!(!start_args(&cfg, "").iter().any(|a| a.starts_with("--iso-url")));
        cfg.flags.insert("extra-config".into(), json!(["a=1,2", "b=3"]));
        cfg.flags.insert("preload".into(), false.into());
        cfg.extra_start_args = vec!["--nodes=2".into()];
        let args = start_args(&cfg, "file:///x.iso");
        assert!(args.contains(&"--container-runtime=containerd".to_string()));
        assert!(args.contains(&"--disk-size=30g".to_string()));
        let tail = ["--iso-url=file:///x.iso", "--extra-config=a=1,2", "--extra-config=b=3", "--preload=false", "--nodes=2"];
        assert_eq!(args[args.len() - 5..], tail);
    }
}
