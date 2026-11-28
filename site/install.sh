#!/bin/sh
# Installs the latest prebuilt livemix into ${LIVEMIX_INSTALL_DIR:-$HOME/.local/bin}.
#
#   curl -fsSL https://udoprog.github.io/livemix/install.sh | sh
#
# LIVEMIX_VERSION pins a release (its tag, e.g. 2026-11-28) instead of the latest.
# Only Linux on x86_64 is supported by this script. Windows users download the
# zip from the releases page.

set -eu

repo="udoprog/livemix"
releases="https://github.com/$repo/releases"
api="https://api.github.com/repos/$repo/releases"

say() {
    printf '%s\n' "livemix-install: $*"
}

die() {
    printf '%s\n' "livemix-install: error: $*" >&2
    exit 1
}

# Prints the <arch>-<os> pair for this machine, or fails.
detect_platform() {
    os=$(uname -s)
    machine=$(uname -m)

    case "$os" in
    Linux) os=linux ;;
    MINGW* | MSYS* | CYGWIN*) die "this script does not support Windows; use the zip from $releases" ;;
    *) die "no prebuilt livemix for $machine-$os; see $releases" ;;
    esac

    case "$machine" in
    x86_64 | amd64) arch=x86_64 ;;
    *) die "no prebuilt livemix for $machine-$os; see $releases" ;;
    esac

    printf '%s\n' "$arch-$os"
}

# Reads a URL to stdout, or to the file given as the second argument.
fetch() {
    if command -v curl >/dev/null 2>&1; then
        if [ $# -gt 1 ]; then
            curl -fsSL -o "$2" "$1"
        else
            curl -fsSL "$1"
        fi
    elif command -v wget >/dev/null 2>&1; then
        if [ $# -gt 1 ]; then
            wget -q -O "$2" "$1"
        else
            wget -q -O - "$1"
        fi
    else
        die "need curl or wget"
    fi
}

# Picks the download URL ending in -<platform>.tar.gz from release JSON on stdin.
pick_asset() {
    grep -o '"browser_download_url": *"[^"]*"' |
        sed 's/^[^:]*: *"//; s/"$//' |
        grep -e "-$1\\.tar\\.gz\$" |
        head -n 1
}

# main
command -v tar >/dev/null 2>&1 || die "need tar"

platform=$(detect_platform)
dir=${LIVEMIX_INSTALL_DIR:-$HOME/.local/bin}

if [ -n "${LIVEMIX_VERSION:-}" ]; then
    release_url="$api/tags/$LIVEMIX_VERSION"
else
    release_url="$api/latest"
fi

say "looking up release ${LIVEMIX_VERSION:-latest}"
release=$(fetch "$release_url") || die "could not read $release_url"
url=$(printf '%s\n' "$release" | pick_asset "$platform") || true
[ -n "$url" ] || die "no prebuilt livemix for $platform in release ${LIVEMIX_VERSION:-latest}; see $releases"

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT INT TERM

say "downloading $url"
fetch "$url" "$tmp/livemix.tar.gz" || die "download failed"
tar -xzf "$tmp/livemix.tar.gz" -C "$tmp" livemix || die "archive has no livemix binary"

mkdir -p "$dir"
mv "$tmp/livemix" "$dir/livemix"
chmod +x "$dir/livemix"
say "installed $dir/livemix"

case ":$PATH:" in
*":$dir:"*) ;;
*) say "warning: $dir is not on your PATH; add it to your shell profile" ;;
esac
