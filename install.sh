#!/bin/sh
# Install an official prebuilt release. No compiler, Python, sudo or daemon needed.
set -eu

REPO=${MAMO_REPO:-0xdavid7/mamo}
INSTALL_DIR=${INSTALL_DIR:-"$HOME/.local/bin"}
VERSION=${VERSION:-latest}

fail() { printf 'Error: %s\n' "$*" >&2; exit 1; }
for tool in curl tar uname mktemp awk; do
    command -v "$tool" >/dev/null 2>&1 || fail "Required command not found: $tool"
done
case "$REPO" in
    *[!a-zA-Z0-9_./-]*|/*|*/|*/*/*|*..*) fail "Invalid MAMO_REPO" ;;
esac
case "$REPO" in */*) ;; *) fail 'Repository must be owner/name' ;; esac

case "$(uname -s)" in
    Linux) os=unknown-linux-musl ;;
    Darwin) os=apple-darwin ;;
    *) fail 'Only Linux and macOS are supported' ;;
esac
case "$(uname -m)" in
    x86_64|amd64) arch=x86_64 ;;
    arm64|aarch64) arch=aarch64 ;;
    *) fail 'Only x86-64 and ARM64 are supported' ;;
esac

fetch() { curl --proto '=https' --proto-redir '=https' --tlsv1.2 --fail --silent --show-error --location --retry 3 --connect-timeout 15 --max-time 180 "$@"; }
if [ "$VERSION" = latest ]; then
    resolved=$(fetch --output /dev/null --write-out '%{url_effective}' "https://github.com/$REPO/releases/latest") ||
        fail "Cannot find the latest release for $REPO. Check https://github.com/$REPO/releases"
    case "$resolved" in
        "https://github.com/$REPO/releases/tag/"*) VERSION=${resolved##*/} ;;
        *) fail "No published release is available for $REPO yet. Wait for the Release workflow to finish: https://github.com/$REPO/actions/workflows/release.yml" ;;
    esac
fi
case "$VERSION" in v*) ;; *) VERSION="v$VERSION" ;; esac
case "$VERSION" in
    v[0-9]*) ;;
    *) fail 'Version must be a release tag such as v0.2.0' ;;
esac
case "$VERSION" in *[!a-zA-Z0-9.+-]*) fail 'Invalid release version' ;; esac

asset="mamo-$VERSION-$arch-$os.tar.gz"
base="https://github.com/$REPO/releases/download/$VERSION"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
printf 'Downloading %s from %s…\n' "$VERSION" "$REPO"
fetch --output "$tmp/$asset" "$base/$asset"
fetch --output "$tmp/SHA256SUMS" "$base/SHA256SUMS"
expected=$(awk -v name="$asset" '$2 == name { print $1 }' "$tmp/SHA256SUMS")
[ "${#expected}" -eq 64 ] || fail 'Missing or ambiguous SHA-256 checksum'
case "$expected" in *[!0-9a-fA-F]*) fail 'Invalid SHA-256 checksum' ;; esac
if command -v sha256sum >/dev/null 2>&1; then
    actual=$(sha256sum "$tmp/$asset" | awk '{print $1}')
elif command -v shasum >/dev/null 2>&1; then
    actual=$(shasum -a 256 "$tmp/$asset" | awk '{print $1}')
else
    fail 'Install sha256sum or shasum to verify downloads'
fi
[ "$actual" = "$expected" ] || fail 'Checksum mismatch; refusing to install'
# Only extract the executable, not arbitrary files from the archive.
tar -xzf "$tmp/$asset" -C "$tmp" mamo
[ -f "$tmp/mamo" ] && [ ! -L "$tmp/mamo" ] || fail 'Archive does not contain a regular executable'
mkdir -p "$INSTALL_DIR"
# Stage in the destination filesystem and rename atomically over any old binary.
staged=$(mktemp "$INSTALL_DIR/.mamo.XXXXXX")
trap 'rm -rf "$tmp"; rm -f "$staged"' EXIT
cp "$tmp/mamo" "$staged"
chmod 755 "$staged"
mv -f "$staged" "$INSTALL_DIR/mamo"
printf 'Installed %s to %s/mamo\n' "$VERSION" "$INSTALL_DIR"
case ":${PATH:-}:" in
    *":$INSTALL_DIR:"*) printf 'Run: mamo\n' ;;
    *) printf 'Run: %s/mamo\nAdd %s to your PATH for future sessions.\n' "$INSTALL_DIR" "$INSTALL_DIR" ;;
esac
