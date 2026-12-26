# Packs files already built by `make stage`; run it through `make rpm`.
%global debug_package %{nil}
%global __os_install_post %{nil}

Name:       mkctl
Version:    %{app_version}
Release:    1
Summary:    Local minikube cluster manager
License:    MIT

# The window loads these while running, so rpmbuild does not see them.
Recommends: libGL.so.1()(64bit)
Recommends: libEGL.so.1()(64bit)
Recommends: libxkbcommon.so.0()(64bit)
Recommends: libxkbcommon-x11.so.0()(64bit)
Recommends: libwayland-client.so.0()(64bit)
Recommends: libwayland-egl.so.1()(64bit)
Recommends: libX11.so.6()(64bit)
Recommends: libX11-xcb.so.1()(64bit)
Recommends: libXcursor.so.1()(64bit)
Recommends: libXi.so.6()(64bit)
Recommends: libXrandr.so.2()(64bit)
Recommends: xdg-desktop-portal
Recommends: polkit
Recommends: sudo

%description
Deploys and manages a local minikube cluster: nodes, images, addons,
host DNS and start settings. Has a window, a text interface and commands.

Needs minikube and kubectl; "mkctl install" downloads them.

%install
cp -r %{stage}/usr %{buildroot}/

%files
/usr/bin/mkctl
/usr/share/applications/mkctl.desktop
/usr/share/icons/hicolor/scalable/apps/mkctl.svg
/usr/share/icons/hicolor/256x256/apps/mkctl.png
%dir /usr/share/doc/mkctl
%license /usr/share/doc/mkctl/copyright
