#!/usr/bin/env bash
# Create a version commit and push main + its release tag atomically.
# Compatible with the Bash 3.2 shipped by macOS. No Python or Node required.
set -Eeuo pipefail

usage() {
    cat <<'HELP'
Usage: ./scripts/release.sh <patch|minor|major|X.Y.Z> [--dry-run] [--yes]

  patch       0.2.2 -> 0.2.3 (fixes/small improvements)
  minor       0.2.2 -> 0.3.0 (new features)
  major       0.2.2 -> 1.0.0 (breaking changes)
  X.Y.Z       Explicit stable version, optionally prefixed with v
  --dry-run   Validate and show the plan; no checks, edits, commit, tag or push
  --yes       Skip interactive confirmation (all safety checks still run)

Requires a clean main branch, origin remote, Git identity, Rust (rustfmt and
clippy), jq, and GitHub push access. Commit your application changes first.
The GitHub Release workflow builds and publishes binaries after the tag push.
HELP
}
fail() { printf 'Error: %s\n' "$*" >&2; exit 1; }

bump=''
dry_run=false
confirmed=false
for arg in "$@"; do
    case "$arg" in
        --help|-h) usage; exit 0 ;;
        --dry-run) dry_run=true ;;
        --yes|-y) confirmed=true ;;
        --*) fail "Unknown option: $arg" ;;
        *) [[ -z "$bump" ]] || fail 'Specify exactly one version or bump'; bump=$arg ;;
    esac
done
[[ -n "$bump" ]] || { usage >&2; exit 1; }

# Git canonicalizes symlinks (notably /var -> /private/var on macOS).
root=$(CDPATH='' cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)
cd "$root"
# Rust may be installed even when a noninteractive shell lacks its PATH entry.
if ! command -v cargo >/dev/null 2>&1 && [[ -x "$HOME/.cargo/bin/cargo" ]]; then
    export PATH="$HOME/.cargo/bin:$PATH"
fi
for tool in git cargo jq awk mktemp; do
    command -v "$tool" >/dev/null 2>&1 || fail "Required command not found: $tool"
done
[[ "$(git rev-parse --show-toplevel)" == "$root" ]] || fail 'Run from the mamo repository'
[[ "$(git branch --show-current)" == main ]] || fail 'Releases must be made from main (not a detached HEAD)'
[[ -z "$(git status --porcelain --untracked-files=all)" ]] || fail 'Working tree is not clean. Review and commit your changes first (including this script).'
[[ -f Cargo.toml && -f Cargo.lock ]] || fail 'Cargo.toml and Cargo.lock are required'
git var GIT_AUTHOR_IDENT >/dev/null
git var GIT_COMMITTER_IDENT >/dev/null
remote=$(git remote get-url origin)
printf 'Checking origin: %s\n' "$remote"
# Fetch never rewrites existing local tags. Divergence or a tag conflict is an error.
git fetch origin main --tags
git merge-base --is-ancestor refs/remotes/origin/main HEAD || fail 'Local main is behind/diverged from origin/main. Reconcile it before releasing.'

metadata=$(cargo metadata --locked --no-deps --format-version 1)
current=$(printf '%s' "$metadata" | jq -er '.packages[] | select(.name == "mamo") | .version')
parse_version() {
    # Bound fields to avoid shell-integer overflow and reject leading zeroes.
    [[ "$1" =~ ^(0|[1-9][0-9]{0,8})\.(0|[1-9][0-9]{0,8})\.(0|[1-9][0-9]{0,8})$ ]] ||
        fail "Expected a stable X.Y.Z version with no leading zeroes: $1"
    major=${BASH_REMATCH[1]}
    minor=${BASH_REMATCH[2]}
    patch=${BASH_REMATCH[3]}
}
parse_version "$current"
old_major=$major old_minor=$minor old_patch=$patch
case "$bump" in
    patch) next="$major.$minor.$((patch + 1))" ;;
    minor) next="$major.$((minor + 1)).0" ;;
    major) next="$((major + 1)).0.0" ;;
    *) next=${bump#v} ;;
esac
parse_version "$next"
if ! (( major > old_major || (major == old_major && minor > old_minor) ||
    (major == old_major && minor == old_minor && patch > old_patch) )); then
    fail "New version $next must be greater than $current"
fi
tag="v$next"
if git show-ref --verify --quiet "refs/tags/$tag"; then
    fail "Tag $tag already exists; choose a new version. Tags are never replaced."
fi
printf '\nRelease plan:\n  Version: %s -> %s\n  Branch: main\n  Remote: %s\n  Tag: %s\n' "$current" "$next" "$remote" "$tag"
printf '  Checks: formatting, Clippy, Rust tests, release build, installer/release-script tests\n'
printf '  Publish: version commit + annotated tag, then atomic push to origin\n\n'
if "$dry_run"; then
    printf 'Dry run complete. Nothing was versioned, committed, tagged or pushed.\n'
    exit 0
fi
if ! "$confirmed"; then
    [[ -t 0 ]] || fail 'Confirmation requires a terminal; use --yes for noninteractive execution'
    printf 'Type %s to release, or anything else to cancel: ' "$tag"
    read -r answer
    [[ "$answer" == "$tag" ]] || fail 'Release cancelled'
fi

stage=checks
tmp=''
cleanup() {
    status=$?
    [[ -z "$tmp" ]] || rm -f "$tmp"
    if [[ $status -ne 0 ]]; then
        printf '\nRelease stopped during %s. No rollback or force push was performed.\n' "$stage" >&2
        printf 'Inspect git status, git log -1, and git tag before trying again.\n' >&2
        if [[ "$stage" == push ]]; then
            printf 'The version commit/tag remain local. After fixing access/conflicts, retry:\n' >&2
            printf '  git push --atomic origin HEAD:refs/heads/main refs/tags/%s\n' "$tag" >&2
        fi
    fi
}
trap cleanup EXIT
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked --release
sh tests/update.sh ./target/release/mamo
sh tests/install.sh
bash tests/release.sh
[[ -z "$(git status --porcelain --untracked-files=all)" ]] || fail 'Checks modified the working tree; review changes before releasing'

stage='version update'
tmp=$(mktemp)
awk -v version="$next" '
    /^\[package\][[:space:]]*$/ { package = 1; print; next }
    /^\[/ { package = 0 }
    package && /^[[:space:]]*version[[:space:]]*=/ {
        sub(/"[^"]*"/, "\"" version "\""); count++
    }
    { print }
    END { if (count != 1) exit 1 }
' Cargo.toml > "$tmp"
# Only the package version changes; Cargo updates its lockfile without upgrading dependencies.
cp "$tmp" Cargo.toml
cargo check --offline
actual=$(cargo metadata --locked --no-deps --format-version 1 | jq -er '.packages[] | select(.name == "mamo") | .version')
[[ "$actual" == "$next" ]] || fail 'Version update verification failed'
git diff --check
stage=commit
git add -- Cargo.toml Cargo.lock
git commit -m "Release $tag"
stage=tag
git tag -a "$tag" -m "mamo $tag"
stage=push
git push --atomic origin HEAD:refs/heads/main "refs/tags/$tag"
stage=complete
printf '\nPushed %s. GitHub Actions will build all four platforms and publish the release.\n' "$tag"
printf 'This is asynchronous: a successful push does not mean binaries are published yet.\n'
printf 'Watch: https://github.com/0xdavid7/mamo/actions/workflows/release.yml\n'
printf 'Release: https://github.com/0xdavid7/mamo/releases/tag/%s\n' "$tag"
