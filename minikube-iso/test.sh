#!/usr/bin/env bash
# Starts a built image in a VM and runs the checks of all features in it: test.sh TAG
# Needs KVM and qemu-system-x86_64. Uses its own minikube and home, so other clusters are not touched.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
tag=${1:?Usage: test.sh TAG}
out=$(dirname "$here")/target/iso
iso=$(ls "$out/minikube-$tag"-mkctl.*-amd64.iso)
home=$(mktemp -d /tmp/mkctl-iso.XXXX) # QEMU needs a short path for its socket.
export MINIKUBE_HOME=$home KUBECONFIG=$home/kubeconfig MINIKUBE_IN_STYLE=false

minikube=$out/minikube-linux-amd64-$tag
url=https://github.com/kubernetes/minikube/releases/download/$tag/minikube-linux-amd64
[ -x "$minikube" ] || {
    curl -sSfL "$url" -o "$minikube.part"
    echo "$(curl -sSfL "$url.sha256")  $minikube.part" | sha256sum --check --quiet
    chmod +x "$minikube.part"
    mv "$minikube.part" "$minikube"
}

# Only has to exist: the image starts through the BIOS. Its usual place differs between systems.
# shellcheck disable=SC2012 # No odd names there.
firmware=$(ls /usr/share/OVMF/OVMF_CODE*.fd /usr/share/qemu/OVMF*.fd 2> /dev/null | head -n 1)

trap '"$minikube" delete --profile mkctl-iso-test; rm -rf "${home:?}"' EXIT
"$minikube" start --profile mkctl-iso-test --driver qemu2 --no-kubernetes --memory 3000 --cpus 2 --disk-size 5g \
    --qemu-firmware-path "$firmware" --iso-url "file://$iso"
# Encoded, because the command goes through two shells on its way.
checks=$({ echo 'set -ex'; cat "$here"/features/*/check; echo 'set +x; echo all checks passed'; } | base64 -w 0)
"$minikube" ssh --profile mkctl-iso-test -- "echo $checks | base64 -d | sudo bash 2>&1" | tee "$home/log"
grep -q 'all checks passed' "$home/log"
