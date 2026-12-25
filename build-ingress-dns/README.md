# Patched ingress DNS

A small DNS server that runs in the cluster and answers with the address of the ingress for every host an Ingress lists,
wildcards included. `mkctl` runs it when "Ingress DNS" is `patched`.

The `ingress-dns` addon of minikube answers with the address of its own pod. With several nodes that pod may run on another
node than the ingress controller, and the answer is wrong. This server takes the address from the status of the Ingress.

It is one file for Node.js without dependencies, based on
[minikube-ingress-dns](https://gitlab.com/cryptexlabs/public/development/minikube-ingress-dns) by Cryptex Labs (MIT).

```sh
make dns-image-test     # the tests
make dns-image          # build the image
```

The name and the tag of the image are `MKCTL_DNS_IMAGE` in [.cargo/config.toml](../.cargo/config.toml), the same value that is
built into `mkctl`. The pod itself is described in [src/ingress_dns.rs](../src/ingress_dns.rs).

To release a change, raise the tag there. GitHub Actions publish the new image from `main` and never overwrite a published
tag, so older versions of `mkctl` keep the image they were tested with.
