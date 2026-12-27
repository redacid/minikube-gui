//! The settings form: one description of every parameter, drawn by both the GUI and the TUI.
use crate::ai;
use crate::config::{Config, INGRESS_DNS_KINDS};
use crate::longhorn;
use crate::storage;
use crate::vm_image;
use anyhow::{Context, Result, bail};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

pub type Rgb = (u8, u8, u8);

pub const BLUE: Rgb = (96, 165, 250);
pub const GREEN: Rgb = (74, 222, 128);
pub const PURPLE: Rgb = (192, 132, 252);
pub const CYAN: Rgb = (34, 211, 238);
pub const ORANGE: Rgb = (251, 146, 60);
pub const PINK: Rgb = (244, 114, 182);
pub const YELLOW: Rgb = (250, 204, 21);
pub const RED: Rgb = (248, 113, 113);
pub const TEAL: Rgb = (45, 212, 191);
pub const SLATE: Rgb = (148, 163, 184);

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Text,
    Number,
    /// Holds the value minikube uses when the flag is absent.
    Switch(bool),
    Choice(&'static [&'static str]),
    /// Like `Choice`, but any other text is accepted too.
    Suggest(&'static [&'static str]),
    /// Text with a button to choose a local ISO file.
    Iso,
    /// One item per line.
    List,
    /// A list ticked from what minikube offers.
    Addons,
    /// A folder, typed or picked from the ones searched for commands.
    InstallDir,
    /// Text that is not shown.
    Secret,
    /// A model of the assistant, typed or chosen from what the provider has, see `ai::models`.
    Model,
    /// One of the published versions, see `offers`.
    KubernetesVersion,
    /// `StorageClass` items as JSON.
    StorageClasses,
}

pub struct Field {
    /// A `Config` field, or else the name of a `minikube start` flag.
    pub key: &'static str,
    pub label: &'static str,
    /// Shown in an empty input: the default or an example.
    pub hint: &'static str,
    pub kind: Kind,
}

pub struct Group {
    pub title: &'static str,
    pub color: Rgb,
    pub fields: &'static [Field],
}

const fn f(key: &'static str, label: &'static str, hint: &'static str, kind: Kind) -> Field {
    Field { key, label, hint, kind }
}

use Kind::*;

pub const GROUPS: &[Group] = &[
    Group { title: "Cluster", color: BLUE, fields: &[
        f("profile", "Profile name", "minikube", Text),
        f("kubernetes_version", "Kubernetes version", "1.37.3", KubernetesVersion),
        f("driver", "Driver", "auto", Choice(&["", "kvm2", "qemu2", "docker", "podman", "virtualbox", "vmware", "ssh", "none"])),
        f("container_runtime", "Container runtime", "auto", Choice(&["", "containerd", "cri-o", "docker"])),
        f("nodes", "Nodes", "1", Number),
        f("namespace", "Default namespace", "default", Text),
        f("ha", "High availability control plane", "", Switch(false)),
        f("feature-gates", "Feature gates", "Name=true,Other=false", Text),
        f("extra-config", "Component options", "kubelet.max-pods=200", List),
        f("cert-expiration", "Certificate lifetime", "26280h0m0s", Text),
    ]},
    Group { title: "Resources", color: GREEN, fields: &[
        f("cpus", "CPUs", "8", Number),
        f("memory", "Memory", "16G", Text),
        f("disk_gb", "Disk, GB", "30", Number),
        f("extra-disks", "Extra disks", "0", Number),
        f("gpus", "GPUs (docker driver)", "all, nvidia or amd", Text),
    ]},
    Group { title: "VM image and KVM", color: PURPLE, fields: &[
        f("vm_image", "VM image (patched: for Longhorn)", "", Choice(vm_image::KINDS)),
        f("iso_url", "Own VM image: file or address", "used when own is chosen", Iso),
        f("base-image", "Base image (docker, podman)", "standard kicbase image", Text),
        f("kvm-network", "KVM network", "default", Text),
        f("kvm-qemu-uri", "KVM connection URI", "qemu:///system", Text),
        f("kvm-numa-count", "KVM NUMA nodes", "1", Number),
        f("qemu-firmware-path", "QEMU firmware path", "", Text),
        f("kvm-gpu", "KVM GPU passthrough", "", Switch(false)),
        f("kvm-hidden", "Hide hypervisor from guest", "", Switch(false)),
    ]},
    Group { title: "Network", color: CYAN, fields: &[
        f("cni", "CNI plug-in or manifest path", "auto", Suggest(&["", "bridge", "calico", "cilium", "flannel", "kindnet", "false"])),
        f("service-cluster-ip-range", "Service IP range", "10.96.0.0/12", Text),
        f("dns-domain", "Cluster DNS domain", "cluster.local", Text),
        f("network", "Network name", "", Text),
        f("static-ip", "Static IP (docker, podman)", "192.168.49.10", Text),
        f("subnet", "Subnet (docker, podman)", "192.168.49.0", Text),
        f("listen-address", "Listen address (docker, podman)", "127.0.0.1", Text),
        f("ports", "Published ports (docker, podman)", "8080:80", List),
        f("apiserver-port", "API server port", "8443", Number),
        f("apiserver-name", "API server certificate name", "minikubeCA", Text),
        f("apiserver-names", "Extra API server names", "k8s.example.test", List),
        f("apiserver-ips", "Extra API server IPs", "10.0.0.5", List),
        f("host-dns-resolver", "Use host DNS resolver (VirtualBox)", "", Switch(true)),
        f("dns-proxy", "DNS proxy (VirtualBox)", "", Switch(false)),
    ]},
    Group { title: "Images and registries", color: ORANGE, fields: &[
        f("image-repository", "Image repository", "", Text),
        f("image-mirror-country", "Image mirror country", "", Text),
        f("registry-mirror", "Registry mirrors", "https://mirror.example.test", List),
        f("insecure-registry", "Insecure registries", "10.0.0.0/24", List),
        f("binary-mirror", "Kubernetes binary mirror", "", Text),
        f("cri-socket", "CRI socket path", "", Text),
        f("docker-env", "Docker environment", "HTTP_PROXY=http://proxy:3128", List),
        f("docker-opt", "Docker daemon options", "debug", List),
        f("cache-images", "Cache images", "", Switch(true)),
        f("preload", "Use preloaded images", "", Switch(true)),
    ]},
    Group { title: "Mounts", color: PINK, fields: &[
        f("mount", "Mount a host directory", "", Switch(false)),
        f("disable-driver-mounts", "Disable driver mounts", "", Switch(false)),
        f("mount-string", "Mount", "/host/path:/vm/path", Text),
        f("mount-type", "Mount type", "9p", Text),
        f("mount-uid", "Mount user", "docker", Text),
        f("mount-gid", "Mount group", "docker", Text),
        f("mount-ip", "Mount server IP", "", Text),
        f("mount-port", "Mount server port", "0", Number),
        f("mount-msize", "9p packet size", "262144", Number),
        f("mount-9p-version", "9p version", "9p2000.L", Text),
        f("mount-options", "Mount options", "cache=fscache", List),
        f("nfs-share", "NFS shares", "/host/path", List),
        f("nfs-shares-root", "NFS shares root", "/nfsshares", Text),
    ]},
    Group { title: "Addons and host DNS", color: YELLOW, fields: &[
        f("addons", "Addons (ingress and an ingress DNS are always on)", "none", Addons),
        f("ingress_dns", "Ingress DNS (native: one node only)", "", Choice(INGRESS_DNS_KINDS)),
        f("domains", "Domains served by the cluster", "local.domain", List),
        f("metrics_server", "metrics-server version", "latest", Suggest(&["latest"])),
        f("install-addons", "Install addons at start", "", Switch(true)),
    ]},
    Group { title: "Storage classes", color: PINK, fields: &[
        f("storage_classes", "Storage classes", "none", StorageClasses),
    ]},
    Group { title: "Longhorn", color: GREEN, fields: &[
        f("longhorn", "Install Longhorn with a new cluster", "", Switch(false)),
        f("longhorn_version", "Longhorn version", longhorn::VERSION, Suggest(&[longhorn::VERSION, "latest"])),
        f("longhorn_data_path", "Folder for volumes on the nodes", "/data/longhorn", Text),
        f("longhorn_replicas", "Copies of each volume, on different nodes", "1", Number),
        f("longhorn_reclaim", "Volume after its claim is deleted", "", Choice(storage::RECLAIM)),
        f("longhorn_default", "Make longhorn the default class", "", Switch(false)),
    ]},
    Group { title: "Access", color: RED, fields: &[
        f("service_account", "Admin service account", "mkctl-admin", Text),
        f("token_duration", "Token lifetime", "8760h", Text),
        f("token_file", "Token file", "sa-token.txt", Text),
        f("embed-certs", "Embed certificates in kubeconfig", "", Switch(false)),
        f("keep-context", "Keep current kubectl context", "", Switch(false)),
    ]},
    Group { title: "SSH", color: TEAL, fields: &[
        f("ssh-ip-address", "Address (ssh driver)", "", Text),
        f("ssh-user", "User (ssh driver)", "root", Text),
        f("ssh-key", "Key file (ssh driver)", "", Text),
        f("ssh-port", "Port (ssh driver)", "22", Number),
        f("native-ssh", "Built-in SSH client", "", Switch(true)),
    ]},
    Group { title: "Startup and advanced", color: SLATE, fields: &[
        f("wait", "Wait for components", "apiserver,system_pods", Text),
        f("wait-timeout", "Wait timeout", "6m0s", Text),
        f("auto-pause-interval", "Auto-pause interval", "1m0s", Text),
        f("uuid", "VM UUID", "", Text),
        f("delete-on-failure", "Delete and retry on failure", "", Switch(false)),
        f("force", "Skip safety checks (--force)", "", Switch(false)),
        f("force-systemd", "Force systemd cgroups", "", Switch(false)),
        f("auto-update-drivers", "Update drivers automatically", "", Switch(true)),
        f("disable-metrics", "Disable metrics reporting", "", Switch(false)),
        f("disable-optimizations", "Disable optimizations", "", Switch(false)),
        f("disable-coredns-log", "Disable CoreDNS logging", "", Switch(false)),
        f("extra_start_args", "Other minikube start arguments", "--dry-run", List),
    ]},
    Group { title: "Assistant", color: PINK, fields: &[
        f("ai_provider", "Who answers: Claude Code, Codex, or an API", "", Choice(&ai::PROVIDERS)),
        f("ai_model", "Model", "default of the provider", Model),
        f("ai_url", "Address of the API", "official, or http://localhost:11434/v1", Text),
        f("ai_key", "Key of the API", "not needed for Claude Code and Codex", Secret),
    ] },
    Group { title: "Application", color: TEAL, fields: &[
        f("install_dir", "Install tools into", "/usr/local/bin", InstallDir),
        f("check_updates", "Look for new versions of mkctl at the start and every hour", "", Switch(true)),
        f("github_token", "GitHub token, for more requests an hour", "not set, 60 requests an hour", Secret),
    ] },
];

/// What an addon does. minikube itself only reports the maintainer and a link. Kept to one line,
/// so that it fits the text interface; an addon added by a newer minikube has none.
pub fn addon_hint(name: &str) -> Option<&'static str> {
    Some(match name {
        "ambassador" => "Ambassador API gateway: opens services through Ingress and Mapping resources",
        "amd-gpu-device-plugin" => "Lets pods request AMD GPUs",
        "auto-pause" => "Pauses Kubernetes when it is idle, to save host CPU",
        "cloud-spanner" => "Local emulator of the Google Cloud Spanner database",
        "csi-hostpath-driver" => "CSI volumes on the disk of the node, with snapshot support. Needs volumesnapshots",
        "dashboard" => "Official Kubernetes web dashboard",
        "default-storageclass" => "Creates the default StorageClass, so that volume claims work without naming one",
        "efk" => "Log collection and search: Elasticsearch, Fluentd and Kibana. Needs a lot of memory",
        "freshpod" => "Restarts pods when a new version of their image is built",
        "gcp-auth" => "Gives pods your Google Cloud credentials from this computer",
        "gvisor" => "Sandboxed runtime for untrusted pods. Needs containerd",
        "headlamp" => "Headlamp, a web interface for Kubernetes",
        "inaccel" => "InAccel operator for FPGA accelerators",
        "inspektor-gadget" => "eBPF tools to debug and inspect pods and nodes",
        "istio" => "Istio service mesh, default profile. Needs istio-provisioner",
        "istio-provisioner" => "Operator that installs Istio. Enable it together with istio",
        "kong" => "Kong Ingress Controller, an API gateway",
        "kubeflow" => "Machine learning platform. Large: also installs Istio, Knative and cert-manager",
        "kubetail" => "Web interface to follow logs of many pods at once",
        "kubevirt" => "Runs virtual machines as Kubernetes resources. Needs nested virtualization",
        "logviewer" => "Simple web page with pod logs",
        "metallb" => "Gives LoadBalancer services an IP address from a range you configure",
        "metrics-server" => "CPU and memory usage for kubectl top and autoscaling",
        "nvidia-device-plugin" => "Lets pods request NVIDIA GPUs",
        "nvidia-driver-installer" => "Installs NVIDIA drivers inside the VM, for GPU passthrough",
        "nvidia-gpu-device-plugin" => "Deprecated: use nvidia-device-plugin",
        "olm" => "Operator Lifecycle Manager: installs and updates operators",
        "pod-security-policy" => "Obsolete: Kubernetes 1.25 removed PodSecurityPolicy",
        "portainer" => "Portainer, a web interface to manage containers and Kubernetes",
        "registry" => "Image registry inside the cluster",
        "registry-aliases" => "Extra domain names for the registry addon",
        "registry-creds" => "Credentials for pulling images from private registries such as ECR, GCR and Docker",
        "storage-provisioner" => "Creates hostPath volumes for claims of the standard StorageClass",
        "storage-provisioner-rancher" => "Rancher local-path volumes on the node where the pod runs, works with several nodes",
        "volcano" => "Batch scheduler for machine learning and other heavy jobs",
        "volumesnapshots" => "Volume snapshot resources and their controller. Used by csi-hostpath-driver",
        "yakd" => "YAKD, a web dashboard with live search",
        _ => return None,
    })
}

/// `file://` URL of a local path. Characters that would end or change the path are escaped.
pub fn file_url(path: &str) -> String {
    let escaped = path.replace('%', "%25").replace(' ', "%20").replace('#', "%23").replace('?', "%3F");
    format!("file://{escaped}")
}

/// The path in a `file://` URL.
pub fn file_path(url: &str) -> Option<String> {
    let path = url.strip_prefix("file://")?;
    Some(path.replace("%3F", "?").replace("%23", "#").replace("%20", " ").replace("%25", "%"))
}

/// Adds `item` to a list with one item per line, or takes it out.
pub fn toggle_item(list: &mut String, item: &str) {
    let mut items: Vec<&str> = list.lines().filter(|l| !l.is_empty()).collect();
    match items.iter().position(|i| *i == item) {
        Some(at) => _ = items.remove(at),
        None => items.push(item),
    }
    *list = items.join("\n");
}

/// Values being edited, as text. `base` keeps whatever the form does not show.
pub struct Form {
    base: Config,
    pub values: BTreeMap<&'static str, String>,
    saved: BTreeMap<&'static str, String>,
}

fn fields() -> impl Iterator<Item = &'static Field> {
    GROUPS.iter().flat_map(|g| g.fields)
}

pub fn field(key: &str) -> Option<&'static Field> {
    fields().find(|f| f.key == key)
}

fn to_text(value: Option<&Value>, kind: Kind) -> String {
    match (value, kind) {
        (None | Some(Value::Null), Switch(default)) => default.to_string(),
        (None | Some(Value::Null), _) => String::new(),
        (Some(Value::String(s)), _) => s.clone(),
        (Some(list), StorageClasses) => list.to_string(),
        (Some(Value::Array(items)), _) => {
            items.iter().map(|v| to_text(Some(v), Text)).collect::<Vec<_>>().join("\n")
        }
        (Some(other), _) => other.to_string(),
    }
}

/// `None` means "leave it to minikube".
fn from_text(field: &Field, text: &str) -> Result<Option<Value>> {
    let text = text.trim();
    Ok(match field.kind {
        List | Addons => {
            let items: Vec<Value> = text.lines().map(str::trim).filter(|l| !l.is_empty()).map(Value::from).collect();
            (!items.is_empty()).then(|| items.into())
        }
        StorageClasses => {
            let mut classes = storage::from_form(text);
            classes.iter_mut().for_each(storage::StorageClass::clean);
            Some(serde_json::to_value(classes)?)
        }
        Switch(default) => {
            let on = text == "true";
            (on != default).then(|| on.into())
        }
        _ if text.is_empty() => None,
        Number => {
            let n: u32 = text.parse().ok().with_context(|| format!("{}: enter a whole number", field.label))?;
            Some(n.into())
        }
        _ => Some(text.into()),
    })
}

impl Form {
    pub fn new(base: Config) -> Self {
        let json = serde_json::to_value(&base).expect("config is plain data");
        let values: BTreeMap<_, _> = fields()
            .map(|f| (f.key, to_text(json.get(f.key).or_else(|| json["flags"].get(f.key)), f.kind)))
            .collect();
        Self { base, saved: values.clone(), values }
    }

    pub fn to_config(&self) -> Result<Config> {
        let mut json = serde_json::to_value(&self.base)?;
        let Value::Object(mut flags) = json["flags"].take() else { unreachable!("flags is a map") };
        let core: &mut Map<String, Value> = json.as_object_mut().context("config is a map")?;
        for field in fields() {
            let value = from_text(field, &self.values[field.key])?;
            if core.contains_key(field.key) {
                let value = match (value, field.kind) {
                    (Some(value), _) => value,
                    (None, List | Addons) => Value::Array(vec![]),
                    (None, Switch(default)) => default.into(),
                    (None, Number) => bail!("{}: enter a whole number", field.label),
                    (None, _) => "".into(),
                };
                core.insert(field.key.into(), value);
            } else if let Some(value) = value {
                flags.insert(field.key.into(), value);
            } else {
                flags.remove(field.key);
            }
        }
        core.insert("flags".into(), flags.into());
        let cfg: Config = serde_json::from_value(json)?;
        cfg.validate()?;
        Ok(cfg)
    }

    /// Takes an image of the user and chooses it, or it would be ignored.
    pub fn set_iso(&mut self, url: String) {
        if !url.is_empty() {
            self.values.insert("vm_image", "own".into());
        }
        self.values.insert("iso_url", url);
    }

    pub fn saved(&self, key: &str) -> &str {
        self.saved.get(key).map_or("", String::as_str)
    }

    pub fn is_changed(&self, key: &str) -> bool {
        self.values.get(key) != self.saved.get(key)
    }

    pub fn dirty(&self) -> bool {
        self.values != self.saved
    }

    /// Takes over settings saved elsewhere and keeps the edits not saved here yet.
    pub fn rebase(&mut self, saved: Self) {
        let edits: Vec<_> = self.values.iter().filter(|(k, _)| self.is_changed(k)).map(|(k, v)| (*k, v.clone())).collect();
        *self = saved;
        self.values.extend(edits);
    }

    pub fn revert(&mut self) {
        self.values = self.saved.clone();
    }

    pub fn load_defaults(&mut self) {
        self.values = Form::new(Config::default()).values;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rebase_keeps_unsaved_edits() {
        let mut form = Form::new(Config::default());
        form.values.insert("cpus", "3".into());
        form.rebase(Form::new(Config { disk_gb: 77, ..Config::default() }));
        let cfg = form.to_config().unwrap();
        assert_eq!((cfg.cpus, cfg.disk_gb, form.is_changed("disk_gb")), (3, 77, false));
    }

    #[test]
    fn form_round_trips_and_stores_only_changed_flags() {
        let mut cfg = Config::default();
        cfg.flags.insert("some-future-flag".into(), "x".into());
        let mut form = Form::new(cfg.clone());
        assert_eq!(form.to_config().unwrap(), cfg);
        assert!(!form.dirty());

        form.values.insert("nodes", "3".into());
        form.values.insert("preload", "false".into());
        form.values.insert("extra-config", "kubelet.a=1,2\n\n scheduler.b=3 ".into());
        form.values.insert("cpus", "4".into());
        assert!(form.is_changed("nodes") && !form.is_changed("memory"));
        let out = form.to_config().unwrap();
        assert_eq!(out.cpus, 4);
        assert_eq!(out.flags.len(), 4);
        assert_eq!(out.flags["extra-config"], serde_json::json!(["kubelet.a=1,2", "scheduler.b=3"]));
        assert_eq!(Form::new(out.clone()).to_config().unwrap(), out);

        form.values.insert("preload", "true".into());
        form.values.insert("nodes", String::new());
        assert_eq!(form.to_config().unwrap().flags.len(), 2);
    }

    #[test]
    fn switches_of_the_application_are_stored_both_ways() {
        let mut form = Form::new(Config::default());
        assert_eq!(form.values["longhorn"], "false");
        form.values.insert("longhorn", "true".into());
        let on = form.to_config().unwrap();
        assert!(on.longhorn);
        let mut form = Form::new(on);
        form.values.insert("longhorn", "false".into());
        assert!(!form.to_config().unwrap().longhorn);
    }

    #[test]
    fn bad_input_names_the_field() {
        for (key, value, label) in [("cpus", "", "CPUs"), ("nodes", "two", "Nodes"), ("memory", "lots", "memory")] {
            let mut form = Form::new(Config::default());
            form.values.insert(key, value.into());
            let error = form.to_config().unwrap_err().to_string();
            assert!(error.contains(label), "{error}");
        }
    }

    #[test]
    fn keys_are_unique_and_cover_the_config() {
        let mut keys: Vec<_> = fields().map(|f| f.key).collect();
        let total = keys.len();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), total);
        let json = serde_json::to_value(Config::default()).unwrap();
        for key in json.as_object().unwrap().keys().filter(|k| *k != "flags") {
            assert!(keys.contains(&key.as_str()), "{key} has no field");
        }
    }

    #[test]
    fn addon_hints_fit_one_line() {
        assert!(addon_hint("dashboard").is_some() && addon_hint("no-such-addon").is_none());
        let long = Config::default().addons.iter().find(|a| addon_hint(a).is_none_or(|h| h.len() > 100)).cloned();
        assert_eq!(long, None);
    }

    #[test]
    fn local_files_become_urls() {
        assert_eq!(file_url("/iso/minikube-amd64.iso"), "file:///iso/minikube-amd64.iso");
        assert_eq!(file_url("/мої iso/a#1?100%.iso"), "file:///мої%20iso/a%231%3F100%25.iso");
        assert_eq!(file_path("file:///мої%20iso/a%231%3F100%25.iso").as_deref(), Some("/мої iso/a#1?100%.iso"));
    }

    #[test]
    fn items_toggle() {
        let mut list = "a\nb".to_string();
        toggle_item(&mut list, "a");
        toggle_item(&mut list, "c");
        assert_eq!(list, "b\nc");
        let mut one = String::new();
        toggle_item(&mut one, "x");
        toggle_item(&mut one, "x");
        assert_eq!(one, "");
    }
}
