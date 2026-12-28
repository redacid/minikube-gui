# Troubleshooting

Start with `mkctl status`: its warnings name the most common causes. The output of the failed action has the message of the
program that failed; the commands `mkctl` runs are in it too, on lines that begin with `$`, so you can repeat one by hand.

## Deploy and start

| Symptom | What to do |
|---|---|
| "profile already exists" | The cluster is there: `mkctl start`. To begin again: `mkctl destroy`, then `mkctl deploy` |
| "profile does not exist" | There is no cluster with this name yet: `mkctl deploy`. Or the settings name another profile |
| minikube finds no `kvm2`, or permission is denied | `ls /dev/kvm` must show the file. Install libvirt, add yourself to the group `libvirt`, log out and in: [Requirements](start.md#requirements) |
| "Requested memory allocation is more than your system limit" or the computer becomes very slow | Lower CPUs and memory on the **Resources** tab |
| The start waits very long, then a timeout | Raise **Wait timeout**. With "Waiting for SSH" switch off **Built-in SSH client** |
| It stopped after the VM was up | [Run the remaining steps](cluster.md#when-a-deploy-stops-halfway) |
| New CPU, memory or version settings have no effect | They are used for a new cluster: `mkctl destroy`, `mkctl deploy` |
| `minikube` or `kubectl` is not found | `mkctl install`. If they are installed: [Which copy is used](tools.md#which-copy-is-used) |
| "the GitHub limit of 60 requests an hour is used up" | Wait as long as it says, or [add a token](settings.md#github-token) |

## Names and the browser

| Symptom | What to do |
|---|---|
| A domain does not open | [Check it](dns.md#check-it) step by step |
| "points to ..., which is not a cluster node" | The cluster was created again and has a new address: `mkctl dns setup` |
| This computer resolves no names at all | `mkctl dns restore` |
| "NetworkManager did not start dnsmasq" | Nothing was changed. Install `dnsmasq-base`. If another program uses port 53 on `127.0.1.1`, stop it |
| 404 from nginx | The name works, but no Ingress has this host and path. Check `ingressClassName: nginx` |
| 503 from nginx | The Ingress works, but its Service has no ready pods: `kubectl get pods` |

## Applications

| Symptom | What to do |
|---|---|
| `ImagePullBackOff` for an image you built | Copy it into the cluster: `mkctl image load NAME`. See [Images](components.md#images) |
| `ImagePullBackOff` for a private image | The VM does not have your login: `docker pull`, then `mkctl image load` |
| A volume claim stays `Pending` | `kubectl describe pvc NAME`. The class is missing (`mkctl storage`) or its addon is off |
| After a stop pods wait in `ContainerCreating` with "does not exist in the volumes list" | The `gp3` volume was in memory and is lost. Delete the pod and the claim, run `mkctl addons`, and create them again: [Which volumes survive a restart](components.md#which-volumes-survive-a-restart) |
| Pods stay `Pending` with "Insufficient cpu" or "Insufficient memory" | [Add a node](cluster.md#add-nodes), or lower the requests |
| The disk of the VM is full | `mkctl image prune`, then [grow it](cluster.md#grow-the-disk) |

## Nodes and load

| Symptom | What to do |
|---|---|
| Adding a node ends with "didn't return IP" | Delete that node and add it again |
| No CPU and memory figures | `mkctl metrics`, then wait a minute |
| A control plane cannot be added | The cluster has to be [highly available](cluster.md#high-availability) from the start |
| Domains stopped working after a node was deleted | The DNS server moved: `mkctl dns setup` |

## mkctl itself

| Symptom | What to do |
|---|---|
| "Cannot read the config" | The message names the line. Fix the file, or move it away to start with the defaults |
| The window does not open | Use `mkctl tui`. Over SSH there is usually no display |
| No password dialog appears | If `sudo` works without a password, none is needed. Otherwise the desktop has no polkit agent. Run the step in a terminal, such as `mkctl dns setup` |
| A new `kubectl` is not used | `mkctl install --list` shows which copy comes first |
| Deleting an addon by hand does not last | `mkctl addons` makes the cluster match the settings. Change it there |

## Assistant

| Symptom | What to do |
|---|---|
| "claude is not installed" or "codex is not installed" | Install it and sign in, or choose [another model](assistant.md#choose-a-model). A program started from the menu can have another `PATH` than your terminal |
| "the API answered with the error 401" | Check **Key of the API** on the **Assistant** tab, and that **Address of the API** belongs to the same provider |
| "the model did not answer in the agreed form" | Try again. If it happens often, the model is too small: choose a larger one |
| "the conversation is too long" | Press **New conversation**, or `F2` in the text interface |
| A command "is not allowed" | [Some commands never run](assistant.md#what-it-may-do). Run it yourself in a terminal |

## What mkctl changes on your computer

| Place | What | How to undo |
|---|---|---|
| `~/.config/mkctl/config.toml` | Your settings | Delete the file |
| `~/.minikube`, `~/.kube/config` | Files of minikube: VMs, images, access | `mkctl destroy` removes the cluster from both |
| Virtual machines in libvirt | One for each node, named after the profile | `mkctl destroy` |
| `/etc/NetworkManager`, `/etc/resolv.conf`, `systemd-resolved` | [Host DNS](dns.md#what-changes-on-this-computer) | `mkctl dns restore` |
| `kubectl`, `minikube`, `helm`, `k9s`, `virtctl` in `/usr/local/bin` or the folder you chose | Installed by `mkctl install` | Delete them |
| `sa-token.txt` | Created by `mkctl token` | Delete the file and [the account](cluster.md#token-for-other-programs) |
| `*.rawdisk.bak` in `~/.minikube/machines` | Copy made before growing the disk | Delete it |

`mkctl` has no service in the background and collects no data about you. It downloads what you ask for, such as tools and their
lists of versions, metrics-server, Longhorn or the patched VM image. While the window or the text interface is open, it asks GitHub
every hour for a new version of itself and the number of its stars, unless you [switch that off](settings.md#application). minikube downloads its own images.

Only the assistant sends out what you write and what is in the cluster, and only when you use it:
[What leaves your computer](assistant.md#what-leaves-your-computer).

## Report a problem

Open an [issue](https://github.com/redacid/minikube-gui/issues) with the version (`mkctl --version`), your system, what you
did and the output. **Copy** above the output takes all of it. Look through it first: it can contain addresses and names from
your cluster. Never attach `sa-token.txt` or `~/.kube/config`.
