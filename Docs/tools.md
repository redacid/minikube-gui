# Tools

The **Tools** page shows which versions of these programs you have and installs any other one. It also shows the version of
`mkctl` itself and [updates it](start.md#update-and-remove-mkctl).

| Program | What it is for |
|---|---|
| `kubectl`, `minikube` | `mkctl` runs them for almost everything, so it needs both |
| [`helm`](https://helm.sh) | Installs applications from charts, such as [monitoring](components.md) |
| [`k9s`](https://k9scli.io) | Shows and manages what runs in the cluster, in a terminal |
| [`virtctl`](https://kubevirt.io/user-guide/user_workloads/virtctl_client_tool/) | Console, start and stop of [KubeVirt](minikube-iso.md) virtual machines |

The last three are only for you: `mkctl` works without them.

![Installed versions and the choice of a new one](images/tools.png)

```sh
mkctl install                                       # kubectl of the cluster version, latest minikube
mkctl install --kubectl 1.36.8                      # only kubectl
mkctl install --minikube 1.38.1 --dir ~/.local/bin  # another folder, this time only
mkctl install --helm latest --k9s latest            # programs mkctl itself does not need
mkctl install --list                                # versions, installed copies and search order
```

The files come from the servers of the projects. Each is compared with its published SHA-256 before it is installed.
Older versions can be installed the same way, so going back is no problem.

## Which versions fit

- **kubectl** should be within one minor version of the cluster: 1.36 to 1.38 for Kubernetes 1.37. `mkctl` warns if it is not.
- **minikube** decides which versions of Kubernetes it can start. A new Kubernetes may need a newer minikube.
- **helm** 3 and 4 are both offered. Version 4 may need other options in old scripts.
- **virtctl** should have the version of KubeVirt in the cluster.
- **k9s** and **virtctl** are offered since 2025: older releases have no checksum to compare with.
- A [patched VM image](minikube-iso.md) is made for one version of minikube.

## Which copy is used

If there are several copies, the system uses the first one it finds in the folders of `PATH`. The **Application** tab of the
settings and `mkctl install --list` show these folders in order, which copies they have and which need administrator rights.

The setting **Install tools into** chooses where new versions go:

| Folder | Good to know |
|---|---|
| `/usr/local/bin`, the default | For all users of this computer. Needs administrator rights |
| `~/.local/bin` | Only for you, no password. It has to be in `PATH` |

`mkctl` warns if the folder is not in `PATH` or if a copy in an earlier folder would stay in use. Then choose that earlier
folder, or remove the old copy. Copies from system packages are in `/usr/bin`; remove them with the package manager.

A program started from the menu can have another `PATH` than one started in a terminal. If the window does not see a version
that the terminal does, that is why.
