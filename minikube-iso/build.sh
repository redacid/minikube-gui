#!/usr/bin/env bash
# Builds the VM image of a minikube version with our features: build.sh TAG
# Needs Docker, git, about 30 GB of disk and one to several hours.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
tag=${1:?Usage: build.sh TAG}
revision=$(awk -v tag="$tag" '$1 == tag { print $2 }' "$here/versions")
[ -n "$revision" ] || { echo "$tag is not in minikube-iso/versions"; exit 1; }

out=$(dirname "$here")/target/iso
src=$out/$tag
name=minikube-$tag-mkctl.$revision-amd64.iso
external=$src/deploy/iso/minikube-iso
buildroot=out/buildroot/output-x86_64
features=$here/features

# Lines of the feature files with this name, without comments.
lines() { cat "$features"/*/"$1" | grep -v '^#'; }

# Fails if a wanted option did not make it into the configuration: Kconfig drops unknown ones silently.
require() {
    local lost
    lost=$(lines "$1" | grep -vxFf "$src/$2" || true)
    [ -z "$lost" ] || { printf 'Not in the %s configuration of %s:\n%s\n' "$1" "$tag" "$lost"; exit 1; }
}

in_builder() {
    docker run --rm --user "$(id -u):$(id -g)" --env HOME=/tmp --env PWD=/mnt --env IN_DOCKER=1 --env BR2_DL_DIR=/var/cache/buildroot/dl \
        --volume "$src:/mnt" --workdir /mnt --volume "$out/cache:/var/cache/buildroot" "minikube-iso-builder:$tag" "$@"
}

# Buildroot does not rebuild a package when only its options change, so other features need a new start.
inputs=$(cat "$here/build.sh" "$features"/*/* | sha256sum)
if [ "$(cat "$src/out/mkctl-inputs" 2> /dev/null)" != "$inputs" ]; then
    rm -rf "${src:?}"
    mkdir -p "$out"
    git -c advice.detachedHead=false clone --quiet --depth 1 --branch "$tag" https://github.com/kubernetes/minikube "$src"

    config=$external/configs/minikube_x86_64_defconfig
    mkdir "$external/mkctl"
    lines kernel > "$external/mkctl/kernel"
    {
        lines packages
        # shellcheck disable=SC2016 # Expanded by Buildroot.
        echo 'BR2_LINUX_KERNEL_CONFIG_FRAGMENT_FILES="$(BR2_EXTERNAL_MINIKUBE_PATH)/mkctl/kernel"'
    } >> "$config"
    sed -i -E "s/^( *append .*)/\1 $(lines cmdline | tr '\n' ' ')/" "$external/board/minikube/x86_64/isolinux.cfg"
    mkdir -p "$src/out"
    echo "$inputs" > "$src/out/mkctl-inputs"
fi

mkdir -p "$out/cache/dl" "$out/cache/ccache" "$out/cache/go"
docker build --quiet --tag "minikube-iso-builder:$tag" "$external" > /dev/null
go=$(sed -n 's/^GO_VERSION ?= //p' "$src/Makefile")
# Part of the image, but the builder has no Go.
docker run --rm --user "$(id -u):$(id -g)" --env HOME=/tmp --env GOCACHE=/go-cache --env GOFLAGS=-buildvcs=false \
    --volume "$src:/mnt" --workdir /mnt --volume "$out/cache/go:/go-cache" "golang:$go" \
    go build -o out/auto-pause-amd64 cmd/auto-pause/auto-pause.go

# The configurations first: a mistake there should not cost hours.
in_builder make iso-prepare-x86_64
require packages $buildroot/.config
in_builder make -C $buildroot GOWORK=off "GO_VERSION=$go" linux-configure
require kernel "$(cd "$src" && echo $buildroot/build/linux-[0-9]*/.config)"

in_builder make minikube-iso-x86_64

content=$(cpio --quiet -t < "$src/$buildroot/images/rootfs.cpio")
for command in $(lines commands); do
    grep -qE "(^|/)s?bin/$command\$" <<< "$content" || { echo "The image has no $command"; exit 1; }
done

mv "$src/out/minikube-amd64.iso" "$out/$name"
cp "$src"/$buildroot/build/linux-[0-9]*/.config "$out/$name.kernel-config"

# The image has GPL programs, so whoever gets it must be able to get their sources and how they were built.
# The compiler of Go is not in the image, and minikube does not keep the checksum of its license up to date.
in_builder make -C $buildroot GOWORK=off "GO_VERSION=$go" HOST_GO_BIN_LICENSE_FILES= legal-info
git -C "$src/out/buildroot" archive --output "$src/$buildroot/legal-info/buildroot.tar.gz" HEAD
tar -cf "$out/$name.sources.tar" -C "$src/$buildroot" --exclude legal-info/host-sources legal-info -C "$src" deploy/iso
(cd "$out" && sha256sum "$name" | cut -d ' ' -f 1 > "$name.sha256")
echo "Built $out/$name"
