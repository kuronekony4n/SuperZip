# Packs the binaries already built by cargo; build.sh passes `version` and
# `stage` (the installed file tree).
Name:           superzip
Version:        %{version}
Release:        1%{?dist}
Summary:        Fast all-in-one archive manager
License:        GPL-3.0-or-later
URL:            https://github.com/kuronekony4n/SuperZip

# Loaded at run time, so rpm's automatic scan does not see them.
Requires:       libX11 libXcursor libXi libxkbcommon libxkbcommon-x11
Requires:       libwayland-client libwayland-egl libglvnd-egl libglvnd-glx
Requires:       xdg-utils
Recommends:     google-noto-sans-cjk-fonts dejavu-sans-fonts xdg-desktop-portal

%global debug_package %{nil}

%description
SuperZip opens ZIP, 7z, RAR, TAR and many other archive formats, and creates
ZIP, 7z, TAR and LZH archives, from a window or the command line.

%install
cp -a "%{stage}/." "%{buildroot}/"

%files
%{_bindir}/superzip
%{_bindir}/superzip-cli
%{_datadir}/applications/superzip.desktop
%{_datadir}/icons/hicolor/*/apps/superzip.png
%license %{_datadir}/licenses/superzip/LICENSE
