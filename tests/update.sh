#!/bin/sh
# Offline end-to-end tests of the real CLI and embedded updater. No network and
# no installed user binary are touched. Pass the built binary as argument one.
set -eu
binary=${1:-./target/release/mamo}
binary=$(cd "$(dirname "$binary")" && pwd)/$(basename "$binary")
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/tools" "$tmp/fixtures" "$tmp/package" "$tmp/install space"
printf '#!/bin/sh\nprintf "updated fixture\\n"\n' > "$tmp/package/mamo"
chmod +x "$tmp/package/mamo"
case "$(uname -s)" in Linux) os=unknown-linux-musl ;; Darwin) os=apple-darwin ;; *) exit 1 ;; esac
case "$(uname -m)" in x86_64|amd64) arch=x86_64 ;; arm64|aarch64) arch=aarch64 ;; *) exit 1 ;; esac
asset="mamo-v9.8.7-$arch-$os.tar.gz"
tar -czf "$tmp/fixtures/$asset" -C "$tmp/package" mamo
hash() {
    if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | awk '{print $1}';
    else shasum -a 256 "$1" | awk '{print $1}'; fi
}
printf '%s  %s\n' "$(hash "$tmp/fixtures/$asset")" "$asset" > "$tmp/fixtures/SHA256SUMS"
cat > "$tmp/tools/curl" <<'MOCK'
#!/bin/sh
set -eu
[ "${TEST_FAIL_NETWORK:-0}" != 1 ] || { echo 'Network unavailable' >&2; exit 22; }
output=''
url=''
while [ "$#" -gt 0 ]; do
    case "$1" in
        --output) output=$2; shift 2 ;;
        --proto|--proto-redir|--retry|--connect-timeout|--max-time|--write-out) shift 2 ;;
        --tlsv1.2|--fail|--silent|--show-error|--location) shift ;;
        *) url=$1; shift ;;
    esac
done
case "$url" in
    https://github.com/0xdavid7/mamo/releases/latest)
        printf 'https://github.com/0xdavid7/mamo/releases/tag/%s' "${TEST_LATEST_TAG:-v9.8.7}" ;;
    https://github.com/0xdavid7/mamo/releases/download/v9.8.7/*)
        file=${url##*/}
        if [ "$file" = SHA256SUMS ] && [ "${TEST_CORRUPT:-0}" = 1 ]; then
            printf '%064d  %s\n' 0 "$TEST_ASSET" > "$output"
        elif [ "$file" = SHA256SUMS ] && [ "${TEST_MISSING_CHECKSUM:-0}" = 1 ]; then
            : > "$output"
        else cp "$TEST_FIXTURES/$file" "$output"; fi ;;
    *) printf 'Unexpected URL: %s\n' "$url" >&2; exit 1 ;;
esac
MOCK
cat > "$tmp/tools/mv" <<'MOCK'
#!/bin/sh
[ "${TEST_FAIL_RENAME:-0}" != 1 ] || { echo 'Simulated rename permission failure' >&2; exit 1; }
exec /bin/mv "$@"
MOCK
chmod +x "$tmp/tools/"*
export PATH="$tmp/tools:$PATH" TEST_FIXTURES="$tmp/fixtures" TEST_ASSET="$asset"
installed="$tmp/install space/mamo"
cp "$binary" "$installed"
original=$(hash "$installed")
version=$("$installed" --version | awk '{print $2}')
# Noninteractive command must bypass dashboard TTY checks; equal/older versions
# must not download or replace the executable.
TEST_LATEST_TAG="v$version" "$installed" update > "$tmp/log" 2>&1
grep -q 'up to date' "$tmp/log"
[ "$(hash "$installed")" = "$original" ]
TEST_LATEST_TAG=v0.0.1 "$installed" update > "$tmp/log" 2>&1
[ "$(hash "$installed")" = "$original" ]

for failure in TEST_FAIL_NETWORK TEST_CORRUPT TEST_MISSING_CHECKSUM TEST_FAIL_RENAME; do
    if env "$failure=1" "$installed" update > "$tmp/log" 2>&1; then
        printf 'Updater incorrectly accepted %s\n' "$failure" >&2; exit 1
    fi
    [ "$(hash "$installed")" = "$original" ]
    [ -z "$(find "$tmp/install space" -name '.mamo.*' -print)" ]
done
# Exact same binary must handle paths with spaces, follow symlinks to its actual
# install, and ignore inherited installer overrides (including repository).
ln -s "$installed" "$tmp/mamo-link"
MAMO_REPO=untrusted/repo VERSION=v1.0.0 INSTALL_DIR="$tmp/wrong" "$tmp/mamo-link" update > "$tmp/log" 2>&1
[ "$("$installed")" = 'updated fixture' ]
[ ! -e "$tmp/wrong" ]
[ -L "$tmp/mamo-link" ]
grep -q 'Update complete' "$tmp/log"
# Real CLI syntax stays backwards compatible; dashboard flags cannot combine
# with a mutating update action and help does not contact the network.
"$binary" update --help > "$tmp/log"
grep -q 'Update this installation' "$tmp/log"
if "$binary" --json update > "$tmp/log" 2>&1; then
    printf 'Dashboard flag/update combination incorrectly accepted\n' >&2; exit 1
fi
printf 'Updater tests passed (no TTY, same/older versions, network/checksum/missing-manifest/rename failures preserve binary, custom path, symlink, trusted overrides, help and CLI conflicts).\n'
