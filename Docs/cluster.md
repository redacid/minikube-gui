# Cluster and nodes

## Deploy

**Deploy new cluster**, or `mkctl deploy`, does five things one after another:

1. `minikube start` with your [settings](settings.md): the VM, Kubernetes, the network.
2. [Addons](components.md#addons), including the ingress controller and the DNS server.
3. [Storage classes](components.md#storage-classes), and [Longhorn](components.md#longhorn) if you switched it on in the settings.
4. [metrics-server](components.md#metrics-server), for the CPU and memory figures.
5. [Host DNS](dns.md), so that your domains open on this computer. This is the step that may ask for your password.

Deploy only creates. If a cluster with this profile name exists, it stops without touching it, because `minikube start` with
other settings would change the existing cluster in place.

### When a deploy stops halfway

The output shows the step that failed; each begins with a line such as `== Apply addons`. Fix the cause and run the
remaining steps, each is an action of its own:

| If this failed | Continue with |
|---|---|
| `minikube start` | `mkctl destroy`, then `mkctl deploy` |
| Apply addons | `mkctl addons`, `mkctl storage`, `mkctl metrics`, `mkctl dns setup` |
| Apply storage classes | `mkctl storage`, `mkctl metrics`, `mkctl dns setup` |
| Install Longhorn | `mkctl longhorn`, `mkctl metrics`, `mkctl dns setup` |
| Install metrics-server | `mkctl metrics`, `mkctl dns setup` |
| Set up DNS | `mkctl dns setup` |

If Longhorn is switched on, run `mkctl longhorn` after `mkctl storage`.

You can run a step again even if it has worked before.

## State

The **Cluster** page and `mkctl status` show the same:

```text
Profile     minikube
Host        Running
API server  Running
Driver      kvm2, CNI flannel
VM image    minikube-v1.38.0-amd64.iso
API address https://192.168.39.198:8443
Kubernetes  1.37.3
Runtime     containerd
Nodes       192.168.39.198
Resources   4 CPU, 6144 MB RAM, 20480 MB disk
Addons      ingress, csi-hostpath-driver, default-storageclass, storage-provisioner, volumesnapshots

Usage
  CPU      0.15 of 4 cores
  Memory   2.01 GB of 6.20 GB
  VM disk  2.31 GB of 18.60 GB
  Pods     17 of 110
```

Below that come nodes, workloads, pods with problems, ingresses and volume claims.

Warnings tell where the cluster differs from the settings, for example another Kubernetes version or a smaller disk. That is
no error: a cluster keeps what it was created with. To get the new values, deploy it again.

## Start and stop

`mkctl stop` shuts the VMs down and frees their CPU and memory. `mkctl start` starts them again as they were; it does not
apply changed settings. [A cluster made by `mkctl` 0.1.0](components.md#which-volumes-survive-a-restart) can lose volumes
when it stops.

The cluster does not start by itself after the computer restarts.

## Destroy

`mkctl destroy` deletes the VMs and all data in the cluster, after a question. It cannot be undone. Your settings stay, and
so does the DNS of this computer: run `mkctl dns restore` too if you will not deploy again.

## Nodes

![Nodes with their load and the form to add more](images/nodes.png)

The **Nodes** page and `mkctl node list` show for every node the CPU, memory, disk and pods in use, what the pods requested,
and the versions. CPU and memory need [metrics-server](components.md#metrics-server).

### Add nodes

```sh
mkctl node add                                  # a worker with 4 CPUs and 4096 MB
mkctl node add --count 2 --cpus 2 --memory-mb 3072
```

Each node is a separate VM. From 1 to 5 are added at a time, with at least 1800 MB each. They can differ in size from the
first node and from each other; the size of the disk is the one of the cluster.

Use this rather than `minikube node add`: that command gives the first added node 2200 MB of memory whatever you want, and
clears the list of enabled addons.

With several nodes keep the `patched` [ingress DNS](dns.md#which-server-answers), the default. For volumes that work on all
nodes use the [Rancher local path](components.md#your-own-classes) template; they are emptied when the cluster stops.

### Delete a node

```sh
mkctl node list
```

```sh
mkctl node remove minikube-m02
```

Its pods move to other nodes; what was stored on it is lost. The first node is the primary one and goes away only with the
whole cluster. If the DNS server ran on the deleted node, `mkctl` starts it on another one. Its address changes then, so run
`mkctl dns setup`.

### High availability

To have several control planes, switch on **High availability control plane** on the **Cluster** tab of the settings before
you deploy. minikube then creates three nodes. Only such a cluster can get more control planes later:
`mkctl node add --control-plane`.

## Grow the disk

```sh
mkctl disk-extend --size-gb 60
```

Without `--size-gb` the size comes from the settings. The steps:

1. Stop the cluster.
2. Copy the disk to a `.bak` file next to it, unless you gave `--no-backup`.
3. Grow the disk, its partition and the file system.
4. Start the cluster and show the new size.

It works with the `kvm2` driver and one node. A disk can only grow. The copy takes as much space as the data in the disk and
is not deleted: remove `~/.minikube/machines/PROFILE/PROFILE.rawdisk.bak` yourself once the cluster works.

## Access

`minikube` writes the cluster into `~/.kube/config` under the name of the profile and makes it the current one. To keep the
cluster you work with now, switch on **Keep current kubectl context** on the **Access** tab before you deploy. `mkctl` itself
always names the cluster explicitly, so it never touches another one you are connected to.

A shell in the VM:

```sh
mkctl shell
```

### Token for other programs

Some programs, such as a dashboard or a CI job, need a token instead of `~/.kube/config`:

```sh
mkctl token         # create it
mkctl api-check     # try it
```

This creates the service account `mkctl-admin` with the `cluster-admin` role and saves its token to the file from the
settings, readable only by you. The name of the account, the lifetime (one year) and the file are settings on the **Access**
tab. The file is `sa-token.txt` in the current folder; give a full path to always have it in one place.

**The token is a key to the whole cluster.** Whoever has it can do everything until it expires. Do not commit it. To revoke it
before that, delete the account:

```sh
kubectl -n kube-system delete serviceaccount mkctl-admin
```

## Several clusters

A cluster is a profile, and each settings file names one. Keep a file for each cluster:

```sh
mkctl config > second.toml
```

Change `profile` in it, and usually `cpus`, `memory` and `domains`, then:

```sh
mkctl -c second.toml deploy
```

```sh
mkctl -c second.toml gui
```

The domains of two clusters must differ, because each domain leads to one cluster. A file like this can also live in the
repository of a project, so that a team has the same cluster. `mkctl` never reads one from the current folder by itself.
