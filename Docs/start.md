# Get started

From nothing to an application that opens in your browser under its own name.

## Requirements

- Linux on x86_64: Debian 12, Ubuntu 22.04, Mint 21, Fedora or newer.
- A processor with virtualization, switched on in the BIOS or UEFI. `ls /dev/kvm` shows the file if it is.
- Enough memory and disk for the cluster. The default is 8 CPUs, 16 GB of memory and a 30 GB disk; lower them in the
  settings if your computer has less. 2 CPUs and 4 GB are enough to try things out.

`mkctl` is one program. It runs others for the work:

| Program | Needed for | Package on Debian and Ubuntu |
|---|---|---|
| `minikube`, `kubectl` | everything | `mkctl install` downloads both |
| `curl` | downloading them | `curl` |
| libvirt and KVM | the default `kvm2` driver | `libvirt-daemon-system`, `libvirt-clients`, `qemu-system-x86` |
| NetworkManager and dnsmasq | [host DNS](dns.md) | `network-manager`, `dnsmasq-base` |
| `growpart`, `e2fsck`, `resize2fs` | [growing the VM disk](cluster.md#grow-the-disk) | `cloud-guest-utils`, `e2fsprogs` |
| Docker | copying local images into the cluster; optional | Docker's own packages |

For `kvm2` your user has to be in the `libvirt` group. Log out and in again after this:

```sh
sudo usermod -aG libvirt "$USER"
```

Other [drivers](settings.md#cluster) work too, but `mkctl` is tested with `kvm2`, and growing the disk works only there.

## Install

Download a package from [Releases](https://github.com/redacid/minikube-gui/releases). The releases named "VM image" are
something else: [images for the cluster](minikube-iso.md).

```sh
sudo apt install ./mkctl_*_amd64.deb      # Debian, Ubuntu, Mint
```

```sh
sudo dnf install ./mkctl-*.x86_64.rpm     # Fedora
```

For other systems there is a `tar.gz` with the program alone: put `mkctl` into a folder from `PATH`. `SHA256SUMS` has the
checksums of all files:

```sh
sha256sum --check --ignore-missing SHA256SUMS
```

Then install `kubectl` and `minikube`, if you do not have them:

```sh
mkctl install
```

They go to `/usr/local/bin`, which [may ask for your password](interfaces.md#passwords). [Tools](tools.md) tells how to choose the
versions and the folder.

## The first cluster

**In the window:**

1. Open **mkctl** from the menu of applications, or run `mkctl gui`.
2. On the **Settings** page look through the tabs **Cluster** and **Resources**. Press **Save** if you changed something.
3. On the **Cluster** page press **Deploy new cluster**. The output appears at the bottom.

**In the text interface:**

1. Run `mkctl tui`.
2. Press `Tab` for the settings. `PgDn` goes to the next tab, `Enter` edits, `s` saves, `Tab` goes back.
3. Choose **Deploy new cluster** with the arrows and press `Enter`.

**On the command line**, with the saved settings or the defaults if you saved none:

```sh
mkctl deploy
```

After the VM is up you may be asked for [your password](interfaces.md#passwords). It is for the last step, [host DNS](dns.md).

The first time this takes several minutes, because minikube downloads the VM image and Kubernetes. If a step fails, see
[When a deploy stops halfway](cluster.md#when-a-deploy-stops-halfway).

`kubectl` now talks to this cluster:

```sh
kubectl get nodes
```

## The first application

This example uses three things `mkctl` set up: a storage class, the ingress and the DNS. Save it as `hello.yaml`:

```yaml
apiVersion: v1
kind: PersistentVolumeClaim
metadata: {name: hello}
spec:
  storageClassName: efs-sc
  accessModes: [ReadWriteOnce]
  resources: {requests: {storage: 1Gi}}
---
apiVersion: apps/v1
kind: Deployment
metadata: {name: hello}
spec:
  selector: {matchLabels: {app: hello}}
  template:
    metadata: {labels: {app: hello}}
    spec:
      initContainers:
        - name: page
          image: nginx:1.29
          command: [sh, -c, "echo 'Hello from the cluster' > /data/index.html"]
          volumeMounts: [{name: data, mountPath: /data}]
      containers:
        - name: web
          image: nginx:1.29
          ports: [{containerPort: 80}]
          volumeMounts: [{name: data, mountPath: /usr/share/nginx/html}]
      volumes:
        - name: data
          persistentVolumeClaim: {claimName: hello}
---
apiVersion: v1
kind: Service
metadata: {name: hello}
spec:
  selector: {app: hello}
  ports: [{port: 80}]
---
apiVersion: networking.k8s.io/v1
kind: Ingress
metadata: {name: hello}
spec:
  ingressClassName: nginx
  rules:
    - host: hello.minikube
      http:
        paths:
          - path: /
            pathType: Prefix
            backend: {service: {name: hello, port: {number: 80}}}
```

Create it and wait until it is ready:

```sh
kubectl apply -f hello.yaml
```

```sh
kubectl rollout status deployment/hello
```

The name works up to a minute later, when the ingress has an address. Open <http://hello.minikube> or run:

```sh
curl http://hello.minikube
```

Any other name under `.minikube` works the same way as soon as an Ingress lists it. The **Cluster** page and
`mkctl status` now show this ingress and the volume.

Remove the example:

```sh
kubectl delete -f hello.yaml
```

## Every day

```sh
mkctl stop       # frees the CPU and memory
mkctl start      # brings the cluster back
mkctl destroy    # deletes the cluster and everything in it
```

Volumes survive a stop. Only a cluster made by `mkctl` 0.1.0 needs
[a step before it](components.md#which-volumes-survive-a-restart), or it loses those of `gp3`.

## Update and remove mkctl

The window and the text interface look for a new version when they start and then every hour. If there is one, the window shows
the button **Update to ...** below the pages, and the text interface offers the key `u`. To look right now, press
**Check for updates** on the **Tools** page, or `u`. Commands never look by themselves:

```sh
mkctl update --check    # is there a new version
mkctl update            # install it
```

First you see what will be done, and nothing is installed until you agree. `mkctl` downloads the file from the release page,
compares its SHA-256 and replaces itself the way it was installed: the deb or rpm package through the package manager, a single
file by a new file. Then press **Restart mkctl**, or `u` again. Settings and clusters stay.

To stop the checks, switch off **Look for new versions of mkctl at the start and every hour** on the **Application** tab of the
settings. Versions 0.1.1 and older cannot update themselves: install the new package over the old one.

Before you remove `mkctl`, give the computer its own DNS back and delete the cluster if you no longer need it:

```sh
mkctl dns restore
```

```sh
mkctl destroy
```

```sh
sudo apt remove mkctl     # Fedora: sudo dnf remove mkctl
```

Your settings stay in `~/.config/mkctl`. Everything else is listed in
[What mkctl changes on your computer](troubleshooting.md#what-mkctl-changes-on-your-computer).
