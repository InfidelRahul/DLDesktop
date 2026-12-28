# SPDX-License-Identifier: MIT OR Apache-2.0
# Secondary distribution baseline (pending openSUSE CI validation).
Name:           dldesktop
Version:        0.2.0
Release:        0
Summary:        DLDesktop (dl) touch-first Linux desktop environment
License:        MIT OR Apache-2.0
URL:            https://github.com/InfidelRahul/DLDesktop
BuildRequires:  cargo rustc gcc pkgconfig libxkbcommon-devel
Requires:       pipewire dbus-1 inter-fonts jetbrains-mono-fonts
Recommends:     xwayland

%description
Independent, touch-first, Wayland-native Linux desktop environment built in Rust.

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
