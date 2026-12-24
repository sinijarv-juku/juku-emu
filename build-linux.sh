#!/bin/bash
# Builds the Linux app (spec §13) into target/linux, a tree to be laid over
# /usr or ~/.local: bin/juku, and in share/ its desktop entry, icon, file
# types and thumbnailer.
#
#   ./build-linux.sh          release build tuned for this computer's CPU
#   ./build-linux.sh debug    unoptimized build with debug info
#   ./build-linux.sh dist     release build for other computers of the same
#                             processor type, packed as
#                             target/Juku-<version>-linux-<x64|arm64>.tar.gz
#                             and, where dpkg-deb is, a .deb
#
# Needs nightly Rust with rust-src, and the packages that docs/Development.md
# names. A dist build runs on systems whose libraries are as new as this
# one's, so releases are built on the oldest one supported.

set -euo pipefail
cd "$(dirname "$0")"

APP_ID=io.github.sinijarv-juku.juku-emu
RESOURCES=frontends/linux/resources
OUT=target/linux
MODE=${1:-}
PROFILE=(--release)
PROFILE_DIR=release
export RUSTFLAGS="-Zlocation-detail=none -Zfmt-debug=none"

case $MODE in
    "") RUSTFLAGS+=" -Ctarget-cpu=native" ;;
    dist) ;;
    debug)
        PROFILE=()
        PROFILE_DIR=debug
        RUSTFLAGS="-Zlocation-detail=none"
    ;;
    *)
        echo "usage: build-linux.sh [debug|dist]" >&2
        exit 2
    ;;
esac

# The processor, in the names of Rust, the downloads and Debian.
MACHINE=$(uname -m)
case $MACHINE in
    x86_64) ARCH=x64 DEB_ARCH=amd64 ;;
    aarch64) ARCH=arm64 DEB_ARCH=arm64 ;;
    *)
        echo "build-linux.sh: $MACHINE is not a processor Juku is built for: x86_64 or aarch64" >&2
        exit 1
    ;;
esac

VERSION=$(<VERSION)
if [[ ! $VERSION =~ ^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-dev)?$ ]]; then
    echo "VERSION: $VERSION is not MAJOR.MINOR.PATCH, or that and -dev" >&2
    exit 1
fi

# Line tables for reading crash dumps go into a file of their own.
export CARGO_PROFILE_RELEASE_DEBUG=line-tables-only
TARGET=$MACHINE-unknown-linux-gnu
cargo build --locked -p juku-linux --target "$TARGET" -Z build-std=std "${PROFILE[@]}"

BUILT=${CARGO_TARGET_DIR:-target/cargo}/$TARGET/$PROFILE_DIR/juku
SHARE=$OUT/share
rm -rf "$OUT"
mkdir -p "$OUT/bin" "$SHARE"/{applications,mime/packages,thumbnailers,icons/hicolor/scalable/apps}

if [ "$MODE" = debug ]; then
    cp "$BUILT" "$OUT/bin/juku"
else
    objcopy --only-keep-debug "$BUILT" target/juku-linux-"$ARCH".debug
    strip -o "$OUT/bin/juku" "$BUILT"
fi

install -m 644 $RESOURCES/$APP_ID.desktop "$SHARE/applications/"
install -m 644 $RESOURCES/$APP_ID.xml "$SHARE/mime/packages/"
install -m 644 $RESOURCES/$APP_ID.thumbnailer "$SHARE/thumbnailers/"

# The icon is the Mac's (Juku.icon): its gradient and two layers, in a
# rounded square a little inside the edges, as on Windows.
{
    echo '<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024">'
    echo '<defs><linearGradient id="case" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#1f1f1f"/><stop offset="1" stop-color="#0f0f0f"/></linearGradient></defs>'
    echo '<g transform="translate(32 32) scale(0.9375)"><rect width="1024" height="1024" rx="205" fill="url(#case)"/>'
    grep -hv '^</*svg' frontends/macos/resources/Juku.icon/Assets/{led,label}.svg
    echo '</g></svg>'
} > "$SHARE/icons/hicolor/scalable/apps/$APP_ID.svg"

echo "Built $OUT/bin/juku"
[ "$MODE" = dist ] || exit 0

# What the packages hold besides: the licenses and where the ROMs are from.
DOC=$SHARE/doc/juku-emu
mkdir -p "$DOC"
install -m 644 LICENSE "$DOC/copyright"
install -m 644 resources/roms/README.md "$DOC/ROMs.md"
install -m 644 core/src/keyboard/Sofia-Sans-OFL.txt "$DOC/"

NAME=Juku-$VERSION-linux-$ARCH
tar -C $OUT --owner=0 --group=0 --numeric-owner --mode=u=rwX,go=rX -czf "target/$NAME.tar.gz" bin share
echo "Packed target/$NAME.tar.gz"

if ! command -v dpkg-deb > /dev/null || ! command -v dpkg-shlibdeps > /dev/null; then
    echo "dpkg-deb or dpkg-shlibdeps is not installed: no .deb" >&2
    exit 0
fi

# Made in a folder of its own, since a shared folder may not keep the
# permissions that dpkg-deb asks for.
STAGE=$(mktemp -d)
trap 'rm -rf "$STAGE"' EXIT
mkdir -p "$STAGE/debian" "$STAGE/deb/DEBIAN" "$STAGE/deb/usr"
tar -C "$STAGE/deb/usr" -xzf "target/$NAME.tar.gz"
chmod -R u=rwX,go=rX "$STAGE/deb"

# The libraries it needs, by what the executable links; -dev sorts before
# the release as ~dev.
touch "$STAGE/debian/control"
DEPENDS=$(cd "$STAGE" && dpkg-shlibdeps -O deb/usr/bin/juku 2> /dev/null | sed -n 's/^shlibs:Depends=//p')
[ -n "$DEPENDS" ] || { echo "dpkg-shlibdeps found no libraries" >&2; exit 1; }
cat > "$STAGE/deb/DEBIAN/control" <<END
Package: juku-emu
Version: ${VERSION/-/\~}
Architecture: $DEB_ARCH
Maintainer: sinijarv-juku <https://github.com/sinijarv-juku/juku-emu>
Installed-Size: $(du -sk "$STAGE/deb/usr" | cut -f1)
Depends: $DEPENDS
Section: otherosfs
Priority: optional
Homepage: https://github.com/sinijarv-juku/juku-emu
Description: emulator of the Juku E5101/E5104 school computer
 The Juku is an Estonian school computer of the late 1980s, with an Intel
 8080 class CPU, RomBios in ROM and EKDOS, a CP/M compatible system, on
 floppies. The emulator has its monitor, floppy drives, mouse and printer,
 snapshots, and a debug server for VS Code.
END
dpkg-deb --root-owner-group --build "$STAGE/deb" "target/$NAME.deb" > /dev/null
echo "Packed target/$NAME.deb"
