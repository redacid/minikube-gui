# Patched VM images

The VM image of minikube lacks what Longhorn and KubeVirt need: iSCSI programs, nftables, ipset and some kernel options.
[Releases](https://github.com/redacid/minikube-gui/releases) named "VM image" have images with them. minikube itself stays
the official one.

They work with the drivers that start a VM, such as `kvm2`, `qemu2` and `virtualbox`, on x86_64. Drivers without a VM, such
as `docker` and `none`, do not use an image.

## Use an image

1. In the settings, on the tab **VM image and KVM**, set **VM image** to `patched` and save.
2. Deploy a new cluster. An existing one keeps the image it was created with.

Or for one cluster, without changing the settings:

```sh
mkctl deploy --vm-image patched
```

`mkctl` finds the image for your minikube, downloads about 400 MB, compares the SHA-256 checksum and only then creates the
cluster. The next cluster uses the same file from `~/.minikube/cache/iso`. `mkctl status` shows the image of the cluster.

There are images for some versions of minikube only. One for another patch version, such as 1.38.1 for minikube 1.38.0, fits
too. If there is none, deploying stops before it creates anything and names the versions there are;
[install one of them](tools.md) or stay with `standard`.

### Your own image

**Open file** next to **Own VM image** picks an `.iso` on this computer. An address works too. On the command line:

```sh
mkctl deploy --vm-image target/iso/minikube-v1.38.1-mkctl.1-amd64.iso
```

Nobody verifies the checksum of an own image, so compare it yourself: `sha256sum minikube-*.iso`. Keep the file while the
cluster exists: new nodes start from it.

Start such a cluster with `mkctl start`, not `minikube start`: the latter forgets the image, and nodes added with `minikube`
afterwards get the standard one. `mkctl node add` always takes the image of the cluster.

### Longhorn

Set its data path to a folder in `/data`, such as `/data/longhorn` (`defaultSettings.defaultDataPath` in the Helm chart). The
default, `/var/lib/longhorn`, is in the memory of the VM and is lost when it stops. With one node also set one replica.
Encrypted volumes do not work: the image has no `cryptsetup`.

```sh
helm repo add longhorn https://charts.longhorn.io
helm install longhorn longhorn/longhorn --namespace longhorn-system --create-namespace \
  --set defaultSettings.defaultDataPath=/data/longhorn \
  --set defaultSettings.defaultReplicaCount=1 \
  --set persistence.defaultClassReplicaCount=1 \
  --set persistence.defaultClass=false
```

With several nodes a volume can be on another node than its pod, and the nodes stop one after another. What a program wrote
in the last moments and did not flush to the disk is then lost. Stop such programs before `mkctl stop`.

### KubeVirt

The processor of your computer has to allow virtual machines inside virtual machines: `cat /sys/module/kvm_*/parameters/nested`
prints `Y` or `1`. Then install the operator and tell it to start:

```sh
version=$(curl -fsSL https://storage.googleapis.com/kubevirt-prow/release/kubevirt/kubevirt/stable.txt)
release=https://github.com/kubevirt/kubevirt/releases/download/$version
kubectl apply --server-side -f $release/kubevirt-operator.yaml
kubectl wait --for=condition=Established crd/kubevirts.kubevirt.io
kubectl apply -f $release/kubevirt-cr.yaml
```

Without `--server-side` Kubernetes refuses the first file because it is too large.

Longhorn 1.13.1 and KubeVirt 1.10.0 were tried together on the images for minikube 1.38.1 and 1.39.0: a volume kept its data
and a virtual machine came back after `mkctl stop` and `mkctl start`.

## Add to the images

Each folder in [minikube-iso/features](../minikube-iso/features) is one purpose. All its files are optional:

| File | Contents |
|---|---|
| `packages` | Buildroot options, such as `BR2_PACKAGE_NFTABLES=y` |
| `kernel` | Kernel options, such as `CONFIG_NF_TABLES=m` |
| `cmdline` | Kernel boot parameters |
| `commands` | Programs that have to be in the finished image |
| `check` | Shell commands that have to succeed as root in the running VM |

[minikube-iso/versions](../minikube-iso/versions) lists the versions of minikube to build for, each with a revision. Add a
line for a new version. After changing a feature raise the revisions, because published images are never overwritten.

GitHub Actions build what is missing, start it in a VM, run the checks, and publish it from `main`. A branch with a name
that begins with `iso-` only builds and tests.

## Build one yourself

```sh
make iso ISO=v1.38.1         # needs Docker and 30 GB; one to three hours
make iso-test ISO=v1.38.1    # starts it in a VM; needs KVM and QEMU
```

The image is then in `target/iso`. An option that does not exist in this version of the kernel or Buildroot stops the build
early. To look for options, run `make iso-menuconfig-x86_64` or `make linux-menuconfig-x86_64` in a checkout of the
[minikube sources](https://minikube.sigs.k8s.io/docs/contrib/building/iso/).
