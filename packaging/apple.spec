# Apple: a music player in the way of iTunes (of the Intel Macs) and
# Rhythmbox, drawn by casement.
#
# Built by packaging/build-rpm.sh, which fills in @VERSION@ and makes the
# source tarball: Apple and casement (the library it is drawn with) side by
# side, every crate vendored, so the build needs no network (mock works).

# Rust builds carry no debuginfo package here.
%global debug_package %{nil}

Name:           apple
Version:        @VERSION@
Release:        1%{?dist}
Summary:        Music player in the way of iTunes and Rhythmbox

# Apple and casement are MIT; the crates vendored in the source carry their
# own licenses, listed in LICENSE.dependencies. The icon is Microsoft's
# Fluent Emoji red apple (MIT).
License:        MIT
Source0:        %{name}-%{version}.tar.gz

BuildRequires:  cargo >= 1.88
BuildRequires:  rust >= 1.88
BuildRequires:  gcc
BuildRequires:  alsa-lib-devel
BuildRequires:  desktop-file-utils

# Loaded at run time (dlopen), so not found by rpm on its own: fonts through
# fontconfig, the window through Wayland and xkbcommon, drawing through Vulkan.
Requires:       fontconfig
Requires:       liberation-sans-fonts
Requires:       liberation-mono-fonts
Requires:       libxkbcommon
Requires:       libwayland-client
Requires:       vulkan-loader
Requires:       hicolor-icon-theme
Recommends:     mesa-vulkan-drivers
# For X11 sessions.
Recommends:     libX11
Recommends:     libXcursor
Recommends:     libXi
Recommends:     libXrandr

%description
Apple plays and organizes a music library in the way of iTunes (of the
Intel Macs) and Rhythmbox: the library in columns (artists, their albums,
their songs), the songs up next beside them, playlists, a search, gapless
playback, a visualizer in the way of cava with Nyan Cat running beside it,
a party mode showing the album art large, and media keys (MPRIS).

%prep
%autosetup -n %{name}-%{version}

%build
cd apple
cargo build --release --frozen --offline

%install
install -Dpm 0755 apple/target/release/apple %{buildroot}%{_bindir}/apple
desktop-file-install --dir=%{buildroot}%{_datadir}/applications apple/packaging/apple.desktop
for icon in apple/packaging/icons/hicolor/*/apps/apple.png; do
    size=$(basename "$(dirname "$(dirname "$icon")")")
    install -Dpm 0644 "$icon" %{buildroot}%{_datadir}/icons/hicolor/$size/apps/apple.png
done

%check
desktop-file-validate %{buildroot}%{_datadir}/applications/apple.desktop

%files
%license apple/LICENSE apple/LICENSE.dependencies apple/packaging/icons/LICENSE-fluentui-emoji
%{_bindir}/apple
%{_datadir}/applications/apple.desktop
%{_datadir}/icons/hicolor/*/apps/apple.png

%changelog
* Sun Dec 13 2026 Gabriel de Brito <me@gboncoffee.dev.br> - 0.1.0-1
- First package: library in columns, up next, playlists, visualizer, party mode, MPRIS
