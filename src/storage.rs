//! Storage classes: the ones kept in the settings, templates for new ones, and applying them.
use crate::config::{Config, is_dns_name};
use crate::ops;
use crate::run::{Runner, capture};
use crate::settings::{Field, Kind};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

const DEFAULT_CLASS: &str = "storageclass.kubernetes.io/is-default-class";
const MANAGED_BY: &str = "app.kubernetes.io/managed-by";
/// Kubernetes refuses to change these in an existing class.
const FIXED: [&str; 4] = ["provisioner", "parameters", "reclaimPolicy", "volumeBindingMode"];

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct StorageClass {
    pub enabled: bool,
    pub name: String,
    pub provisioner: String,
    pub reclaim_policy: String,
    pub volume_binding_mode: String,
    pub allow_expansion: bool,
    pub default: bool,
    /// `key=value` items.
    pub parameters: Vec<String>,
    pub mount_options: Vec<String>,
}

impl Default for StorageClass {
    fn default() -> Self {
        Self {
            enabled: true,
            name: String::new(),
            provisioner: String::new(),
            reclaim_policy: "Delete".into(),
            volume_binding_mode: "Immediate".into(),
            allow_expansion: false,
            default: false,
            parameters: vec![],
            mount_options: vec![],
        }
    }
}

const fn f(key: &'static str, label: &'static str, hint: &'static str, kind: Kind) -> Field {
    Field { key, label, hint, kind }
}

pub const RECLAIM: &[&str] = &["Delete", "Retain"];

/// What can be edited in a class, for the GUI and the TUI.
pub const FIELDS: &[Field] = &[
    f("name", "Name", "my-class", Kind::Text),
    f("provisioner", "Provisioner", "example.com/driver", Kind::Text),
    f("reclaim_policy", "Volume after its claim is deleted", "", Kind::Choice(RECLAIM)),
    f("volume_binding_mode", "Create the volume", "", Kind::Choice(&["Immediate", "WaitForFirstConsumer"])),
    f("allow_expansion", "Volumes can grow", "", Kind::Switch(false)),
    f("default", "Default class", "", Kind::Switch(false)),
    f("parameters", "Parameters of the provisioner", "type=gp3", Kind::List),
    f("mount_options", "Mount options", "noatime", Kind::List),
];

/// Starting points for a new class.
pub const TEMPLATES: [&str; 5] = [
    "hostPath, one node",
    "CSI hostpath, with snapshots",
    "Rancher local path, several nodes",
    "Longhorn, copies on several nodes",
    "Empty, for any other provisioner",
];

pub fn template(index: usize) -> StorageClass {
    let (name, provisioner, mode) = match index {
        0 => ("my-hostpath", "k8s.io/minikube-hostpath", "Immediate"),
        1 => ("my-csi-hostpath", "hostpath.csi.k8s.io", "Immediate"),
        2 => ("my-local-path", "rancher.io/local-path", "WaitForFirstConsumer"),
        3 => ("my-longhorn", "driver.longhorn.io", "Immediate"),
        _ => ("my-class", "", "Immediate"),
    };
    let longhorn = index == 3;
    let parameters = if longhorn { &["numberOfReplicas=2", "staleReplicaTimeout=30", "fsType=ext4"][..] } else { &[] };
    StorageClass {
        name: name.into(),
        provisioner: provisioner.into(),
        volume_binding_mode: mode.into(),
        allow_expansion: longhorn,
        parameters: parameters.iter().map(|p| p.to_string()).collect(),
        ..Default::default()
    }
}

/// Stand-ins for the AWS classes, so that manifests written for EKS work unchanged.
pub fn defaults() -> Vec<StorageClass> {
    [("efs-sc", 0), ("gp3", 1)].map(|(name, t)| StorageClass { name: name.into(), ..template(t) }).into()
}

/// Adds a class from a template under a name that is still free.
pub fn add(classes: &mut Vec<StorageClass>, index: usize) {
    let mut new = template(index);
    let base = new.name.clone();
    let mut n = 2;
    while classes.iter().any(|c| c.name == new.name) {
        new.name = format!("{base}-{n}");
        n += 1;
    }
    classes.push(new);
}

/// The settings form keeps the classes as JSON text.
pub fn from_form(text: &str) -> Vec<StorageClass> {
    serde_json::from_str(text).unwrap_or_default()
}

pub fn to_form(classes: &[StorageClass]) -> String {
    serde_json::to_string(classes).expect("classes are plain data")
}

impl StorageClass {
    /// A field as text; list items are on separate lines.
    pub fn get(&self, key: &str) -> String {
        match key {
            "name" => self.name.clone(),
            "provisioner" => self.provisioner.clone(),
            "reclaim_policy" => self.reclaim_policy.clone(),
            "volume_binding_mode" => self.volume_binding_mode.clone(),
            "allow_expansion" => self.allow_expansion.to_string(),
            "default" => self.default.to_string(),
            "parameters" => self.parameters.join("\n"),
            "mount_options" => self.mount_options.join("\n"),
            _ => unreachable!("no field {key}"),
        }
    }

    /// Keeps the text as typed, blank lines included; `clean` tidies it up on saving.
    pub fn set(&mut self, key: &str, text: &str) {
        let lines = || if text.is_empty() { vec![] } else { text.split('\n').map(String::from).collect() };
        match key {
            "name" => self.name = text.into(),
            "provisioner" => self.provisioner = text.into(),
            "reclaim_policy" => self.reclaim_policy = text.into(),
            "volume_binding_mode" => self.volume_binding_mode = text.into(),
            "allow_expansion" => self.allow_expansion = text == "true",
            "default" => self.default = text == "true",
            "parameters" => self.parameters = lines(),
            "mount_options" => self.mount_options = lines(),
            _ => unreachable!("no field {key}"),
        }
    }

    pub fn clean(&mut self) {
        for text in [&mut self.name, &mut self.provisioner] {
            *text = text.trim().to_string();
        }
        for list in [&mut self.parameters, &mut self.mount_options] {
            *list = list.iter().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
        }
    }

    /// The addon that provides the provisioner, for the ones minikube has.
    pub fn addon(&self) -> Option<&'static str> {
        match self.provisioner.trim() {
            "k8s.io/minikube-hostpath" => Some("storage-provisioner"),
            "hostpath.csi.k8s.io" => Some("csi-hostpath-driver"),
            "rancher.io/local-path" => Some("storage-provisioner-rancher"),
            _ => None,
        }
    }

    /// Why this class would not work as set with these addons selected.
    pub fn warning<S: AsRef<str>>(&self, addons: &[S]) -> Option<String> {
        let selected = |addon: &str| addons.iter().any(|a| a.as_ref() == addon);
        let name = &self.name;
        match self.addon() {
            _ if !self.enabled => None,
            Some(addon) if !selected(addon) => Some(format!("{name} needs the {addon} addon, which is not selected")),
            // On every start that addon makes the class of minikube the only default.
            _ if self.default && selected("default-storageclass") => {
                Some(format!("{name} is the default only until the next start: deselect the default-storageclass addon"))
            }
            _ => None,
        }
    }

    fn validate(&self) -> Result<()> {
        let name = &self.name;
        ensure!(is_dns_name(name) && *name == name.to_lowercase(), "invalid storage class name {name:?}");
        let plain = |c: char| c.is_ascii_alphanumeric() || "-_./".contains(c);
        ensure!(
            !self.provisioner.is_empty() && self.provisioner.chars().all(plain),
            "storage class {name}: enter a provisioner such as hostpath.csi.k8s.io"
        );
        for (key, value) in [("reclaim_policy", &self.reclaim_policy), ("volume_binding_mode", &self.volume_binding_mode)] {
            let field = FIELDS.iter().find(|f| f.key == key).expect("the field exists");
            let Kind::Choice(options) = field.kind else { unreachable!("{key} is a choice") };
            ensure!(options.contains(&value.as_str()), "storage class {name}: {key} is one of {}", options.join(", "));
        }
        for p in &self.parameters {
            ensure!(p.split_once('=').is_some_and(|(k, _)| !k.is_empty()), "storage class {name}: write parameter {p:?} as key=value");
        }
        Ok(())
    }

    fn manifest(&self) -> Value {
        let mut out = json!({
            "apiVersion": "storage.k8s.io/v1",
            "kind": "StorageClass",
            "metadata": {
                "name": self.name,
                "labels": {MANAGED_BY: "mkctl"},
                "annotations": {DEFAULT_CLASS: self.default.to_string()},
            },
            "provisioner": self.provisioner,
            "reclaimPolicy": self.reclaim_policy,
            "volumeBindingMode": self.volume_binding_mode,
            "allowVolumeExpansion": self.allow_expansion,
        });
        if !self.parameters.is_empty() {
            let pairs = self.parameters.iter().filter_map(|p| p.split_once('='));
            out["parameters"] = pairs.map(|(k, v)| (k.to_string(), v.into())).collect::<Map<_, _>>().into();
        }
        if !self.mount_options.is_empty() {
            out["mountOptions"] = self.mount_options.clone().into();
        }
        out
    }
}

pub fn validate(classes: &[StorageClass]) -> Result<()> {
    for (i, class) in classes.iter().enumerate() {
        class.validate()?;
        ensure!(!classes[..i].iter().any(|c| c.name == class.name), "two storage classes are named {}", class.name);
    }
    ensure!(classes.iter().filter(|c| c.enabled && c.default).count() <= 1, "only one storage class can be the default");
    Ok(())
}

/// The storage classes in the cluster.
pub fn live(cfg: &Config) -> Result<Vec<Value>> {
    let out = capture("kubectl", &["--context", &cfg.profile, "get", "storageclass", "-o", "json"])?;
    let mut list: Value = serde_json::from_str(&out).context("reading the storage classes")?;
    Ok(list["items"].as_array_mut().map(std::mem::take).unwrap_or_default())
}

pub fn name_of(live: &Value) -> &str {
    live["metadata"]["name"].as_str().unwrap_or_default()
}

pub fn is_default(live: &Value) -> bool {
    live["metadata"]["annotations"][DEFAULT_CLASS] == "true"
}

fn must_recreate(live: &Value, wanted: &Value) -> bool {
    let same = |a: &Value, b: &Value| a == b || [a, b].iter().all(|v| v.as_object().map_or(v.is_null(), Map::is_empty));
    FIXED.iter().any(|key| !same(&live[key], &wanted[key]))
}

pub enum Step<'a> {
    Create(&'a StorageClass),
    Update(&'a StorageClass),
    /// Has changes Kubernetes does not allow in place.
    Recreate(&'a StorageClass),
    Delete(&'a str),
    NotDefault(&'a str),
}

impl std::fmt::Display for Step<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let about = |c: &StorageClass| {
            let default = if c.default { ", default" } else { "" };
            format!("{} ({}, {}, {}{default})", c.name, c.provisioner, c.reclaim_policy, c.volume_binding_mode)
        };
        match self {
            Self::Create(c) => write!(f, "Create {}", about(c)),
            Self::Update(c) => write!(f, "Apply again, changing only what differs: {}", about(c)),
            Self::Recreate(c) => {
                write!(f, "Delete and create again, because Kubernetes does not allow this change in place: {}", about(c))
            }
            Self::Delete(name) => write!(f, "Delete {name}: mkctl added it before and it is not selected now"),
            Self::NotDefault(name) => write!(f, "Make {name} no longer the default class"),
        }
    }
}

/// What has to be done to get from the `live` classes to the selected ones. Deletes only classes
/// mkctl added.
pub fn steps<'a>(cfg: &'a Config, live: &'a [Value]) -> Vec<Step<'a>> {
    let wanted: Vec<_> = cfg.storage_classes.iter().filter(|c| c.enabled).collect();
    let mut steps: Vec<_> = wanted
        .iter()
        .map(|class| match live.iter().find(|l| name_of(l) == class.name) {
            None => Step::Create(class),
            Some(l) if must_recreate(l, &class.manifest()) => Step::Recreate(class),
            Some(_) => Step::Update(class),
        })
        .collect();
    let new_default = wanted.iter().any(|c| c.default);
    for other in live.iter().filter(|l| !wanted.iter().any(|c| c.name == name_of(l))) {
        if other["metadata"]["labels"][MANAGED_BY] == "mkctl" {
            steps.push(Step::Delete(name_of(other)));
        } else if new_default && is_default(other) {
            // With two defaults Kubernetes takes the newer one.
            steps.push(Step::NotDefault(name_of(other)));
        }
    }
    steps
}

fn not_default(cfg: &Config, r: &Runner, name: &str) -> Result<()> {
    ops::kubectl(cfg, r, &["annotate", "--overwrite", "storageclass", name, &format!("{DEFAULT_CLASS}=false")], None)
}

/// Takes the mark of the default class from all others: with two Kubernetes takes the newer one.
pub fn only_default(cfg: &Config, r: &Runner, name: &str) -> Result<()> {
    let live = live(cfg)?;
    live.iter().filter(|l| is_default(l) && name_of(l) != name).try_for_each(|l| not_default(cfg, r, name_of(l)))
}

/// Existing volumes do not depend on their class and stay.
pub fn apply(cfg: &Config, r: &Runner) -> Result<()> {
    let kubectl = |args: &[&str]| r.run("kubectl", &[&["--context", cfg.profile.as_str()], args].concat());
    for warning in cfg.storage_classes.iter().filter_map(|c| c.warning(&cfg.addons)) {
        r.log(format!("WARNING: {warning}"));
    }
    for step in steps(cfg, &live(cfg)?) {
        r.log(step.to_string());
        match step {
            Step::Create(class) | Step::Update(class) => ops::apply(cfg, r, &class.manifest().to_string())?,
            Step::Recreate(class) => {
                kubectl(&["delete", "storageclass", &class.name])?;
                ops::apply(cfg, r, &class.manifest().to_string())?;
            }
            Step::Delete(name) => kubectl(&["delete", "storageclass", name])?,
            Step::NotDefault(name) => not_default(cfg, r, name)?,
        }
    }
    Ok(())
}

/// Addons that keep volumes in a folder of the VM that is in its memory and lost when it stops.
const IN_MEMORY: [&str; 2] = ["csi-hostpath-driver", "storage-provisioner-rancher"];
const CSI: [&str; 4] = ["-n", "kube-system", "daemonset", "csi-hostpathplugin"];
const LOCAL_PATH: [&str; 4] = ["-n", "local-path-storage", "deployment", "local-path-provisioner"];
/// Name of what we add to the pods of these addons.
const PATCH: &str = "mkctl-data";

/// Runs on the node before the CSI driver does, so the driver never sees the folder in memory. Volumes already
/// there are copied. The old folder is moved aside, not deleted: running pods still use it.
const LINK_CSI_DATA: &str = r#"set -e
dir=/host/csi-hostpath-data disk=/data/csi-hostpath-data
if [ -L $dir ]; then exit 0; fi
if [ ! -e $disk ]; then
  rm -rf $disk.new
  if [ -d $dir ]; then cp -a $dir $disk.new; else mkdir $disk.new; fi
  mv $disk.new $disk
fi
if [ -d $dir ]; then mv $dir $(mktemp -d $dir.XXXXXX)/; fi
ln -s $disk $dir
"#;

/// Whether the cluster runs in VMs of minikube. There only some folders, such as `/data`, are on the disk;
/// with the other drivers every folder is.
pub fn in_vm(cfg: &Config) -> bool {
    let driver = ops::profile_config(&cfg.profile).and_then(|p| p["Driver"].as_str().map(String::from));
    driver.is_some_and(|d| !ops::NO_VM.contains(&d.as_str()))
}

/// Selected addons whose volumes have to be moved to the disk of the VM.
pub fn to_disk(cfg: &Config, in_vm: bool) -> Vec<&'static str> {
    IN_MEMORY.into_iter().filter(|a| in_vm && cfg.addons.iter().any(|b| a == b)).collect()
}

/// The ones that are in the cluster and still keep volumes in memory.
pub fn not_on_disk(cfg: &Config) -> Result<Vec<&'static str>> {
    let mut found = vec![];
    for addon in IN_MEMORY {
        let object = if addon == IN_MEMORY[0] { CSI } else { LOCAL_PATH };
        let get = ["--context", &cfg.profile, "get", "--ignore-not-found", "-o", "json"];
        let live = capture("kubectl", &[&get[..], &object].concat())?;
        if !live.is_empty() && !live.contains(PATCH) {
            found.push(addon);
        }
    }
    Ok(found)
}

/// Makes volumes of the addons survive a stop of the VM. minikube applies its manifests again on every start,
/// which resets what they contain but keeps what was added, so the patches only add.
pub fn move_to_disk(cfg: &Config, r: &Runner) -> Result<()> {
    for addon in to_disk(cfg, in_vm(cfg)) {
        r.log(format!("Keeping the volumes of {addon} on the disk of the VM"));
        let (object, patch) = if addon == IN_MEMORY[0] {
            // The image of the driver has a shell and is on the node anyway.
            let image = "jsonpath={.spec.template.spec.containers[?(@.name==\"hostpath\")].image}";
            let get = ["--context", &cfg.profile, "get", "-o", image];
            let image = capture("kubectl", &[&get[..], &CSI].concat())?;
            ensure!(!image.is_empty(), "the {addon} addon has no container named hostpath");
            (CSI, csi_patch(&image))
        } else {
            ops::apply(cfg, r, &local_path_config().to_string())?;
            (LOCAL_PATH, local_path_patch())
        };
        let [n, namespace, kind, name] = object;
        ops::kubectl(cfg, r, &[n, namespace, "patch", kind, name, "-p", &patch.to_string()], None)?;
        // Until then new volumes would still go to memory.
        let target = format!("{kind}/{name}");
        ops::kubectl(cfg, r, &[n, namespace, "rollout", "status", &target, "--timeout=10m"], None)?;
    }
    Ok(())
}

fn csi_patch(image: &str) -> Value {
    let folder = |name: &str, path: &str| json!({"name": name, "hostPath": {"path": path, "type": "Directory"}});
    json!({"spec": {"template": {"spec": {
        "initContainers": [{
            "name": PATCH,
            "image": image,
            "command": ["sh", "-c", LINK_CSI_DATA],
            "volumeMounts": [{"name": PATCH, "mountPath": "/data"}, {"name": "mkctl-var-lib", "mountPath": "/host"}],
        }],
        "volumes": [folder(PATCH, "/data"), folder("mkctl-var-lib", "/var/lib")],
    }}}})
}

fn local_path_config() -> Value {
    let paths = json!({"nodePathMap": [
        {"node": "DEFAULT_PATH_FOR_NON_LISTED_NODES", "paths": ["/data/local-path-provisioner"]}
    ]});
    json!({
        "apiVersion": "v1",
        "kind": "ConfigMap",
        "metadata": {"name": PATCH, "namespace": LOCAL_PATH[1], "labels": {MANAGED_BY: "mkctl"}},
        "data": {"config.json": paths.to_string()},
    })
}

/// The addon sets `command` only, so `args` follow it, and of two `--config` the last one counts.
fn local_path_patch() -> Value {
    json!({"spec": {"template": {"spec": {
        "containers": [{
            "name": "local-path-provisioner",
            "args": ["--config", "/etc/mkctl/config.json"],
            "volumeMounts": [{"name": PATCH, "mountPath": "/etc/mkctl"}],
        }],
        "volumes": [{"name": PATCH, "configMap": {"name": PATCH}}],
    }}}})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_field_can_be_edited() {
        let mut class = template(1);
        for field in FIELDS {
            let text = match field.kind {
                Kind::Switch(_) => "true",
                Kind::List => "a=1\n\nb=2\n",
                Kind::Choice(options) => options[1],
                _ => "x",
            };
            class.set(field.key, text);
            assert_eq!(class.get(field.key), text);
        }
        class.clean();
        assert_eq!(class.parameters, ["a=1", "b=2"]);
        assert_eq!(from_form(&to_form(&[class.clone()])), [class.clone()]);
        let m = class.manifest();
        assert_eq!((&m["parameters"]["b"], &m["metadata"]["annotations"][DEFAULT_CLASS]), (&json!("2"), &json!("true")));
    }

    #[test]
    fn bad_classes_are_refused() {
        validate(&defaults()).unwrap();
        (0..4).for_each(|i| validate(&[template(i)]).unwrap());
        let bad = |change: &dyn Fn(&mut Vec<StorageClass>)| {
            let mut classes = defaults();
            change(&mut classes);
            validate(&classes).unwrap_err().to_string()
        };
        assert!(bad(&|c| add(c, 4)).contains("enter a provisioner"));
        assert!(bad(&|c| c[0].name = "Big".into()).contains("invalid"));
        assert!(bad(&|c| c[0].name = "gp3".into()).contains("two"));
        assert!(bad(&|c| c[0].parameters = vec!["x".into()]).contains("key=value"));
        assert!(bad(&|c| c.iter_mut().for_each(|c| c.default = true)).contains("only one"));
        assert!(bad(&|c| c[0].reclaim_policy = "Keep".into()).contains("Retain"));
    }

    #[test]
    fn only_fixed_fields_need_a_new_class() {
        let mut class = template(1);
        let mut live = class.manifest();
        live["parameters"] = json!({});
        class.allow_expansion = true;
        class.default = true;
        assert!(!must_recreate(&live, &class.manifest()));
        class.reclaim_policy = "Retain".into();
        assert!(must_recreate(&live, &class.manifest()));
    }

    #[test]
    fn steps_leave_foreign_classes_alone() {
        let live = |name: &str, own: bool| {
            let mut l = StorageClass { name: name.into(), default: !own, ..template(1) }.manifest();
            if !own {
                l["metadata"]["labels"] = json!({});
            }
            l
        };
        let live = [live("gp3", true), live("old", true), live("standard", false)];
        let mut cfg = Config::default();
        cfg.storage_classes[1].default = true;
        let steps: Vec<_> = steps(&cfg, &live).iter().map(|s| s.to_string()).collect();
        assert_eq!(steps.len(), 4, "{steps:?}");
        for (step, text) in steps.iter().zip(["Create efs-sc", "Apply again", "Delete old", "Make standard no longer"]) {
            assert!(step.starts_with(text), "{step}");
        }
    }

    #[test]
    fn linking_keeps_volumes_and_can_be_repeated() {
        let root = std::env::temp_dir().join(format!("mkctl-link-{}", std::process::id()));
        let (host, data) = (root.join("host"), root.join("data"));
        let (dir, disk) = (host.join("csi-hostpath-data"), data.join("csi-hostpath-data"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(dir.join("state.json"), "old").unwrap();
        let script = LINK_CSI_DATA
            .replace("/host/", &format!("{}/", host.display()))
            .replace("/data/", &format!("{}/", data.display()));
        let link = || capture("sh", &["-c", &script]).unwrap();
        let state = || std::fs::read_to_string(dir.join("state.json")).unwrap();
        link();
        link();
        assert!(dir.is_symlink() && state() == "old");
        std::fs::write(disk.join("state.json"), "new").unwrap();
        // After a restart of the VM the link is gone and kubelet has made an empty folder.
        std::fs::remove_file(&dir).unwrap();
        std::fs::create_dir(&dir).unwrap();
        link();
        assert!(dir.is_symlink() && state() == "new");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn templates_get_free_names_and_name_their_addon() {
        let mut classes = vec![];
        (0..3).for_each(|_| add(&mut classes, 2));
        assert_eq!(classes[2].name, "my-local-path-3");
        assert!(classes[0].warning(&["storage-provisioner"]).unwrap().contains("storage-provisioner-rancher"));
        assert!(classes[0].warning(&["storage-provisioner-rancher"]).is_none());
        classes[0].default = true;
        let both = ["storage-provisioner-rancher", "default-storageclass"];
        assert!(classes[0].warning(&both).unwrap().contains("until the next start"));
    }
}
