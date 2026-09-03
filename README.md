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


https://minikube.sigs.k8s.io/docs/contrib/building/iso/

```text
/home/redacid/ProjectsOriginal/minikube/deploy/iso/minikube-iso/board/minikube/x86_64/grub.cfg

set default="0"
set timeout="0"

menuentry "Buildroot" {
  linux /boot/bzimage console=tty0 rw net.ifnames=0 biosdevname=0 # kernel
  initrd /boot/initrd # rootfs
}
```

```text
/home/redacid/ProjectsOriginal/minikube/deploy/iso/minikube-iso/board/minikube/x86_64/isolinux.cfg

default 1
label 1
      kernel /boot/bzImage
      initrd /boot/initrd
      append root=/dev/sr0 loglevel=3 console=ttyS0 noembed nomodeset norestore waitusb=10 random.trust_cpu=on hw_rng_model=virtio systemd.legacy_systemd_cgroup_controller=yes net.ifnames=0 biosdevname=0


```

```shell
GIT_TERMINAL_PROMPT=1 make buildroot
```
```shell
make iso-menuconfig-x86_64
```
```shell
make minikube-iso-x86_64
```

```shell
make linux-menuconfig-x86_64
```

```text
# for longhorn
nfs-common 
open-iscsi

# nftables та залежності
nftables
libnftnl
libmnl
jansson

# iptables (для сумісності)
iptables
iptables-nft          # nft backend для iptables команд

# Мережеві утиліти
iproute2
bridge-utils
conntrack-tools
ethtool
ipset

# Для KubeVirt networking
passt                 # userspace networking (альтернатива masquerade)
socat
```

```text
# Netfilter core
CONFIG_NETFILTER=y
CONFIG_NETFILTER_ADVANCED=y
CONFIG_NF_CONNTRACK=m
CONFIG_NF_NAT=m

# nftables
CONFIG_NF_TABLES=m
CONFIG_NF_TABLES_INET=y
CONFIG_NF_TABLES_NETDEV=y
CONFIG_NFT_NUMGEN=m
CONFIG_NFT_CT=m
CONFIG_NFT_COUNTER=m
CONFIG_NFT_LOG=m
CONFIG_NFT_LIMIT=m
CONFIG_NFT_MASQ=m
CONFIG_NFT_REDIR=m
CONFIG_NFT_NAT=m
CONFIG_NFT_REJECT=m
CONFIG_NFT_COMPAT=m
CONFIG_NFT_HASH=m
CONFIG_NFT_FIB_INET=m

# nftables для IPv4
CONFIG_NF_TABLES_IPV4=y
CONFIG_NFT_CHAIN_ROUTE_IPV4=m
CONFIG_NFT_REJECT_IPV4=m
CONFIG_NFT_DUP_IPV4=m
CONFIG_NFT_FIB_IPV4=m
CONFIG_NF_NAT_IPV4=m
CONFIG_NF_NAT_MASQUERADE_IPV4=m

# nftables для IPv6
CONFIG_NF_TABLES_IPV6=y
CONFIG_NFT_CHAIN_ROUTE_IPV6=m
CONFIG_NFT_REJECT_IPV6=m
CONFIG_NFT_DUP_IPV6=m
CONFIG_NFT_FIB_IPV6=m
CONFIG_NF_NAT_IPV6=m
CONFIG_NF_NAT_MASQUERADE_IPV6=m

# iptables (legacy compatibility)
CONFIG_IP_NF_IPTABLES=m
CONFIG_IP_NF_FILTER=m
CONFIG_IP_NF_NAT=m
CONFIG_IP_NF_TARGET_MASQUERADE=m
CONFIG_IP_NF_MANGLE=m

# Bridge netfilter
CONFIG_BRIDGE_NETFILTER=m
CONFIG_BRIDGE_NF_EBTABLES=m

# Connection tracking
CONFIG_NF_CONNTRACK_MARK=y
CONFIG_NF_CONNTRACK_ZONES=y
CONFIG_NF_CONNTRACK_EVENTS=y

# TUN/TAP для KubeVirt
CONFIG_TUN=m
CONFIG_MACVLAN=m
CONFIG_MACVTAP=m
CONFIG_VETH=m

# KVM/Virtualization (якщо ще немає)
CONFIG_KVM=m
CONFIG_KVM_INTEL=m
CONFIG_KVM_AMD=m
CONFIG_VHOST_NET=m
```

```text
# Target packages -> Networking applications
BR2_PACKAGE_NFTABLES=y
BR2_PACKAGE_IPTABLES=y
BR2_PACKAGE_IPROUTE2=y
BR2_PACKAGE_BRIDGE_UTILS=y
BR2_PACKAGE_CONNTRACK_TOOLS=y
BR2_PACKAGE_ETHTOOL=y
BR2_PACKAGE_IPSET=y
BR2_PACKAGE_SOCAT=y

# Target packages -> Libraries -> Networking
BR2_PACKAGE_LIBNFTNL=y
BR2_PACKAGE_LIBMNL=y
BR2_PACKAGE_JANSSON=y

# Для passt (може знадобитись додати як external package)
# BR2_PACKAGE_PASST=y
```