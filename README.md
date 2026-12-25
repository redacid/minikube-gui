# mkctl

**A local Kubernetes cluster without memorizing `minikube` flags.** Create it, watch it and change it from a window, a
text interface or the command line.

[![CI](https://github.com/redacid/minikube-gui/actions/workflows/ci.yml/badge.svg)](https://github.com/redacid/minikube-gui/actions/workflows/ci.yml)

![The cluster page: state, load and all actions](Docs/images/cluster.png)

`mkctl` manages a [minikube](https://minikube.sigs.k8s.io) cluster on Linux x86_64. It is one program with no services in
the background, tested with the `kvm2` driver.

## Highlights

- **One button to a working cluster.** Deploy starts minikube, then sets up addons, storage classes, metrics and host DNS.
- **You see it before it happens.** Actions that change parts of the cluster or your computer first list their steps, with
  the settings they use next to them.
- **Three interfaces, the same abilities.** A window, a text interface for SSH, commands for scripts.
- **Nodes of any size.** Add workers with their own CPU and memory, watch their load, delete them.
- **Images both ways.** Pull from registries, copy from the local Docker, clean out what no pod uses.
- **Names that resolve.** `app.minikube` opens in the browser, also when the cluster has several nodes.
- **AWS storage classes at home.** `gp3` and `efs-sc` on local disks let EKS manifests run unchanged.
- **Any version of the tools.** Install a chosen `kubectl` or `minikube` with its checksum verified.

## Install

Download a package from [Releases](https://github.com/redacid/minikube-gui/releases), then:

```sh
sudo apt install ./mkctl_*_amd64.deb      # Debian 12+, Ubuntu 22.04+, Mint 21+
sudo dnf install ./mkctl-*.x86_64.rpm     # Fedora
```

For other systems there is a `tar.gz` with the binary alone. `SHA256SUMS` has the checksums. If there is no release yet,
[build a package](#build-a-package).

<details>
<summary>Programs mkctl uses</summary>

| Program | Needed for |
|---|---|
| `minikube`, `kubectl` | everything; `mkctl install` downloads both |
| `curl` | downloading them |
| libvirt and KVM | the default `kvm2` driver |
| NetworkManager, `dnsmasq-base` | host DNS |
| `growpart` (`cloud-guest-utils`), `e2fsprogs` | growing the VM disk |
| Docker | copying local images into the cluster; optional |

</details>

## Quick start

```sh
mkctl install        # kubectl and minikube, if you do not have them
mkctl gui            # or: mkctl tui
```

1. Choose CPU, memory, Kubernetes version and the rest on the **Settings** page, then press **Save**.
2. Press **Deploy new cluster** on the **Cluster** page.

The same from a terminal, with the saved settings:

```sh
mkctl deploy
mkctl status
```

If a step fails, fix the cause and run the remaining steps one by one: each is also an action of its own.

## A closer look

### Every step is announced

Choose an action and `mkctl` reads the cluster and lists what it is about to do. Change a setting and the list follows.
Nothing runs until you confirm.

![Set up DNS: the steps, the warnings and the domains](Docs/images/dns.png)

### Nodes and their load

![Two nodes with CPU, memory, disk and pods](Docs/images/nodes.png)

### Storage classes you can edit

![The gp3 class with its fields open](Docs/images/storage.png)

### The same in a terminal

![The text interface](Docs/images/tui.png)

<details>
<summary>More pages: images, addons, tools, settings</summary>

![Images on the host and in the cluster](Docs/images/images.png)

![Addons to tick before applying](Docs/images/addons.png)

![Installed versions of kubectl and minikube](Docs/images/tools.png)

![Cluster settings in tabs](Docs/images/settings.png)

</details>

## Commands

| Command | What it does |
|---|---|
| `mkctl status` | State of the cluster, and where it differs from the settings |
| `mkctl deploy`, `start`, `stop`, `destroy` | Create, start, stop or delete the cluster |
| `mkctl node list`, `node add`, `node remove NAME` | Nodes and their resources |
| `mkctl image list`, `pull`, `load`, `load-archive`, `remove`, `prune` | Images in the cluster |
| `mkctl addons` | Enable the selected addons, disable the rest (`--list` only shows them) |
| `mkctl storage`, `metrics` | Apply the storage classes (`--list` only shows them); install metrics-server |
| `mkctl dns setup`, `dns restore` | Point host DNS at the cluster, or undo it |
| `mkctl token`, `api-check` | Create an admin token; test the API with it |
| `mkctl disk-extend` | Grow the VM disk |
| `mkctl install` | Install `kubectl` and `minikube` |
| `mkctl shell`, `config` | Shell in the VM; print the settings in effect |

`mkctl COMMAND --help` lists the options. `-y` skips the confirmation.

## Troubleshooting

| Symptom | What to do |
|---|---|
| Deploy says the profile already exists | `mkctl start`, or `mkctl destroy` to begin again |
| A warning that DNS points to an address that is not a node | The cluster was recreated: `mkctl dns setup` |
| The host resolves no names after DNS setup | `mkctl dns restore` |
| Adding a node ends with "didn't return IP" | Delete that node and add it again |
| No CPU and memory figures | `mkctl metrics`, then wait a minute |
| A new `kubectl` version is not used | `mkctl install --list` shows which copy comes first |

## Documentation

- [Guide](Docs/guide.md): settings, nodes, images, addons, host DNS, storage classes, VM disk, monitoring
- [Patched VM images](Docs/minikube-iso.md) for Longhorn and KubeVirt, and how to build your own

## Development

### Build a package

To build a package yourself you need Rust and `make`:

```sh
make deb && sudo apt install ./target/dist/mkctl_*_amd64.deb     # Debian, Ubuntu, Mint
make rpm && sudo dnf install ./target/dist/mkctl-*.x86_64.rpm    # Fedora
```

`make deb` needs `dpkg-dev`. `make rpm` needs `rpmbuild`: package `rpm` on Debian and Ubuntu, `rpm-build` on Fedora.
A package works on systems with the same or a newer glibc than the one it was built on. Releases are built on Ubuntu 22.04.

### Work on the code

```sh
make dev                      # debug build, opens the window
make dev ARGS="gui --nodes"   # any other mkctl arguments
make run                      # the same with an optimized build
make check                    # linter and tests
make packages                 # deb and rpm in target/dist
make site                     # this documentation as a site in target/site (MkDocs, needs Python 3.11+)
make site-serve               # the same at http://127.0.0.1:8000, updated while you write
```

The patched ingress DNS is built from [build-ingress-dns](build-ingress-dns) and published to GitHub Packages. Its image
is a build setting, `MKCTL_DNS_IMAGE` in [.cargo/config.toml](.cargo/config.toml). Change it there, or for one build:
`MKCTL_DNS_IMAGE=example.org/ingress-dns:1.0 make build`.

GitHub Actions test and package every push to `main` and every pull request, and publish this documentation to GitHub
Pages.

### Release a version

From an up-to-date `main` without uncommitted changes:

```sh
make changelog               # what the release notes will say
make release                 # 0.1.0 -> 0.1.1; BUMP=minor and BUMP=major raise the other parts
make release NEW=1.0.0       # or name the version
```

This runs the checks, raises the version, adds the notes to [CHANGELOG.md](CHANGELOG.md), then commits, tags and pushes to
`origin` (`REMOTE=name` for another). GitHub Actions build the packages and publish them with these notes. To edit the notes
first, go step by step: `make bump`, change the file, `git commit -a --amend`, `make tag push-tag`.

The notes are the subjects of the commits since the last tag. The first word chooses the group: "Add", "Fix", "Remove",
anything else is a change; `feat:` and `fix:` work too. `docs:`, `ci:`, `test:`, `style:` and `chore:` are left out.

[AGENTS.md](AGENTS.md) describes the code and its rules, for people and coding agents alike. The Makefile that `mkctl`
replaced is in the `legacy-makefile` branch.

To do: resolve the test domains through
[systemd-resolved](https://minikube.sigs.k8s.io/docs/handbook/addons/ingress-dns/#Linux) instead of replacing it.

MIT license, see [LICENSE](LICENSE).
