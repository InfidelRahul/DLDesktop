# SPDX-License-Identifier: MIT OR Apache-2.0
# Secondary distribution baseline (pending Fedora CI validation).
Name:           dldesktop
Version:        0.2.0
Release:        1%{?dist}
Summary:        DLDesktop (dl) touch-first Linux desktop environment
License:        MIT OR Apache-2.0
URL:            https://github.com/InfidelRahul/DLDesktop

BuildRequires:  cargo rustc gcc libxkbcommon-devel pkgconfig
Requires:       rsms-inter-fonts jetbrains-mono-fonts pipewire dbus-daemon
Recommends:     xorg-x11-server-Xwayland

%description
Independent, touch-first, Wayland-native Linux desktop environment built in Rust
using the Horizon Glass design language and DLKit application toolkit.

%build
cargo build --release -p dl-session -p dl-files -p dl-terminal -p dl-settings -p dl-monitor -p dl-about

%install
for b in dl-session dl-files dl-terminal dl-settings dl-monitor dl-about; do
  install -Dm755 target/release/$b %{buildroot}%{_bindir}/$b
done
install -Dm644 packaging/linux/session/dl.desktop %{buildroot}%{_datadir}/wayland-sessions/dl.desktop
install -Dm644 packaging/linux/applications/*.desktop -t %{buildroot}%{_datadir}/applications/

%files
%license LICENSE-MIT LICENSE-APACHE
%{_bindir}/dl-*
%{_datadir}/wayland-sessions/dl.desktop
%{_datadir}/applications/org.dl.*.desktop
