# Host DNS

After **Set up DNS** the names of your applications open on this computer: an Ingress with the host `app.minikube` is
`http://app.minikube` in the browser. You do not edit `/etc/hosts`.

![What setting up DNS will do](images/dns.png)

## How it works

```text
browser ─> dnsmasq on this computer ─┬─ *.minikube, *.local.domain ─> DNS server in the cluster ─> address of the ingress
                                     └─ everything else ─> the DNS of your network
```

1. An Ingress in the cluster lists the host `app.minikube`.
2. The browser asks for `app.minikube`. dnsmasq, run by NetworkManager, sends names under your domains to the cluster.
3. The DNS server in the cluster finds the Ingress and answers with the address of the ingress controller.
4. The browser connects there, and the controller passes the request on to your application.

A name that no Ingress lists has no address. Hosts with a wildcard, such as `*.app.minikube`, work too.

## Choose the domains

The setting is **Domains served by the cluster**, one per line; the default is `minikube` and `local.domain`. Every name
under them is asked of the cluster, so do not take a domain that exists on the internet or in your company network: its real
names would stop working on this computer. `test` is reserved for such use.

## Set up and undo

```sh
mkctl dns setup
```

```sh
mkctl dns restore
```

Deploy runs the setup for you. Run it again

- after you changed the domains;
- after the cluster was created again, because its address is new;
- after you switched to the other DNS server or `mkctl` says that its address may have changed.

`mkctl status` warns if a domain is not set up or leads to an address that is not a node of the cluster.

To drop a domain, run `mkctl dns restore` first, then remove it from the settings and set up again. Otherwise its file stays.

## What changes on this computer

The setup needs NetworkManager and dnsmasq. It

| Changes | How |
|---|---|
| `/etc/NetworkManager/dnsmasq.d/DOMAIN.conf` | A file for each domain, with the address in the cluster |
| `/etc/NetworkManager/conf.d/dnsmasq.conf` | Makes NetworkManager run dnsmasq |
| `/etc/resolv.conf` | Points at dnsmasq, `127.0.1.1`. The first original is kept in `/etc/resolv.conf.mkctl.bak` |
| `systemd-resolved` | Switched off |

The network may drop for a few seconds. If dnsmasq does not start, the setup stops before it changes `/etc/resolv.conf`, so
you are not left without DNS.

`mkctl dns restore` deletes the first two, switches `systemd-resolved` on and points `/etc/resolv.conf` at it. If your system
did not use systemd-resolved before, put your own file back instead:

```sh
sudo cp /etc/resolv.conf.mkctl.bak /etc/resolv.conf
```

While the cluster is stopped only its own domains do not work. Everything else resolves as usual.

## Which server answers

**Ingress DNS** on the **Addons and host DNS** tab chooses the server in the cluster:

| | `patched`, the default | `native` |
|---|---|---|
| What it is | [A small server](../build-ingress-dns) made for `mkctl` | The `ingress-dns` addon of minikube |
| Answers with | the address of the ingress controller | the address of its own pod |
| Nodes | any number | one: with more the address can be wrong |

To switch, choose the other one under **Apply addons**, apply, then run **Set up DNS**.

## Check it

What the cluster answers:

```sh
dig +short @"$(minikube ip)" app.minikube
```

What this computer answers:

```sh
getent hosts app.minikube
```

| Result | Cause |
|---|---|
| The first gives no address | No Ingress lists this host, or the ingress controller has not given it an address yet: `kubectl get ingress -A` |
| Only the second gives none | Host DNS is not set up for this domain: `mkctl dns setup` |
| Both work, the browser does not | The browser asks a DNS server of its own: switch off "secure DNS" (DNS over HTTPS) for these names |

A VPN client can replace `/etc/resolv.conf` with its own. Set up DNS again after you disconnect.

## HTTPS

The ingress controller answers HTTPS with a certificate of its own, which browsers warn about. For one they trust, create a
certificate with [mkcert](https://github.com/FiloSottile/mkcert) and put it into a Secret:

```sh
mkcert -install && mkcert app.minikube
```

```sh
kubectl create secret tls app-tls --cert app.minikube.pem --key app.minikube-key.pem
```

Then add it to the Ingress:

```yaml
spec:
  tls:
    - hosts: [app.minikube]
      secretName: app-tls
```
