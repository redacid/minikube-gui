# mkctl guide

Details of what `mkctl` does. [README](../README.md) has the overview, installation and commands.

## Actions

The actions under **Components**, **Host DNS**, **Access** and **Host** first open a page that lists what will be done to
this cluster or computer and the settings the action uses. Change them there and the list follows. Nothing runs until you
press the button with the name of the action (`y` in the text interface); changed settings are saved then.

In a terminal the same actions print the list and ask before they start; the settings come from the settings file. `-y`
skips the question. In scripts only the commands that can lose something need `-y`. Steps that need root ask for the
password through `sudo` in a terminal and through a system dialog in the window and the text interface.

## Settings

![Cluster settings](images/settings.png)

The first of these that exists is used:

1. the file given with `--config`
2. `~/.config/mkctl/config.toml`, where **Save** writes
3. built-in defaults

They are not merged. `mkctl config` prints the result. A file in the current folder is never read by itself; for settings a
team keeps in its own project, name it: `mkctl --config mkctl.toml gui`.

- Start parameters apply when a cluster is deployed. An existing cluster keeps the ones it was created with.
- `minikube start` flags that have no field go into "Other minikube start arguments".
- Select text in the window with the mouse and copy it with Ctrl+C. **Copy** above the output copies all of it.
- **Open file** next to ISO URL picks a local VM image. [Patched VM images](minikube-iso.md) for
  Longhorn and KubeVirt are ready to download.
- The **Application** tab sets where `kubectl` and `minikube` are installed.

## Nodes

![Nodes with their load and the form to add more](images/nodes.png)

Shows CPU, memory, disk and pods of every node, adds nodes of a chosen size and deletes any added one. The primary node
goes away only with the cluster. Control planes can be added only to a cluster deployed with high availability.

Add nodes here rather than with `minikube node add`: that command gives the first added node 2200 MB of memory and
clears the list of enabled addons.

## Images

![Images on the host and in the cluster](images/images.png)

Pulls images from registries, copies them from the local Docker or a `docker save` archive, and deletes unused ones.
Images that a pod or workload refers to cannot be deleted. The VM does not have your registry logins: for a private
image, run `docker pull` on the host and then load it.

## Addons

![Addons to tick before applying](images/addons.png)

Press **Apply addons** on the **Cluster** page and tick them there, or in **Settings**. Anything not ticked is disabled.
`ingress` and one `ingress-dns` are always on; [Host DNS](#host-dns) explains which one.

## kubectl and minikube versions

![Installed versions and the choice of a new one](images/tools.png)

Shows every installed copy and installs any published version after checking its SHA-256:

```sh
mkctl install                                       # kubectl of the cluster version, latest minikube
mkctl install --kubectl 1.36.8                      # only kubectl
mkctl install --minikube 1.38.1 --dir ~/.local/bin  # another folder, this time only
mkctl install --list                                # versions, installed copies and search order
```

The system uses the first copy it finds in `PATH`. The settings list these folders in order, and `mkctl` warns if an
earlier copy would hide the new one. A folder of your own needs no password. Keep `kubectl` within one minor version of
the cluster.

## Host DNS

![What setting up DNS will do](images/dns.png)

Makes the domains from the settings, such as `app.minikube`, resolve to the ingress of the cluster. It switches the host
from systemd-resolved to dnsmasq run by NetworkManager. `mkctl dns restore` switches it back.

"Ingress DNS" on the **Addons and host DNS** tab chooses what answers in the cluster (`ingress_dns` in the file):

- `patched`, the default: a patched image that answers with the address of the ingress controller. Works with any number of
  nodes. Its source is in [build-ingress-dns](../build-ingress-dns).
- `native`: the `ingress-dns` addon of minikube. It answers with the address of its own pod, which is wrong when the ingress
  controller runs on another node, so use it with one node only.

To switch, choose the other one under **Apply addons**, apply, then run **Set up DNS**.

## Storage classes

![Editing a storage class](images/storage.png)

Press **Apply storage classes** on the **Cluster** page and edit them there, or on the **Storage classes** tab of the
settings. `mkctl storage` applies them too. Two come ready: `gp3` and `efs-sc` imitate the AWS classes
on local disks, so manifests written for EKS work unchanged. **Add from a template** makes your own:

| Template | Provisioner | Needs the addon |
|---|---|---|
| hostPath, one node | `k8s.io/minikube-hostpath` | `storage-provisioner` |
| CSI hostpath, with snapshots | `hostpath.csi.k8s.io` | `csi-hostpath-driver` |
| Rancher local path, several nodes | `rancher.io/local-path` | `storage-provisioner-rancher` |
| Empty | any other | |

Applying creates or updates the ticked classes and deletes the ones `mkctl` added before that are no longer ticked. It
never deletes classes from elsewhere. If a change is one Kubernetes does not allow in place, such as the reclaim
policy, the class is created again. Existing volumes stay and keep their old parameters.

To make a class of your own the default, also untick the `default-storageclass` addon and apply the addons first:
it makes the class of minikube the default again on every start.

### Which volumes survive a restart

Volumes of all these classes are kept after `mkctl stop` and `mkctl start`. The system of a VM runs in memory and only some of
its folders are on the disk, so **Apply addons** moves the volumes of `csi-hostpath-driver` and `storage-provisioner-rancher`
to `/data`, which is one of them. If the cluster was made by an older `mkctl`, or an addon was enabled with `minikube`, run
**Apply addons** once. Stop the pods with CSI volumes first: existing volumes are copied, and what is written meanwhile is
lost. Existing local path volumes stay in memory: copy what you need from them before the cluster stops.

`mkctl storage --list` shows the classes in the settings and in the cluster. `mkctl storage --templates` prints templates
to paste into the settings file.

## VM disk

`mkctl disk-extend` stops the cluster, copies the disk, grows it and starts the cluster again. It works with `kvm2` and one
node. The backup stays next to the disk as `*.rawdisk.bak`; delete it when you no longer need it.

## Monitoring

To install Prometheus and Grafana:

```sh
helm repo add prometheus-community https://prometheus-community.github.io/helm-charts
helm repo update
helm install prometheus prometheus-community/kube-prometheus-stack --create-namespace --namespace monitoring
```

`metrics_server` in the settings is the version of metrics-server to install, `latest` by default. To remove it:

```sh
kubectl delete -f https://github.com/kubernetes-sigs/metrics-server/releases/latest/download/components.yaml
```
