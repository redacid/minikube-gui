# Minikube

### Requrements
    Before run need install minikube and kubectl

```sh
make install-kubectl
make install-minikube
```
### Start/Stop Minikube cluster

#### First start(deploy cluster)
```sh
make minikube-deploy
```
#### Start stopped cluster 
```sh
make minikube-start
```
#### Stop cluster
```sh
make minikube-stop
```
#### Destroy cluster
```sh
make minikube-destroy
```

### Patched version of ingress-dns
    Original version always return ip of ingress-dns pod, this is no problem if used one minikube-node.  
    Patched version return ip of ingress-controller and normal worked with multiple minikube-nodes.  
    Image location https://hub.docker.com/repository/docker/gitlabprozorro/minikube-ingress-dns/tags  
    Sources in build-ingress-dns directory.  

* for StatefulSet and ReplicaSet use "csi-hostpath-sc" storage class

### TODO
    Support processing DNS requests for test domains with systemd-resolved
    https://minikube.sigs.k8s.io/docs/handbook/addons/ingress-dns/#Linux



```shell
helm repo add prometheus-community https://prometheus-community.github.io/helm-charts
helm repo update
helm install prometheus \
  --create-namespace \
  --namespace monitoring \
  prometheus-community/kube-prometheus-stack
```

```shell
kubectl delete -f https://github.com/kubernetes-sigs/metrics-server/releases/latest/download/components.yaml
```



```text
✨  Automatically selected the docker driver. Other choices: kvm2, vmware, none, ssh
❗  Starting v1.39.0, minikube will default to "containerd" container runtime. See #21973 for more info.
❗  For an improved experience it's recommended to use Docker Engine instead of Docker Desktop.
Docker Engine installation instructions: https://docs.docker.com/engine/install/#server
📌  Using Docker driver with root privileges
👍  Starting "minikube-1.35.0" primary control-plane node in "minikube-1.35.0" cluster
🚜  Pulling base image v0.0.50 ...
```