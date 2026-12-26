//! Container images inside the cluster and on this host.
use crate::config::Config;
use crate::ops;
use crate::run::{Runner, capture};
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::collections::HashSet;
use std::path::Path;

#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub id: String,
    pub tags: Vec<String>,
    pub digests: Vec<String>,
    pub size: u64,
    /// Referenced by a pod or a workload, or needed by the container runtime itself.
    pub used: bool,
}

impl Image {
    pub fn name(&self) -> &str {
        self.tags.first().or(self.digests.first()).unwrap_or(&self.id)
    }

    pub fn matches(&self, reference: &str) -> bool {
        let wanted = canonical(reference);
        bare_id(&self.id) == bare_id(&wanted)
            || self.tags.iter().chain(&self.digests).any(|own| canonical(own) == wanted)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct HostImage {
    pub name: String,
    pub size: String,
}

pub struct Images {
    /// `Err` says why there are none: the cluster is down, or something failed.
    pub cluster: Result<Vec<Image>, NoImages>,
    /// Images of the local Docker, or why they cannot be listed.
    pub host: Result<Vec<HostImage>, String>,
}

pub enum NoImages {
    /// Not a failure: the cluster is stopped or not created yet.
    Down(String),
    Failed(String),
}

pub fn list(cfg: &Config) -> Images {
    let cluster = match ops::down(cfg) {
        Some(why) => Err(NoImages::Down(why)),
        None => read(cfg).map_err(|e| NoImages::Failed(format!("{e:#}"))),
    };
    Images { cluster, host: host_images().map_err(|e| format!("{e:#}")) }
}

fn bare_id(id: &str) -> &str {
    id.strip_prefix("sha256:").unwrap_or(id)
}

/// Full form of an image reference, so that `nginx` equals `docker.io/library/nginx:latest`.
fn canonical(reference: &str) -> String {
    let r = reference.rsplit_once("://").map_or(reference, |(_, r)| r);
    if r.starts_with("sha256:") {
        return r.to_string();
    }
    let (name, digest) = r.split_once('@').map_or((r, None), |(n, d)| (n, Some(d)));
    let name = match name.split_once('/') {
        Some((host, _)) if host.contains(['.', ':']) || host == "localhost" => name.to_string(),
        Some(_) => format!("docker.io/{name}"),
        None => format!("docker.io/library/{name}"),
    };
    // A colon after the last slash starts a tag; an earlier one is a registry port.
    let tag_at = name.rfind(':').filter(|i| !name[*i..].contains('/'));
    match (digest, tag_at) {
        (Some(d), Some(i)) => format!("{}@{d}", &name[..i]),
        (Some(d), None) => format!("{name}@{d}"),
        (None, Some(_)) => name,
        (None, None) => format!("{name}:latest"),
    }
}

/// Every `image` and `imageID` anywhere in the Kubernetes objects.
fn collect_references(value: &Value, found: &mut HashSet<String>) {
    match value {
        Value::Array(items) => items.iter().for_each(|v| collect_references(v, found)),
        Value::Object(map) => {
            for (key, v) in map {
                match v.as_str() {
                    Some(s) if (key == "image" || key == "imageID") && !s.is_empty() => _ = found.insert(s.to_string()),
                    _ => collect_references(v, found),
                }
            }
        }
        _ => {}
    }
}

fn parse_images(images: &str, objects: &str) -> Result<Vec<Image>> {
    let mut used = HashSet::new();
    collect_references(&serde_json::from_str(objects).context("reading workloads")?, &mut used);
    let list: Vec<Value> = serde_json::from_str(images).context("reading the image list")?;
    let strings = |v: &Value| -> Vec<String> {
        v.as_array().into_iter().flatten().filter_map(Value::as_str).filter(|s| !s.contains("<none>")).map(Into::into).collect()
    };
    let mut out: Vec<Image> = list
        .iter()
        .map(|v| {
            let mut image = Image {
                id: v["id"].as_str().unwrap_or_default().to_string(),
                tags: strings(&v["repoTags"]),
                digests: strings(&v["repoDigests"]),
                size: v["size"].as_str().and_then(|s| s.parse().ok()).or(v["size"].as_u64()).unwrap_or(0),
                used: false,
            };
            // Pod sandboxes run the pause image, but no pod mentions it.
            let pause = image.tags.iter().chain(&image.digests).any(|n| n.contains("/pause:") || n.contains("/pause@"));
            image.used = pause || used.iter().any(|r| image.matches(r));
            image
        })
        .collect();
    out.sort_by(|a, b| (a.used, a.name()).cmp(&(b.used, b.name())));
    Ok(out)
}

pub fn cluster_images(cfg: &Config) -> Result<Vec<Image>> {
    ops::ensure_running(cfg)?;
    read(cfg)
}

fn read(cfg: &Config) -> Result<Vec<Image>> {
    let images = capture("minikube", &["-p", &cfg.profile, "image", "ls", "--format", "json"])?;
    let kinds = "pods,deployments,statefulsets,daemonsets,jobs,cronjobs";
    let objects = capture("kubectl", &["--context", &cfg.profile, "get", kinds, "-A", "-o", "json"])?;
    parse_images(&images, &objects)
}

fn host_images() -> Result<Vec<HostImage>> {
    let out = capture("docker", &["images", "--format", "{{.Repository}}:{{.Tag}}\t{{.Size}}"])?;
    Ok(out
        .lines()
        .filter(|l| !l.contains("<none>"))
        .filter_map(|l| l.split_once('\t'))
        .map(|(name, size)| HostImage { name: name.into(), size: size.into() })
        .collect())
}

fn check_reference(reference: &str) -> Result<()> {
    ensure!(
        reference.starts_with(|c: char| c.is_ascii_alphanumeric())
            && reference.chars().all(|c| c.is_ascii_alphanumeric() || "./:@_-".contains(c)),
        "invalid image name {reference:?}, use for example nginx:1.29 or ghcr.io/owner/app:tag"
    );
    Ok(())
}

/// minikube can report success although an image did not arrive, so look for it.
fn ensure_present(cfg: &Config, references: &[String]) -> Result<()> {
    let now = read(cfg)?;
    let missing: Vec<_> = references.iter().filter(|r| !now.iter().any(|i| i.matches(r))).cloned().collect();
    ensure!(missing.is_empty(), "not in the cluster after the operation: {}", missing.join(", "));
    Ok(())
}

pub fn pull(cfg: &Config, r: &Runner, reference: &str) -> Result<()> {
    check_reference(reference)?;
    r.run("minikube", &["-p", &cfg.profile, "image", "pull", reference])?;
    ensure_present(cfg, &[reference.to_string()])
}

pub fn load(cfg: &Config, r: &Runner, references: &[String]) -> Result<()> {
    for reference in references {
        check_reference(reference)?;
        r.run("minikube", &["-p", &cfg.profile, "image", "load", "--daemon=true", reference])?;
    }
    ensure_present(cfg, references)
}

pub fn load_archive(cfg: &Config, r: &Runner, path: &Path) -> Result<()> {
    let path = path.canonicalize().with_context(|| format!("opening {}", path.display()))?;
    ensure!(path.is_file(), "{} is not a file", path.display());
    let before = cluster_images(cfg)?.len();
    r.run("minikube", &["-p", &cfg.profile, "image", "load", path.to_str().context("path is not UTF-8")?])?;
    r.log(format!("Images in the cluster: {before} before, {} now", cluster_images(cfg)?.len()));
    Ok(())
}

pub fn remove(cfg: &Config, r: &Runner, images: &[Image]) -> Result<()> {
    // Use may have changed since the list was shown.
    let now = read(cfg)?;
    let mut kept = vec![];
    for image in images {
        match now.iter().find(|i| i.id == image.id) {
            None => r.log(format!("Already gone: {}", image.name())),
            Some(i) if i.used => kept.push(format!("{} is in use", i.name())),
            Some(i) => {
                let names = if i.tags.is_empty() { std::slice::from_ref(&i.id) } else { &i.tags };
                let mut args = vec!["-p", &cfg.profile, "image", "rm"];
                args.extend(names.iter().map(String::as_str));
                r.run("minikube", &args)?;
            }
        }
    }
    let after = cluster_images(cfg)?;
    for image in images {
        if after.iter().any(|i| i.id == image.id && !i.used) {
            kept.push(format!("{} could not be deleted", image.name()));
        }
    }
    if !kept.is_empty() {
        bail!("{}", kept.join("; "));
    }
    Ok(())
}

pub fn human_size(bytes: u64) -> String {
    match bytes as f64 {
        b if b >= 1e9 => format!("{:.2} GB", b / 1e9),
        b if b >= 1e6 => format!("{:.1} MB", b / 1e6),
        b => format!("{:.0} kB", b / 1e3),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn references_are_canonical() {
        for (short, full) in [
            ("nginx", "docker.io/library/nginx:latest"),
            ("bitnami/redis:7", "docker.io/bitnami/redis:7"),
            ("localhost:5000/app", "localhost:5000/app:latest"),
            ("quay.io/a/b:1@sha256:ff", "quay.io/a/b@sha256:ff"),
            ("docker-pullable://nginx@sha256:ff", "docker.io/library/nginx@sha256:ff"),
            ("docker://sha256:ff", "sha256:ff"),
        ] {
            assert_eq!(canonical(short), full);
        }
    }

    #[test]
    fn finds_unused_images() {
        let image = |id: &str, tag: &str, digest: &str| {
            json!({"id": id, "repoTags": if tag.is_empty() { json!([]) } else { json!([tag]) },
                   "repoDigests": [digest], "size": "1000"})
        };
        let images = json!([
            image("sha256:1", "docker.io/library/nginx:latest", "docker.io/library/nginx@sha256:a1"),
            image("sha256:2", "", "quay.io/x/job@sha256:a2"),
            image("sha256:3", "", "quay.io/x/by-id@sha256:a3"),
            image("sha256:4", "registry.k8s.io/pause:3.10", "registry.k8s.io/pause@sha256:a4"),
            image("sha256:5", "quay.io/x/old:1", "quay.io/x/old@sha256:a5"),
            image("sha256:6", "quay.io/x/init:1", "quay.io/x/init@sha256:a6"),
        ]);
        let objects = json!({"items": [
            {"kind": "Pod", "spec": {"containers": [{"image": "nginx"}], "initContainers": [{"image": "quay.io/x/init:1"}]},
             "status": {"containerStatuses": [{"image": "sha256:3", "imageID": ""}]}},
            {"kind": "CronJob", "spec": {"jobTemplate": {"spec": {"template": {"spec": {"containers": [
                {"image": "quay.io/x/job:v2@sha256:a2"}]}}}}}}
        ]});
        let list = parse_images(&images.to_string(), &objects.to_string()).unwrap();
        let unused: Vec<_> = list.iter().filter(|i| !i.used).map(Image::name).collect();
        assert_eq!(unused, ["quay.io/x/old:1"]);
        assert_eq!(list[0].size, 1000);
    }

    #[test]
    fn references_cannot_be_options() {
        assert!(check_reference("ghcr.io/a/b:1@sha256:ff").is_ok());
        for bad in ["", "--all", "a b", "a;b"] {
            assert!(check_reference(bad).is_err(), "{bad}");
        }
    }
}
