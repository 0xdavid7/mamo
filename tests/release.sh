#!/usr/bin/env bash
# Offline integration tests: real disposable Git repositories, mocked Cargo.
# Never accesses GitHub or the project's actual origin/branches/tags.
set -euo pipefail
root=$(CDPATH='' cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)
tmp=$(mktemp -d)
cleanup() {
    status=$?
    if [[ $status -ne 0 && -f "$tmp/output" ]]; then
        printf '\nRelease test failed. Last captured command output:\n' >&2
        cat "$tmp/output" >&2
    fi
    rm -rf "$tmp"
}
trap cleanup EXIT
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
mkdir -p "$tmp/bin"
cat > "$tmp/bin/cargo" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
[[ "${FAIL_CARGO:-}" != "$1" ]] || { echo 'Mock Cargo failure' >&2; exit 1; }
version=$(awk '/^version = / { gsub(/"/, "", $3); print $3; exit }' Cargo.toml)
case "$1" in
    metadata) printf '{"packages":[{"name":"mamo","version":"%s"}]}\n' "$version" ;;
    check) printf 'name = "mamo"\nversion = "%s"\n' "$version" > Cargo.lock ;;
    fmt|clippy|test|build) : ;;
    *) echo "Unexpected Cargo command: $*" >&2; exit 1 ;;
esac
MOCK
chmod +x "$tmp/bin/cargo"
export PATH="$tmp/bin:$PATH"

make_repo() {
    name=$1
    remote="$tmp/remote-$name.git"
    repo="$tmp/repo $name"
    git init -q --bare "$remote"
    git init -q -b main "$repo"
    cd "$repo"
    git config user.name 'Release Test'
    git config user.email 'release-test@example.invalid'
    git config commit.gpgsign false
    git config tag.gpgsign false
    mkdir -p scripts tests
    cp "$root/scripts/release.sh" scripts/release.sh
    printf '#!/bin/sh\nexit 0\n' > tests/install.sh
    printf '#!/bin/sh\nexit 0\n' > tests/release.sh
    printf '#!/bin/sh\nexit 0\n' > tests/update.sh
    printf '[package]\nname = "mamo"\nversion = "0.2.2"\n' > Cargo.toml
    printf 'name = "mamo"\nversion = "0.2.2"\n' > Cargo.lock
    git add .
    git commit -qm 'Fixture'
    git remote add origin "$remote"
    git push -q -u origin main
}
expect_failure() {
    if "$@" > "$tmp/output" 2>&1; then
        printf 'Expected failure: %s\n' "$*" >&2
        exit 1
    fi
}

make_repo success
start=$(git rev-parse HEAD)
# macOS commonly places temporary directories behind symlinks.
ln -s "$repo" "$tmp/linked-checkout"
(cd "$tmp/linked-checkout" && bash scripts/release.sh patch --dry-run) > "$tmp/output" 2>&1
for entry in 'patch 0.2.3' 'minor 0.3.0' 'major 1.0.0' 'v2.1.3 2.1.3'; do
    read -r argument expected <<< "$entry"
    bash scripts/release.sh "$argument" --dry-run > "$tmp/output" 2>&1
    grep -q "0.2.2 -> $expected" "$tmp/output"
done
[[ "$(git rev-parse HEAD)" == "$start" ]]
[[ -z "$(git tag)" && -z "$(git status --porcelain)" ]]
for bad in 0.2.2 0.1.0 01.2.3 1.2.3-beta 9999999999.0.0 --unknown; do
    expect_failure bash scripts/release.sh "$bad" --dry-run
done
# Dirty trees and feature branches cannot release.
printf 'unfinished\n' > unfinished.txt
expect_failure bash scripts/release.sh patch --yes
grep -q 'not clean' "$tmp/output"
rm unfinished.txt
git checkout -qb feature
expect_failure bash scripts/release.sh patch --yes
grep -q 'main' "$tmp/output"
git checkout -q main
# A real local + remote tag prevents reuse.
git tag v0.2.3
git push -q origin refs/tags/v0.2.3
expect_failure bash scripts/release.sh patch --yes
grep -q 'already exists' "$tmp/output"
# Release a different explicit version; verify both remote refs and lockfile.
bash scripts/release.sh 0.2.4 --yes > "$tmp/output" 2>&1
[[ "$(git cat-file -t refs/tags/v0.2.4)" == tag ]]
[[ "$(git rev-parse HEAD)" == "$(git --git-dir="$remote" rev-parse refs/heads/main)" ]]
[[ "$(git rev-parse HEAD)" == "$(git --git-dir="$remote" rev-parse 'refs/tags/v0.2.4^{}')" ]]
grep -q 'version = "0.2.4"' Cargo.toml
grep -q 'version = "0.2.4"' Cargo.lock
[[ -z "$(git status --porcelain)" ]]
# A separate checkout advances origin: stale local main must be rejected.
git clone -q --branch main "$remote" "$tmp/other"
git -C "$tmp/other" config user.name 'Other Test'
git -C "$tmp/other" config user.email 'other@example.invalid'
printf 'new remote work\n' > "$tmp/other/README.md"
git -C "$tmp/other" add README.md
git -C "$tmp/other" -c commit.gpgsign=false commit -qm 'Advance remote'
git -C "$tmp/other" push -q origin main
expect_failure bash scripts/release.sh patch --dry-run
grep -q 'behind/diverged' "$tmp/output"

make_repo failure
start=$(git rev-parse HEAD)
export FAIL_CARGO=test
expect_failure bash scripts/release.sh patch --yes
unset FAIL_CARGO
[[ "$(git rev-parse HEAD)" == "$start" && -z "$(git tag)" ]]
[[ -z "$(git status --porcelain)" ]]
# Rejected pushes leave recoverable local state, without publishing either ref.
printf '#!/bin/sh\nexit 1\n' > "$remote/hooks/pre-receive"
chmod +x "$remote/hooks/pre-receive"
expect_failure bash scripts/release.sh patch --yes
grep -q 'retry:' "$tmp/output"
[[ "$(git --git-dir="$remote" rev-parse refs/heads/main)" == "$start" ]]
[[ -z "$(git --git-dir="$remote" tag)" ]]
[[ "$(git log -1 --format=%s)" == 'Release v0.2.3' ]]
[[ "$(git cat-file -t refs/tags/v0.2.3)" == tag ]]
printf 'Release script tests passed (bumps, dry run, dirty/branch/tag guards, atomic push, stale main, failed checks and push recovery).\n'
