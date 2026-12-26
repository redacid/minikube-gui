# mkctl

**English** · [Українська](README.uk.md)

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
- **Longhorn and KubeVirt.** One setting takes a VM image that has what they need, with its checksum verified. Longhorn itself is one button.
- **Any version of the tools.** Install a chosen `kubectl`, `minikube`, `helm`, `k9s` or `virtctl` with its checksum verified.
- **Updates itself.** Looks for a new version every hour, verifies it and installs it when you agree.
- **An assistant that asks first.** Say what you need; Claude Code, Codex or a model of your choice proposes the commands, you decide.

## Install

Download a package from [Releases](https://github.com/redacid/minikube-gui/releases), then:

```sh
sudo apt install ./mkctl_*_amd64.deb      # Debian 12+, Ubuntu 22.04+, Mint 21+
sudo dnf install ./mkctl-*.x86_64.rpm     # Fedora
```

For other systems there is a `tar.gz` with the binary alone. `SHA256SUMS` has the checksums. If there is no release yet,
[build a package](#build-a-package).

[Get started](Docs/start.md#requirements) lists the programs it needs, such as libvirt for the default `kvm2` driver.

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

[Get started](Docs/start.md) goes on from here to the first application in the browser. `mkctl --help` lists the commands.

## A closer look

### Every step is announced

Choose an action and `mkctl` reads the cluster and lists what it is about to do. Change a setting and the list follows.
Nothing runs until you confirm.

![Set up DNS: the steps, the warnings and the domains](Docs/images/dns.png)

### Nodes and their load

![Two nodes with CPU, memory, disk and pods](Docs/images/nodes.png)

### Storage classes you can edit

![The gp3 class with its fields open](Docs/images/storage.png)

### An assistant that asks first

It looks into the cluster by itself. Every change waits for **Run**, with the full command and manifest.

![The assistant shows a manifest and waits for a decision](Docs/images/assistant.png)

### The same in a terminal

![The text interface](Docs/images/tui.png)

<details>
<summary>More pages: images, addons, tools, settings</summary>

![Images on the host and in the cluster](Docs/images/images.png)

![Addons to tick before applying](Docs/images/addons.png)

![Installed versions of the tools and of mkctl](Docs/images/tools.png)

![Cluster settings in tabs](Docs/images/settings.png)

</details>

## Documentation

Also as a [site](https://redacid.github.io/minikube-gui/) with search.

| Page | What is in it |
|---|---|
| [Get started](Docs/start.md) | Requirements, installation, the first cluster and application |
| [Window, text interface, commands](Docs/interfaces.md) | How the three interfaces work, all keys, scripts |
| [Cluster and nodes](Docs/cluster.md) | Deploy, state, nodes, disk, access, several clusters |
| [Addons, storage, images](Docs/components.md) | Addons, storage classes and which volumes survive a restart, metrics, images |
| [Host DNS](Docs/dns.md) | How `app.minikube` opens in the browser, what changes on the computer |
| [Tools](Docs/tools.md) | Versions, folders, which copy is used |
| [Assistant](Docs/assistant.md) | Choosing a model, what it may do, what it sends |
| [Settings](Docs/settings.md) | Every setting and its key in the file |
| [Commands](Docs/commands.md) | Every command and option |
| [Troubleshooting](Docs/troubleshooting.md) | Symptoms and what to do, what `mkctl` changes on the computer |
| [Patched VM images](Docs/minikube-iso.md) | For Longhorn and KubeVirt, and how to build your own |
| [Releases](Docs/releases.md) | For maintainers: publishing `mkctl` and the images |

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
make site-serve               # the same at http://127.0.0.1:8000, updated while you write (SITE=mkdocs.uk.yml: Ukrainian)
```

The documentation is in two languages: change a page in `Docs` and its translation in `Docs/uk` together, and `README.md`
with `README.uk.md`. The tests check that both describe every setting and command.

The patched ingress DNS is built from [build-ingress-dns](build-ingress-dns) and published to GitHub Packages. Its image
is a build setting, `MKCTL_DNS_IMAGE` in [.cargo/config.toml](.cargo/config.toml). Change it there, or for one build:
`MKCTL_DNS_IMAGE=example.org/ingress-dns:1.0 make build`.

GitHub Actions test and package every push to `main` and every pull request, and publish this documentation to GitHub
Pages.

### Release a version

```sh
make changelog               # what the release notes will say
make release                 # publishes 0.1.0 -> 0.1.1; BUMP=minor, BUMP=major or NEW=1.0.0 choose another version
```

[Releases](Docs/releases.md) has the details: which version to choose, editing the notes, the VM and DNS images, and what to
do when a release fails.

[AGENTS.md](AGENTS.md) describes the code and its rules, for people and coding agents alike. The Makefile that `mkctl`
replaced is in the `legacy-makefile` branch.

To do: resolve the test domains through
[systemd-resolved](https://minikube.sigs.k8s.io/docs/handbook/addons/ingress-dns/#Linux) instead of replacing it.

MIT license, see [LICENSE](LICENSE).
