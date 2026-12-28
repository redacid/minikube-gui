# Settings

Everything on the **Settings** page of the window and the text interface, tab by tab.

![Cluster settings](images/settings.png)

## How settings work

The first of these that exists is used; they are not merged:

1. the file given with `--config` (`-c`)
2. `~/.config/mkctl/config.toml`, where **Save** writes
3. built-in defaults

`mkctl config` prints the settings in effect. A file in the current folder is never read by itself, because it may come from
someone else and the settings choose what runs on your computer.

**When a change takes effect:**

| Tabs | Used when |
|---|---|
| Cluster, Resources, VM image and KVM, Network, Images and registries, Mounts, SSH, Startup and advanced | a cluster is deployed. An existing one keeps what it was created with |
| Addons and host DNS, Storage classes, Access | you run the action: **Apply addons**, **Apply storage classes**, **Set up DNS**, **Create admin token** |
| Application | you install `kubectl` or `minikube` |

A dot next to a field marks an unsaved change. An empty field means that minikube decides.

## The settings file

It is [TOML](https://toml.io). You can write it by hand; a key that does not exist or a value that cannot work is refused with
a message. Fields you leave out have their defaults.

```toml
profile = "minikube"
kubernetes_version = "1.37.3"
driver = "kvm2"
container_runtime = "containerd"
cni = "flannel"
cpus = 4
memory = "8G"
disk_gb = 40
domains = ["minikube", "shop.test"]
addons = ["default-storageclass", "storage-provisioner", "dashboard"]

[flags]
nodes = 2
extra-config = ["kubelet.max-pods=200"]

[[storage_classes]]
name = "efs-sc"
provisioner = "k8s.io/minikube-hostpath"
```

In the tables below `flags.nodes` means the key `nodes` in the section `[flags]`. There you can put any other flag of
`minikube start` too, without the dashes. Lists are `["a", "b"]`, switches are `true` or `false`.

`mkctl` keeps the file readable only by you, because proxy addresses can contain passwords.

## Cluster

| Setting | In the file | Default | Meaning |
|---|---|---|---|
| Profile name | `profile` | `minikube` | Name of the cluster in minikube and `kubectl`. Another name is [another cluster](cluster.md#several-clusters) |
| Kubernetes version | `kubernetes_version` | `1.37.3` | Chosen from the published versions, from the oldest one your minikube can start. A note tells if it is newer than the ones minikube knows |
| Driver | `driver` | `kvm2` | What the cluster runs in. `kvm2`, `qemu2`, `virtualbox`, `vmware`: a VM. `docker`, `podman`: a container. `ssh`: another computer. `none`: this computer itself |
| Container runtime | `container_runtime` | `containerd` | `containerd`, `cri-o` or `docker` |
| Nodes | `flags.nodes` | 1 | Number of nodes of the same size. For different sizes [add them later](cluster.md#add-nodes) |
| Default namespace | `flags.namespace` | `default` | Namespace `kubectl` uses after the start |
| High availability control plane | `flags.ha` | off | At least three control planes instead of one |
| Feature gates | `flags.feature-gates` | | Experimental features of Kubernetes: `Name=true,Other=false` |
| Component options | `flags.extra-config` | | Options of `kubelet`, `apiserver`, `scheduler` and others: `kubelet.max-pods=200` |
| Certificate lifetime | `flags.cert-expiration` | 3 years | Such as `26280h0m0s` |

## Resources

| Setting | In the file | Default | Meaning |
|---|---|---|---|
| CPUs | `cpus` | 8 | For each node created at deploy |
| Memory | `memory` | `16G` | For each node: `16G` or `8192mb` |
| Disk, GB | `disk_gb` | 30 | For each node. Can [grow later](cluster.md#grow-the-disk) |
| Extra disks | `flags.extra-disks` | 0 | Empty disks for the VM, for example to try storage software. `kvm2` and `qemu2` |
| GPUs | `flags.gpus` | | `all`, `nvidia` or `amd`. Only the `docker` driver with the `docker` runtime |

## VM image and KVM

| Setting | In the file | Default | Meaning |
|---|---|---|---|
| VM image | `vm_image` | `standard` | `standard` is the one of minikube. `patched` is [ours for Longhorn and KubeVirt](minikube-iso.md), downloaded and verified at deploy. `own` is the next setting. The line below names the image a new cluster will get |
| Own VM image | `iso_url` | | A file or address, used with `own`. **Open file** picks a file on this computer and chooses `own` |
| Base image | `flags.base-image` | image of minikube | The same for `docker` and `podman` |
| KVM network | `flags.kvm-network` | `default` | libvirt network of the VM |
| KVM connection URI | `flags.kvm-qemu-uri` | `qemu:///system` | Which libvirt to use |
| KVM NUMA nodes | `flags.kvm-numa-count` | 1 | Simulated NUMA nodes, 1 to 8 |
| QEMU firmware path | `flags.qemu-firmware-path` | found by itself | For `qemu2`, if the firmware is in an unusual place |
| KVM GPU passthrough | `flags.kvm-gpu` | off | Experimental NVIDIA support |
| Hide hypervisor from guest | `flags.kvm-hidden` | off | Some GPU drivers need it |

## Network

| Setting | In the file | Default | Meaning |
|---|---|---|---|
| CNI plug-in or manifest path | `cni` | `flannel` | Network of the pods: `bridge`, `calico`, `cilium`, `flannel`, `kindnet`, `false` for none, or a file. `calico` and `cilium` enforce NetworkPolicy |
| Service IP range | `flags.service-cluster-ip-range` | `10.96.0.0/12` | Must not overlap your network |
| Cluster DNS domain | `flags.dns-domain` | `cluster.local` | Inner names of services. Not the domains of the host DNS |
| Network name | `flags.network` | | Existing network to use, for `docker`, `podman`, `kvm2` and `qemu2` |
| Static IP | `flags.static-ip` | | Private address of the cluster. `docker` and `podman` |
| Subnet | `flags.subnet` | from `192.168.49.0` | `docker` and `podman` |
| Listen address | `flags.listen-address` | | Address the ports are opened on. `docker` and `podman` |
| Published ports | `flags.ports` | | Such as `8080:80`. `docker` and `podman` |
| API server port | `flags.apiserver-port` | 8443 | |
| API server certificate name | `flags.apiserver-name` | `minikubeCA` | Main name in the certificate |
| Extra API server names | `flags.apiserver-names` | | More names, to reach the API under them from other computers |
| Extra API server IPs | `flags.apiserver-ips` | | The same for addresses |
| Use host DNS resolver | `flags.host-dns-resolver` | on | VirtualBox only |
| DNS proxy | `flags.dns-proxy` | off | VirtualBox only |

## Images and registries

| Setting | In the file | Default | Meaning |
|---|---|---|---|
| Image repository | `flags.image-repository` | | Where to take the images of Kubernetes from. `auto` lets minikube choose |
| Image mirror country | `flags.image-mirror-country` | | Such as `cn` |
| Registry mirrors | `flags.registry-mirror` | | Mirrors of Docker Hub |
| Insecure registries | `flags.insecure-registry` | | Registries without a valid certificate, as addresses or ranges |
| Kubernetes binary mirror | `flags.binary-mirror` | | Where to take `kubelet` and `kubeadm` from |
| CRI socket path | `flags.cri-socket` | | |
| Docker environment | `flags.docker-env` | | Such as `HTTP_PROXY=http://proxy:3128` |
| Docker daemon options | `flags.docker-opt` | | |
| Cache images | `flags.cache-images` | on | Keep the images of Kubernetes for the next deploy |
| Use preloaded images | `flags.preload` | on | One archive instead of many images, which is faster |

## Mounts

A folder of this computer inside the cluster.

| Setting | In the file | Default | Meaning |
|---|---|---|---|
| Mount a host directory | `flags.mount` | off | minikube 1.38 ignores it: **Mount** alone is enough |
| Disable driver mounts | `flags.disable-driver-mounts` | off | No folders the hypervisor shares by itself |
| Mount | `flags.mount-string` | | `/host/path:/vm/path` |
| Mount type | `flags.mount-type` | `9p` | |
| Mount user, Mount group | `flags.mount-uid`, `flags.mount-gid` | `docker` | Owner of the files in the VM |
| Mount server IP, Mount server port | `flags.mount-ip`, `flags.mount-port` | found by itself | |
| 9p packet size | `flags.mount-msize` | 262144 | Bytes |
| 9p version | `flags.mount-9p-version` | `9p2000.L` | |
| Mount options | `flags.mount-options` | | Such as `cache=fscache` |
| NFS shares, NFS shares root | `flags.nfs-share`, `flags.nfs-shares-root` | | Only for a driver of macOS, no effect on Linux |

## Addons and host DNS

| Setting | In the file | Default | Meaning |
|---|---|---|---|
| Addons | `addons` | [four of them](components.md#addons) | The ones to have; all others are disabled. `ingress` and a DNS server are always on |
| Ingress DNS | `ingress_dns` | `patched` | `patched` or `native`, see [Which server answers](dns.md#which-server-answers) |
| Domains served by the cluster | `domains` | `minikube`, `local.domain` | See [Choose the domains](dns.md#choose-the-domains) |
| metrics-server version | `metrics_server` | `latest` | Or a number such as `0.8.0` |
| Install addons at start | `flags.install-addons` | on | |

## Storage classes

`storage_classes` in the file, a section `[[storage_classes]]` for each class. The fields are described in
[Your own classes](components.md#your-own-classes); `enabled = false` keeps a class in the settings without applying it.

## Longhorn

| Setting | In the file | Default | Meaning |
|---|---|---|---|
| Install Longhorn with a new cluster | `longhorn` | off | Makes [Longhorn](components.md#longhorn) a part of deploy. Needs the `patched` VM image, or your own with iSCSI |
| Longhorn version | `longhorn_version` | `1.13.1` | A number, or `latest`. The default was tried with the patched images |
| Folder for volumes on the nodes | `longhorn_data_path` | `/data/longhorn` | In a VM only `/data` is on the disk |
| Copies of each volume, on different nodes | `longhorn_replicas` | `1` | From 1 to 20, but not more than there are nodes |
| Volume after its claim is deleted | `longhorn_reclaim` | `Delete` | `Delete`, or `Retain` to keep the data |
| Make longhorn the default class | `longhorn_default` | off | For claims that name no class. See [Your class as the default](components.md#your-class-as-the-default) |

## Access

| Setting | In the file | Default | Meaning |
|---|---|---|---|
| Admin service account | `service_account` | `mkctl-admin` | Account the [token](cluster.md#token-for-other-programs) is for |
| Token lifetime | `token_duration` | `8760h` | One year |
| Token file | `token_file` | `sa-token.txt` | In the current folder unless you give a full path or one that starts with `~/` |
| Embed certificates in kubeconfig | `flags.embed-certs` | off | Makes `~/.kube/config` work when copied to another place |
| Keep current kubectl context | `flags.keep-context` | off | Do not make the new cluster the current one |

## SSH

Only for the driver `ssh`, except the last one.

| Setting | In the file | Default | Meaning |
|---|---|---|---|
| Address, User, Port | `flags.ssh-ip-address`, `flags.ssh-user`, `flags.ssh-port` | user `root`, port 22 | The computer that becomes the cluster |
| Key file | `flags.ssh-key` | | |
| Built-in SSH client | `flags.native-ssh` | on | Off uses the `ssh` program. Helps if a start hangs at "Waiting for SSH" |

## Startup and advanced

| Setting | In the file | Default | Meaning |
|---|---|---|---|
| Wait for components | `flags.wait` | `apiserver,system_pods` | What has to run before the start counts as done. Also `all` or `none` |
| Wait timeout | `flags.wait-timeout` | `6m0s` | Raise it on a slow computer |
| Auto-pause interval | `flags.auto-pause-interval` | `1m0s` | For the addon `auto-pause` |
| VM UUID | `flags.uuid` | | Only for a driver of macOS, no effect on Linux |
| Delete and retry on failure | `flags.delete-on-failure` | off | |
| Skip safety checks | `flags.force` | off | Lets minikube do what it warns about |
| Force systemd cgroups | `flags.force-systemd` | off | |
| Update drivers automatically | `flags.auto-update-drivers` | on | |
| Disable metrics reporting | `flags.disable-metrics` | off | Saves some CPU. Then there are no CPU and memory figures |
| Disable optimizations | `flags.disable-optimizations` | off | For example two CoreDNS pods instead of one |
| Disable CoreDNS logging | `flags.disable-coredns-log` | off | |
| Other minikube start arguments | `extra_start_args` | | Whole arguments with their dashes, one per line, such as `--no-vtx-check` |

## Assistant

Which model answers in the [assistant](assistant.md).

| Setting | In the file | Default | Meaning |
|---|---|---|---|
| Who answers: Claude Code, Codex, or an API | `ai_provider` | `claude` | `claude`, `codex`, `anthropic` or `openai`. The last one is any API compatible with OpenAI |
| Model | `ai_model` | | Empty: the one the provider chooses. `openai` needs a name. [Choose it from a list](assistant.md#choose-a-model) or type it |
| Address of the API | `ai_url` | | Empty: the official one. For a server of your own such as `http://localhost:11434/v1` |
| Key of the API | `ai_key` | | Only for `anthropic` and `openai`. Kept in the settings file, which only you can read; `mkctl config` does not print it |

## Application

| Setting | In the file | Default | Meaning |
|---|---|---|---|
| Install tools into | `install_dir` | `/usr/local/bin` | A full path or one that starts with `~/`. See [Which copy is used](tools.md#which-copy-is-used) |
| Look for new versions of mkctl at the start and every hour | `check_updates` | on | Asks GitHub for the list of releases and the number of stars, nothing is installed by itself. See [Update](start.md#update-and-remove-mkctl) |
| GitHub token, for more requests an hour | `github_token` | | See [GitHub token](#github-token) |

### GitHub token

`mkctl` asks GitHub for lists of versions and releases. Without a token GitHub answers 60 requests an hour, counted for your
public IP address, so in an office all of you share them. When they are used up, `mkctl` says so and when they renew.

With a token of any GitHub account there are 5000 requests an hour. Create one on
[github.com/settings/personal-access-tokens](https://github.com/settings/personal-access-tokens/new) and give it no
permissions: everything `mkctl` reads is public. The field shows how many requests are left.

The token is kept in the settings file, which only you can read, and is sent only to `api.github.com`. `mkctl config` does not
print it.
