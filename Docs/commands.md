# Commands

`mkctl COMMAND --help` prints the same in the terminal. [Command line](interfaces.md#command-line) explains when commands
ask, how they behave in scripts, and the exit codes.

These options work with every command:

| Option | Meaning |
|---|---|
| `-c FILE`, `--config FILE` | Use this settings file instead of `~/.config/mkctl/config.toml` |
| `-y`, `--yes` | Do not ask for confirmation |
| `-h`, `--help` | Help for the command |
| `-V`, `--version` | Version of `mkctl` (only without a command) |

## Look

These change nothing.

| Command | What it shows |
|---|---|
| `mkctl status` | State of the cluster and where it differs from the settings |
| `mkctl config` | Settings in effect, as a settings file |
| `mkctl node list` | Nodes with their load and versions |
| `mkctl image list` | Images in the cluster, their size, used or not |
| `mkctl addons --list` | Addons minikube offers; `[x]` are in the settings, `(enabled)` are on in the cluster |
| `mkctl storage --list` | Storage classes in the settings and in the cluster |
| `mkctl storage --templates` | Templates of storage classes for the settings file |
| `mkctl install --list` | Copies and published versions of the [tools](tools.md), and the search order |
| `mkctl versions` | Kubernetes versions to choose from, and the VM image a new cluster gets |
| `mkctl update --check` | Whether there is a new version of `mkctl` |
| `mkctl about` | The version of `mkctl`, its documentation, source code and number of stars on GitHub |
| `mkctl api-check` | Answer of the API to the saved token |

## Interfaces

| Command | What it does |
|---|---|
| `mkctl gui` | Opens the window. `--settings`, `--images`, `--nodes`, `--tools`, `--assistant` or `--about` choose the page |
| `mkctl tui` | Opens the text interface |
| `mkctl ask` | A conversation with the [assistant](assistant.md); `mkctl ask "REQUEST"` answers one request. `--yes` does not count here: it asks before every change |
| `mkctl ask --image FILE "REQUEST"` | Sends a picture with the request. Repeat `--image` for more |
| `mkctl ask --continue` | Goes on with the last conversation of the window and the text interface, `--continue=ID` with another one. Without it nothing is kept |
| `mkctl ask --list` | Lists the conversations with their IDs |
| `mkctl ask --rename ID NAME`, `mkctl ask --delete ID` | Gives a conversation another name; deletes it with its pictures |
| `mkctl ask --models` | Lists the models of the chosen provider, for `ai_model` in the [settings](settings.md#assistant) |

## Cluster

| Command | What it does |
|---|---|
| `mkctl deploy` | [Creates the cluster](cluster.md#deploy) and sets up addons, storage classes, metrics and host DNS |
| `mkctl deploy --vm-image patched` | The same with [another VM image](minikube-iso.md): `standard`, `patched`, or a file or address of your own |
| `mkctl start` | Starts a stopped cluster |
| `mkctl stop` | Stops the cluster |
| `mkctl destroy` | Deletes the cluster and its data |
| `mkctl shell` | Opens a shell in the VM of the first node |
| `mkctl disk-extend` | [Grows the disk](cluster.md#grow-the-disk) and restarts the cluster |

Options of `disk-extend`:

| Option | Default | Meaning |
|---|---|---|
| `--size-gb N` | `disk_gb` from the settings | New size in GiB |
| `--no-backup` | makes a copy | Do not copy the disk first |

## Nodes

| Command | What it does |
|---|---|
| `mkctl node add` | [Adds nodes](cluster.md#add-nodes) |
| `mkctl node remove NAME` | Deletes a node, by the name `node list` shows |

Options of `node add`:

| Option | Default | Meaning |
|---|---|---|
| `--count N` | 1 | How many, up to 5 |
| `--cpus N` | 4 | CPUs of each |
| `--memory-mb N` | 4096 | Memory of each, at least 1800 |
| `--control-plane` | worker | Add control planes; only in a highly available cluster |

## Components

| Command | What it does |
|---|---|
| `mkctl addons` | Enables the [addons](components.md#addons) from the settings and the chosen ingress DNS, disables the rest |
| `mkctl storage` | Applies the [storage classes](components.md#storage-classes) from the settings |
| `mkctl longhorn` | Installs [Longhorn](components.md#longhorn) with its settings, or applies them to an installed one |
| `mkctl metrics` | Installs [metrics-server](components.md#metrics-server) |

## Images

| Command | What it does |
|---|---|
| `mkctl image pull IMAGE` | Downloads an image from a registry into the cluster |
| `mkctl image load IMAGE...` | Copies images from the Docker of this computer |
| `mkctl image load-archive FILE` | Loads a file made with `docker save` |
| `mkctl image remove IMAGE...` | Deletes images; ones in use are refused |
| `mkctl image prune` | Deletes all images that nothing uses |

## Host DNS

| Command | What it does |
|---|---|
| `mkctl dns setup` | Sends your domains to the cluster. [What changes](dns.md#what-changes-on-this-computer) |
| `mkctl dns restore` | Goes back to systemd-resolved |

## Access

| Command | What it does |
|---|---|
| `mkctl token` | Creates an admin account and saves its [token](cluster.md#token-for-other-programs) |

## Install

`mkctl install` without options installs what `mkctl` needs: `kubectl` of the cluster version and the latest `minikube`. If you
name programs, only those are installed. [What they are for](tools.md).

| Option | Meaning |
|---|---|
| `--kubectl VERSION` | Such as `1.37.3`, or `latest` |
| `--minikube VERSION` | Such as `1.38.1`, or `latest` |
| `--helm VERSION` | Such as `4.3.3`, or `latest` |
| `--k9s VERSION` | Such as `0.60.0`, or `latest` |
| `--virtctl VERSION` | Such as `1.10.0`, or `latest`. Take the version of your KubeVirt |
| `--dir FOLDER` | Install there this time, instead of the folder from the settings |

`mkctl update` installs the newest version of `mkctl` itself: [how it works](start.md#update-and-remove-mkctl).

## In a script

A cluster for a test run, without host DNS and without questions. `deploy` always sets up host DNS and needs root
rights for it, so this takes the steps one by one:

```sh
set -e
mkctl config > ci.toml
sed -i 's/^profile = .*/profile = "ci"/' ci.toml
minikube start -p ci --driver=docker --container-runtime=containerd
mkctl -y -c ci.toml addons
mkctl -y -c ci.toml storage
kubectl --context ci apply -f app.yaml
mkctl -y -c ci.toml destroy
```
