//! The DNS server in the cluster: our patched one or the `ingress-dns` addon of minikube.
use crate::config::Config;
use crate::ops::{apply, kubectl};
use crate::run::{Runner, capture};
use anyhow::{Context, Result};
use serde_json::{Value, json};

/// Image of the patched DNS, set in .cargo/config.toml or the environment when building. Its source
/// is in build-ingress-dns.
const IMAGE: &str = env!("MKCTL_DNS_IMAGE");
/// In the image name of the addon.
const NATIVE: &str = "kicbase/minikube-ingress-dns";
/// The addon uses the same name.
pub const POD: &str = "pod/kube-ingress-dns-minikube";

/// Everything the patched DNS needs. Kubernetes allows no change of a running pod but its image, and
/// `replaced` looks only at the image: after changing the pod here, raise the tag of the image.
fn manifest() -> Value {
    let name = "minikube-ingress-dns";
    let labels = json!({"app": name, "app.kubernetes.io/part-of": "kube-system"});
    let account = json!({"name": name, "namespace": "kube-system", "labels": labels});
    let role = json!({"name": name, "labels": labels});
    let rbac = "rbac.authorization.k8s.io";
    json!({"apiVersion": "v1", "kind": "List", "items": [
        {"apiVersion": "v1", "kind": "ServiceAccount", "metadata": account},
        {
            "apiVersion": format!("{rbac}/v1"),
            "kind": "ClusterRole",
            "metadata": role,
            "rules": [{"apiGroups": ["networking.k8s.io"], "resources": ["ingresses"], "verbs": ["list"]}],
        },
        {
            "apiVersion": format!("{rbac}/v1"),
            "kind": "ClusterRoleBinding",
            "metadata": role,
            "roleRef": {"apiGroup": rbac, "kind": "ClusterRole", "name": name},
            "subjects": [{"kind": "ServiceAccount", "name": name, "namespace": "kube-system"}],
        },
        {
            "apiVersion": "v1",
            "kind": "Pod",
            "metadata": {"name": POD.trim_start_matches("pod/"), "namespace": "kube-system", "labels": labels},
            "spec": {
                "serviceAccountName": name,
                // Port 53 of the node itself, where the host sends its queries.
                "hostNetwork": true,
                "containers": [{
                    "name": name,
                    "image": IMAGE,
                    "imagePullPolicy": "IfNotPresent",
                    "ports": [{"containerPort": 53, "protocol": "UDP"}],
                    "env": [
                        {"name": "DNS_PORT", "value": "53"},
                        {"name": "POD_IP", "valueFrom": {"fieldRef": {"fieldPath": "status.podIP"}}},
                    ],
                    "securityContext": {
                        "allowPrivilegeEscalation": false,
                        "readOnlyRootFilesystem": true,
                        "capabilities": {"drop": ["ALL"], "add": ["NET_BIND_SERVICE"]},
                    },
                }],
            },
        },
    ]})
}

/// A field of the DNS pod, empty if there is no pod.
pub fn pod(cfg: &Config, field: &str) -> Result<String> {
    let get = ["--context", &cfg.profile, "-n", "kube-system", "get", POD, "--ignore-not-found", "-o"];
    capture("kubectl", &[&get[..], &[&format!("jsonpath={field}")]].concat())
}

fn is_patched(cfg: &Config) -> bool {
    cfg.ingress_dns != "native"
}

/// Whether the DNS pod with this image has to be deleted to get the one chosen in the settings.
pub fn replaced(cfg: &Config, image: &str) -> bool {
    !image.is_empty() && if is_patched(cfg) { image != IMAGE } else { !image.contains(NATIVE) }
}

/// Runs the DNS chosen in the settings. The patched one answers with the address of the ingress
/// controller, so it works with several nodes.
pub fn run(cfg: &Config, r: &Runner) -> Result<()> {
    let p = cfg.profile.as_str();
    let replace = replaced(cfg, &pod(cfg, "{.spec.containers[0].image}")?);
    if is_patched(cfg) {
        // Else minikube would bring its own back on the next start.
        let list = capture("minikube", &["addons", "list", "-p", p, "-o", "json"])?;
        let list: Value = serde_json::from_str(&list).context("reading the addon list")?;
        if list["ingress-dns"]["Status"] == "enabled" {
            r.run("minikube", &["-p", p, "addons", "disable", "ingress-dns"])?;
        }
    }
    if replace {
        kubectl(cfg, r, &["-n", "kube-system", "delete", POD, "--ignore-not-found"], None)?;
    }
    if is_patched(cfg) {
        apply(cfg, r, &manifest().to_string())?;
    } else {
        r.run("minikube", &["-p", p, "addons", "enable", "ingress-dns"])?;
    }
    if replace {
        r.log("The DNS pod was replaced and its address may be new: run \"Set up DNS\"");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_from_the_build_settings_is_usable() {
        let (repository, tag) = IMAGE.rsplit_once(':').expect("MKCTL_DNS_IMAGE has a tag");
        let plain = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_./:".contains(c));
        assert!(plain(repository) && plain(tag) && !tag.contains('/') && tag != "latest", "{IMAGE:?}");
        assert_eq!(manifest()["items"][3]["spec"]["containers"][0]["image"], IMAGE);
    }

    #[test]
    fn only_another_image_replaces_the_pod() {
        let patched = Config::default();
        let native = Config { ingress_dns: "native".into(), ..Config::default() };
        let addon = format!("docker.io/{NATIVE}:0.0.4");
        for (cfg, image, wanted) in [
            (&patched, IMAGE, false),
            (&patched, "example.org/minikube-ingress-dns:old", true),
            (&patched, addon.as_str(), true),
            (&patched, "", false),
            (&native, IMAGE, true),
            (&native, addon.as_str(), false),
        ] {
            assert_eq!(replaced(cfg, image), wanted, "{} {image:?}", cfg.ingress_dns);
        }
    }
}
