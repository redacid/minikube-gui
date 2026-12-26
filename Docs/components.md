# Addons, storage, images

## Addons

![Addons to tick before applying](images/addons.png)

Addons are parts of minikube that can be switched on: dashboards, storage, registries and more. **Apply addons** lists what
your version of minikube offers. Point at a name to read what it does.

```sh
mkctl addons --list     # what there is, [x] marks the ones in your settings
mkctl addons            # apply
```

Applying makes the cluster match the settings: ticked addons are enabled, **all others are disabled**, also ones you enabled
with `minikube addons enable`.

`ingress`, the ingress controller, is always on, and so is one DNS server. [Host DNS](dns.md) explains the choice between two.

The default is `default-storageclass`, `storage-provisioner`, `csi-hostpath-driver` and `volumesnapshots`.

## Storage classes

![Editing a storage class](images/storage.png)

A storage class tells Kubernetes how to create a volume. Two come ready, named after the classes of AWS, so manifests
written for EKS work unchanged:

| Class | Volumes are made by | Addon |
|---|---|---|
| `gp3` | `hostpath.csi.k8s.io`, with snapshots | `csi-hostpath-driver` |
| `efs-sc` | `k8s.io/minikube-hostpath` | `storage-provisioner` |

They only have the names of the AWS classes. The volumes are folders in the VM, without the speed, the size limits or the
sharing between nodes of the real ones.

### Which volumes survive a restart

All of them do. The system of a VM runs from memory and only some of its folders are on the disk, so **Apply addons**, which
is also a part of deploying, moves the volumes of `csi-hostpath-driver` (`gp3`) and `storage-provisioner-rancher` to one of
these: `/data`. The volumes of `efs-sc`, `standard` and the hostPath template are on the disk anyway.

`mkctl` 0.1.0 did not do that. If it made your cluster, or you enabled one of these addons with `minikube`, the volumes are
still in memory and are lost when the cluster stops. **Before you stop it:**

1. Copy what you need out of Rancher local path volumes. The existing ones stay in memory; only new ones go to the disk.
2. Stop the pods that use `gp3` volumes. These volumes are copied to the disk, and what is written during or after the copy
   is lost.
3. With a newer `mkctl`, run **Apply addons**, or `mkctl addons`, once.

If a pod already waits for a lost volume, delete the pod and its claim, and create them again.

### Your own classes

Edit the classes under **Apply storage classes** or on the **Storage classes** tab of the settings. **Add from a template**
starts a new one:

| Template | Provisioner | Needs the addon |
|---|---|---|
| hostPath, one node | `k8s.io/minikube-hostpath` | `storage-provisioner` |
| CSI hostpath, with snapshots | `hostpath.csi.k8s.io` | `csi-hostpath-driver` |
| Rancher local path, several nodes | `rancher.io/local-path` | `storage-provisioner-rancher` |
| Longhorn, copies on several nodes | `driver.longhorn.io` | none, [install Longhorn](#longhorn) |
| Empty, for any other provisioner | yours | |

The fields of a class:

| Field | In the file | Meaning |
|---|---|---|
| Name | `name` | What `storageClassName` in a claim refers to |
| Provisioner | `provisioner` | The program that creates the volumes |
| Volume after its claim is deleted | `reclaim_policy` | `Delete`, or `Retain` to keep the data |
| Create the volume | `volume_binding_mode` | `Immediate`, or `WaitForFirstConsumer` to wait until a pod needs it, on the node of that pod |
| Volumes can grow | `allow_expansion` | Allow raising the size in a claim, if the provisioner can do it |
| Default class | `default` | Used by claims that name no class. Only one can be the default |
| Parameters of the provisioner | `parameters` | `key=value` items, see its documentation |
| Mount options | `mount_options` | Such as `noatime` |

```sh
mkctl storage --list          # classes in the settings and in the cluster
mkctl storage --templates     # templates to paste into the settings file
mkctl storage                 # apply
```

Applying creates or updates the ticked classes and deletes those `mkctl` added before that are no longer ticked. Classes from
elsewhere are never deleted. Kubernetes does not allow changing the provisioner, its parameters, the reclaim policy or the
binding mode of a class; `mkctl` then deletes the class and creates it again. Existing volumes stay and keep their old
parameters.

### Your class as the default

The `default-storageclass` addon makes `standard`, the class of minikube, the default again on every start. So untick this
addon, run **Apply addons**, then switch on **Default class** for yours and run **Apply storage classes**.

### Longhorn

![Install Longhorn: the steps and the settings](images/longhorn.png)

[Longhorn](https://longhorn.io) keeps copies of a volume on several nodes and makes snapshots and backups. It needs programs the
standard VM image does not have, so choose the [patched one](minikube-iso.md) before you deploy.

**Install Longhorn**, or `mkctl longhorn`, shows its settings and what will be done, then installs it and waits until it is ready.
The first time takes several minutes. To get it together with a new cluster, switch on **Install Longhorn with a new cluster** on the
**Longhorn** tab of the settings.

Volumes are made by the class `longhorn`:

```yaml
apiVersion: v1
kind: PersistentVolumeClaim
metadata:
  name: data
spec:
  storageClassName: longhorn
  accessModes: [ReadWriteOnce]
  resources: {requests: {storage: 1Gi}}
```

To change the settings, run the action again. Volumes that exist keep their number of copies and reclaim policy. A new folder is used
only by nodes added later. A newer version is installed the same way: one minor version at a time, and never back.

- **Copies.** Each copy is on a node of its own. With more copies than nodes volumes work, but Longhorn shows them as degraded.
- **Several classes.** The template **Longhorn, copies on several nodes** starts a class with your own parameters.
- **Web interface.** `kubectl -n longhorn-system port-forward service/longhorn-frontend 8080:80`, then open http://localhost:8080.

`mkctl` does not remove Longhorn: that deletes all its volumes. The
[documentation of Longhorn](https://longhorn.io/docs/latest/deploy/uninstall/) tells how.

## metrics-server

```sh
mkctl metrics
```

Installs [metrics-server](https://github.com/kubernetes-sigs/metrics-server), which measures CPU and memory for `mkctl`,
`kubectl top` and autoscaling. The figures appear about a minute later. The version is a setting, `latest` by default. The
addon `metrics-server` is another way to get it: use one of the two.

To remove it:

```sh
kubectl delete -f https://github.com/kubernetes-sigs/metrics-server/releases/latest/download/components.yaml
```

## Images

![Images on the host and in the cluster](images/images.png)

The cluster has its own store of images, separate from the Docker of your computer. An image you built has to be copied
there before a pod can use it:

```sh
docker build -t my-app:dev .
```

```sh
mkctl image load my-app:dev
```

In the manifest set `imagePullPolicy: IfNotPresent`. Without it Kubernetes tries to download an image with the tag `latest`
even if it is there. After loading a new build under the same name restart the pods:
`kubectl rollout restart deployment/my-app`.

| Command | What it does |
|---|---|
| `mkctl image list` | Images in the cluster, their size, and whether something uses them |
| `mkctl image pull nginx:1.29` | Download from a registry into the cluster |
| `mkctl image load my-app:dev` | Copy from the Docker of this computer |
| `mkctl image load-archive app.tar` | Load a file made with `docker save` |
| `mkctl image remove my-app:dev` | Delete by name |
| `mkctl image prune` | Delete all that nothing uses |

An image counts as used if a pod, Deployment, StatefulSet, DaemonSet, Job or CronJob refers to it. Such images cannot be
deleted.

**Private registries.** The VM does not have your logins. Run `docker pull` on this computer, then `mkctl image load`. For
pods that download by themselves create an
[image pull secret](https://kubernetes.io/docs/tasks/configure-pod-container/pull-image-private-registry/).

## Prometheus and Grafana

`mkctl` does not install them, but its cluster runs them well. With [Helm](https://helm.sh):

```sh
helm repo add prometheus-community https://prometheus-community.github.io/helm-charts
```

```sh
helm install prometheus prometheus-community/kube-prometheus-stack --create-namespace --namespace monitoring
```
