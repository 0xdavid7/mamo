#!/bin/sh
# Offline installer integration tests. All downloads and platform detection are mocked.
set -eu
root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/bin" "$tmp/fixtures" "$tmp/package"
printf '#!/bin/sh\nprintf "test binary\\n"\n' > "$tmp/package/mamo"
chmod +x "$tmp/package/mamo"
for target in x86_64-unknown-linux-musl aarch64-unknown-linux-musl x86_64-apple-darwin aarch64-apple-darwin; do
    asset="mamo-v9.8.7-$target.tar.gz"
    tar -czf "$tmp/fixtures/$asset" -C "$tmp/package" mamo
    if command -v sha256sum >/dev/null 2>&1; then
        hash=$(sha256sum "$tmp/fixtures/$asset" | awk '{print $1}')
    else
        hash=$(shasum -a 256 "$tmp/fixtures/$asset" | awk '{print $1}')
    fi
    printf '%s  %s\n' "$hash" "$asset" >> "$tmp/fixtures/SHA256SUMS"
done
cat > "$tmp/bin/uname" <<'MOCK'
#!/bin/sh
case "$1" in -s) printf '%s\n' "${TEST_OS:-Linux}" ;; -m) printf '%s\n' "${TEST_ARCH:-x86_64}" ;; esac
MOCK
cat > "$tmp/bin/curl" <<'MOCK'
#!/bin/sh
set -eu
output=''
url=''
while [ "$#" -gt 0 ]; do
    case "$1" in
        --output) output=$2; shift 2 ;;
        --proto|--proto-redir|--tlsv1.2|--retry|--connect-timeout|--max-time|--write-out)
            if [ "$1" = --tlsv1.2 ]; then shift; else shift 2; fi ;;
        --fail|--silent|--show-error|--location) shift ;;
        *) url=$1; shift ;;
    esac
done
case "$url" in
    */releases/latest)
        if [ "${TEST_NO_RELEASE:-0}" = 1 ]; then
            printf 'https://github.com/test/repo/releases'
        else
            printf 'https://github.com/test/repo/releases/tag/v9.8.7'
        fi ;;
    */releases/download/v9.8.7/*)
        asset=${url##*/}
        if [ "$asset" = SHA256SUMS ] && [ "${TEST_CORRUPT:-0}" = 1 ]; then
            sed 's/^[a-f0-9]*/0000000000000000000000000000000000000000000000000000000000000000/' "$TEST_FIXTURES/$asset" > "$output"
        else
            cp "$TEST_FIXTURES/$asset" "$output"
        fi ;;
    *) printf 'Unexpected URL: %s\n' "$url" >&2; exit 1 ;;
esac
MOCK
chmod +x "$tmp/bin/"*
export PATH="$tmp/bin:$PATH" TEST_FIXTURES="$tmp/fixtures"
export INSTALL_DIR="$tmp/install space" MAMO_REPO=test/repo
sh "$root/install.sh" > /dev/null
[ "$("$INSTALL_DIR/mamo")" = 'test binary' ]
# Pinned versions and the other platform/architecture branches.
TEST_OS=Darwin TEST_ARCH=arm64 VERSION=9.8.7 sh "$root/install.sh" > /dev/null
TEST_OS=Darwin TEST_ARCH=x86_64 VERSION=v9.8.7 sh "$root/install.sh" > /dev/null
TEST_OS=Linux TEST_ARCH=aarch64 VERSION=v9.8.7 sh "$root/install.sh" > /dev/null
if TEST_CORRUPT=1 sh "$root/install.sh" > "$tmp/log" 2>&1; then
    printf 'Corrupt download was incorrectly accepted\n' >&2; exit 1
fi
grep -q 'Checksum mismatch' "$tmp/log"
[ "$("$INSTALL_DIR/mamo")" = 'test binary' ]
if TEST_OS=Windows sh "$root/install.sh" > "$tmp/log" 2>&1; then
    printf 'Unsupported OS was incorrectly accepted\n' >&2; exit 1
fi
if TEST_NO_RELEASE=1 sh "$root/install.sh" > "$tmp/log" 2>&1; then
    printf 'Missing release was incorrectly accepted\n' >&2; exit 1
fi
grep -q 'No published release is available' "$tmp/log"
if VERSION=../../bad sh "$root/install.sh" > "$tmp/log" 2>&1; then
    printf 'Invalid version was incorrectly accepted\n' >&2; exit 1
fi
printf 'Installer tests passed (four targets, latest/pinned versions, spaces, checksum rejection, missing release, OS/version validation).\n'
