# Patched VM images

The VM image of minikube lacks what Longhorn and KubeVirt need: iSCSI programs, nftables, ipset and some kernel options.
[Releases](https://github.com/redacid/minikube-gui/releases) named "VM image" have images with them. minikube itself stays
the official one.

They work with the drivers that start a VM, such as `kvm2`, `qemu2` and `virtualbox`, on x86_64. Drivers without a VM, such
as `docker` and `none`, do not use an image.

## Use an image

1. Download the `.iso` for your version of minikube (`minikube version`) and the `.sha256` next to it. The image for 1.38.1
   also fits 1.38.0.
2. Choose it with **Open file** next to ISO URL in the settings and save.
3. Deploy a new cluster. An existing one keeps the image it was created with.

minikube does not verify the checksum of an image given to it, so compare it yourself: `sha256sum minikube-*.iso`.

### Longhorn

Set its data path to a folder in `/data`, such as `/data/longhorn` (`defaultSettings.defaultDataPath` in the Helm chart). The
default, `/var/lib/longhorn`, is in the memory of the VM and is lost when it stops. With one node also set one replica.
Encrypted volumes do not work: the image has no `cryptsetup`.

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
