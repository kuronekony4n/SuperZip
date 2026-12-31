#!/usr/bin/env bash
# Builds the Linux packages into dist/:
#   packaging/linux/build.sh [deb] [rpm] [appimage]     (default: deb appimage)
# The result needs a glibc at least as new as the build machine's, so build
# releases on the oldest distribution you want to support.
set -euo pipefail
umask 022

root="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$root"
targets=("$@")
[ ${#targets[@]} -gt 0 ] || targets=(deb appimage)

version="$(sed -n 's/^version *= *"\(.*\)"/\1/p' Cargo.toml | head -1)"
machine="$(uname -m)"
case "$machine" in
    x86_64) deb_arch=amd64 ;;
    aarch64) deb_arch=arm64 ;;
    *) echo "unsupported architecture: $machine" >&2; exit 1 ;;
esac
target_dir="${CARGO_TARGET_DIR:-$root/target}"
work="$target_dir/packaging"
stage="$work/stage"
dist="$root/dist"

cargo build --release --locked --bin superzip --bin sz

rm -rf "$work"
mkdir -p "$stage" "$dist"
# `sz` belongs to lrzsz on most distributions, hence superzip-cli.
install -Dm755 "$target_dir/release/superzip" "$stage/usr/bin/superzip"
install -Dm755 "$target_dir/release/sz" "$stage/usr/bin/superzip-cli"
strip "$stage/usr/bin/superzip" "$stage/usr/bin/superzip-cli"
install -Dm644 packaging/linux/superzip.desktop "$stage/usr/share/applications/superzip.desktop"
install -Dm644 LICENSE "$stage/usr/share/licenses/superzip/LICENSE"
cargo run --release --locked --example export_icons -- "$stage/usr/share/icons/hicolor"

build_deb() {
    local pkg="$work/deb" glibc size
    cp -a "$stage" "$pkg"
    # The newest glibc symbol either program uses.
    glibc="$(objdump -T "$pkg"/usr/bin/superzip* | grep -o 'GLIBC_[0-9.]*' | sed 's/GLIBC_//' | sort -V | tail -1)"
    size="$(du -sk "$pkg/usr" | cut -f1)"
    mkdir -p "$pkg/DEBIAN" "$pkg/usr/share/doc/superzip"
    install -m644 LICENSE "$pkg/usr/share/doc/superzip/copyright"
    cat > "$pkg/DEBIAN/control" <<CONTROL
Package: superzip
Version: $version
Architecture: $deb_arch
Maintainer: kuronekony4n <https://github.com/kuronekony4n>
Installed-Size: $size
Depends: libc6 (>= $glibc), libstdc++6, libgcc-s1, libasound2t64 | libasound2, libx11-6, libxcursor1, libxi6, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libwayland-egl1, libegl1, libgl1, xdg-utils
Recommends: fonts-noto-cjk, fonts-dejavu-core, xdg-desktop-portal
Section: utils
Priority: optional
Homepage: https://github.com/kuronekony4n/SuperZip
Description: Fast all-in-one archive manager
 Opens ZIP, 7z, RAR, TAR and many other archive formats, and creates ZIP,
 7z, TAR and LZH archives, from a window or the command line.
CONTROL
    dpkg-deb --root-owner-group --build "$pkg" "$dist/superzip_${version}_${deb_arch}.deb"
}

build_rpm() {
    command -v rpmbuild >/dev/null || { echo "rpmbuild not found (install rpm-build)" >&2; exit 1; }
    rpmbuild -bb packaging/linux/superzip.spec \
        --define "_topdir $work/rpm" --define "version $version" --define "stage $stage"
    cp "$work"/rpm/RPMS/*/*.rpm "$dist/"
}

build_appimage() {
    local app="$work/SuperZip.AppDir" tool
    cp -a "$stage" "$app"
    install -m755 packaging/linux/AppRun "$app/AppRun"
    cp "$app/usr/share/applications/superzip.desktop" "$app/"
    cp "$app/usr/share/icons/hicolor/256x256/apps/superzip.png" "$app/"
    ln -s superzip.png "$app/.DirIcon"
    tool="$(command -v appimagetool || true)"
    if [ -z "$tool" ]; then
        tool="$target_dir/appimagetool-$machine.AppImage"
        [ -x "$tool" ] || {
            curl -fL -o "$tool" "https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-$machine.AppImage"
            chmod +x "$tool"
        }
    fi
    # EXTRACT_AND_RUN lets the tool work without FUSE (containers, CI).
    ARCH="$machine" APPIMAGE_EXTRACT_AND_RUN=1 "$tool" --no-appstream "$app" "$dist/SuperZip-$version-$machine.AppImage"
}

for t in "${targets[@]}"; do
    case "$t" in
        deb) build_deb ;;
        rpm) build_rpm ;;
        appimage) build_appimage ;;
        *) echo "unknown package type: $t (deb, rpm, appimage)" >&2; exit 1 ;;
    esac
done
