# mamo — Rust

A native, keyboard-driven system dashboard for **Linux and macOS**. Built with Ratatui, Crossterm, sysinfo and battery. **No Python, runtime interpreter, root access, or monitoring daemon required.**

## One-command install

After the first GitHub release has been published:

```sh
curl -fsSL https://raw.githubusercontent.com/0xdavid7/mamo/main/install.sh | sh
```

The installer detects Linux/macOS and x86-64/ARM64, downloads a prebuilt binary, verifies its SHA-256 checksum, and installs to `~/.local/bin`. No compiler or sudo is needed. Add that directory to your PATH if it is not already present. Running the same command again upgrades to the latest release.

For inspection before execution:

```sh
curl -fsSL https://raw.githubusercontent.com/0xdavid7/mamo/main/install.sh -o install.sh
less install.sh
sh install.sh
```

Optional version and location:

```sh
VERSION=v0.2.0 INSTALL_DIR="$HOME/bin" sh install.sh
```

Linux release binaries use musl so they do not depend on a particular glibc version. macOS binaries are provided separately for Intel and Apple Silicon. SHA-256 checks detect corrupted or mismatched downloads; they are not independent signatures, and you must trust the GitHub repository and HTTPS connection.

## Build and run

Install a current stable Rust toolchain from <https://rustup.rs>. Linux needs a C linker/toolchain (e.g. `build-essential` on Debian/Ubuntu); macOS needs Xcode Command Line Tools (`xcode-select --install`).

```sh
cargo build --release
./target/release/mamo
```

On the development machine Rust was installed in `~/.cargo/bin` without modifying shell profiles. If `cargo` isn't on your PATH, use `~/.cargo/bin/cargo`.

Optional installation:

```sh
cargo install --path . --locked
mamo
```

Build on each target OS; a Linux executable does not run on macOS. Once built, the native binary needs no Rust toolchain to run (normal OS libraries still apply).

## Views

1. **Overview:** CPU utilization and logical core count, RAM and swap, battery/charging state, disk space, user-process disk I/O, temperatures, network rates, container and process summaries. Scroll to see all sections.
2. **Processes:** PID, CPU, resident memory, owner, process name and status. Defaults to your account, including its background processes.
3. **Containers:** running Docker and Podman containers, image, name, ID and status. Engine errors are shown rather than mistaken for an empty list. Checks run independently of sampling and rendering, every five seconds, with a two-second timeout per engine.
4. **Network:** interfaces with assigned IP addresses (excluding loopback), receive/transmit rates, cumulative counters and IP addresses. This is local traffic, not an internet connectivity test.

## Keys

| Key | Action |
| --- | --- |
| `1`–`4`, `Tab` | Select/cycle views |
| `↑` / `↓`, `k` / `j` | Scroll current view |
| `Page Up` / `Page Down`, `Home` | Scroll a page / return to top |
| `c` / `m` | Sort processes by CPU / RAM |
| `Space` | Pause/resume the displayed snapshot |
| `q`, `Esc`, `Ctrl-C` | Quit |

Minimum terminal size: 60 columns × 16 rows. Resizing is automatic. Long table rows are clipped to the terminal width; container engine errors are split across lines for readability.

## Options

```sh
mamo --interval 2       # sample every two seconds (0.2–3600)
mamo --all-users        # include all regular users
mamo --no-containers    # do not invoke Docker or Podman
mamo --json             # one JSON snapshot, then exit
mamo --help
```

The first sample is primed before publication so CPU rates have a baseline. JSON mode waits one interval before sampling, then queries containers (up to approximately four additional seconds). The JSON schema differs from the earlier Python prototype.

## What the readings mean

- **SSD % is filesystem space used**, not SSD endurance, SMART health, or device busy percentage. SSDs and HDDs are included. Immutable images such as Snap squashfs mounts are excluded. APFS volumes can share capacity; do not add their totals together.
- **Disk I/O** is summed across the processes included in the current user filter, not whole-device throughput. This is intentionally labeled in the UI. It may miss short-lived processes and I/O not attributed to readable processes.
- **RAM** comes from the OS through sysinfo. Per-process memory is resident memory (RSS); shared pages can appear in multiple processes. Process CPU may exceed 100% when using multiple cores.
- **Battery** uses the OS's battery state: charging, full, discharging, empty, or unknown/idle. Idle does not establish whether AC is connected. If no readable battery exists, the app does not guess AC state. On multiple-battery systems, the first readable battery is shown.
- **Temperature** uses native sensors exposed by sysinfo. Linux needs readable hwmon sensors and drivers. macOS support depends on hardware and permissions; especially on Apple Silicon it may be unavailable. The app does not run `sudo`, `powermetrics`, or external sensor helpers.
- **Processes** default to your UID. `--all-users` uses conventional regular-user UID ranges (1000–65533 on Linux, 500–65533 on macOS); custom directory-service setups can differ. Unreadable/exited processes may be missing.
- **Network** includes virtual interfaces with IPs. A bridge and its members may represent the same traffic; do not sum them as unique traffic. Counters are OS interface totals; rates use the elapsed collection interval.
- **Containers** require their CLI and access to the engine. On macOS this usually means Docker Desktop or a running Podman machine. Current CLI contexts are respected, including remote contexts. Both engines pointing to the same daemon can show duplicate containers. Nothing is started or reconfigured automatically. CLI output is capped at 256 KiB when read.

The app only observes: it never kills processes, manages containers, changes permissions, or adjusts power settings.

## CI and automatic releases

- `.github/workflows/ci.yml` runs formatting, Clippy, unit/rendering tests, a live JSON smoke test, and offline installer tests on Linux and macOS for pushes to `main` and pull requests.
- `.github/workflows/release.yml` builds and tests four native targets: Linux x86-64/ARM64 (musl) and macOS Intel/Apple Silicon. Only after all builds succeed does it publish a GitHub release with archives and `SHA256SUMS`.
- Release tags must match the version in `Cargo.toml`. No PAT or external deployment service is required; publication uses the workflow's narrowly scoped GitHub token.

To release an updated version:

```sh
# Update Cargo.toml's version, then regenerate Cargo.lock:
cargo check
# Commit the version change and push main before tagging.
git add Cargo.toml Cargo.lock
git commit -m "Release v0.3.0"
git push origin main
git tag v0.3.0
git push origin v0.3.0
```

Use a new version/tag for every release. The installer selects the latest published GitHub release; it does not install unbuilt commits from `main`.

## Development

```sh
cargo fmt --check
cargo test
cargo clippy --all-targets -- -D warnings
cargo build --release
sh tests/install.sh
```

Tests cover percentages, process filtering, terminal-control sanitization, command parsing/timeouts, live system collection, and all views at several terminal sizes. Linux is tested locally. `cargo check --target aarch64-apple-darwin` also passes, but macOS still needs a native build and runtime verification on actual Mac hardware.
