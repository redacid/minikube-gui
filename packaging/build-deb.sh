#!/bin/sh
# Usage: build-deb.sh VERSION STAGE WORKDIR OUTDIR
set -eu
umask 022
version=$1 stage=$2 work=$3 out=$4
arch=$(dpkg --print-architecture)

rm -rf "$work"
mkdir -p "$work/debian" "$work/root/DEBIAN" "$out"
cp -r "$stage/usr" "$work/root/"

# Libraries the binary links to; dpkg-shlibdeps insists on a debian/control file.
printf 'Source: mkctl\n\nPackage: mkctl\nArchitecture: any\n' > "$work/debian/control"
linked=$(cd "$work" && dpkg-shlibdeps -O root/usr/bin/mkctl | sed -n 's/^shlibs:Depends=//p')
[ -n "$linked" ] || { echo "dpkg-shlibdeps found no libraries" >&2; exit 1; }

# The window loads its libraries while running, so dpkg-shlibdeps does not see them.
cat > "$work/root/DEBIAN/control" <<EOF
Package: mkctl
Version: $version
Architecture: $arch
Maintainer: Serhii Rudenko
Section: admin
Priority: optional
Installed-Size: $(du -sk "$stage/usr" | cut -f1)
Depends: $linked
Recommends: libgl1, libegl1, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libwayland-egl1, libx11-6, libx11-xcb1, libxcursor1, libxi6, libxrandr2, xdg-desktop-portal, pkexec | policykit-1, sudo
Suggests: libvirt-daemon-system, libvirt-clients, qemu-utils, cloud-guest-utils
Description: Local minikube cluster manager
 Deploys and manages a local minikube cluster: nodes, images, addons,
 host DNS and start settings. Has a window, a text interface and commands.
 .
 Needs minikube and kubectl; "mkctl install" downloads them.
EOF

dpkg-deb --build --root-owner-group "$work/root" "$out/mkctl_${version}_${arch}.deb"
