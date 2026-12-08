# mamo — Rust

A native, keyboard-driven system dashboard for **Linux and macOS**. Built with Ratatui, Crossterm, sysinfo and battery. **No Python, runtime interpreter, root access, or monitoring daemon required.**

## One-command install

Install the latest public release:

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

### Updating

After installing a version that includes the updater (**v0.4.0 or newer**), run:

```sh
mamo update
```

It checks the latest official stable release, skips equal/older versions, downloads the appropriate binary, verifies its SHA-256 checksum, and atomically replaces the running installation. Run `mamo` again afterward. It updates the actual executable location (following symlinks), not a guessed PATH location. No sudo is invoked; you need write access to that installation directory. Recognized package-managed locations are refused—use your package manager instead. A renamed executable must be reinstalled as `mamo` before self-updating.

The updater uses the **embedded installer from your installed binary**, not a downloaded shell script. It requires `/bin/sh`, `curl`, `tar`, and `sha256sum` or `shasum`, plus standard Unix utilities and HTTPS access to GitHub. Failed downloads, verification, or staging leave the previous binary in place. `mamo update --help` shows command help; dashboard options such as `--json` cannot be combined with `update`.

**Upgrading from v0.3.0 or earlier:** run the installer command above once. Those versions do not recognize `mamo update`. After that, use `mamo update` for future upgrades. Rerunning the installer also remains a repair/reinstall option.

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

## macOS menu bar

**Available in v0.5.0 and newer.** Mamo includes a native macOS menu-bar mode—no SwiftBar, monitoring daemon, or extra runtime is required:

```sh
mamo --menubar
mamo --menubar --interval 2   # sample every two seconds (default: one)
```

The menu bar shows **CPU 12% · RAM 64% · SSD 48%**. Click it for the individual readings, **Open Mamo in Terminal**, and **Quit Mamo Menu Bar**. There is no Dock icon. The first readings appear after one sampling interval; a dash means unavailable or still warming up. This mode only samples CPU, memory and disks: it does not scan processes, query containers or request administrator privileges.

CPU is overall utilization across cores, RAM is OS-reported used memory as a percentage of total memory, and **SSD is filesystem space used, not health or activity** (HDDs are included). Storage prefers `/System/Volumes/Data`, then `/`; APFS volumes are never added together, and unrelated external drives are not substituted. Opening the full dashboard uses macOS Terminal; macOS may ask for permission to control Terminal.

The command stays running until you choose **Quit Mamo Menu Bar** or stop it from the launching terminal. To launch independently of that terminal:

```sh
nohup "$HOME/.local/bin/mamo" --menubar >/dev/null 2>&1 &
```

Adjust the executable path if you installed elsewhere. `--menubar` cannot be combined with `--json`, `--all-users`, `--no-containers`, `update` or `startup`, and reports an unsupported-platform error on Linux. Building on macOS requires Xcode Command Line Tools for the small native AppKit component; prebuilt binaries need no compiler.

### Start automatically at login

**Available in v0.6.0 and newer, macOS only.** Run this once from Terminal as your logged-in user, without sudo:

```sh
mamo startup
```

This starts the menu-bar monitor **in the background now** and at each future **macOS login** (not before login or as a system boot daemon). You can close Terminal. `mamo startup enable` is an equivalent explicit form. No administrator access or separate monitoring runtime is needed.

```sh
mamo startup status    # show the startup file, launchd registration, state/PID and log path
mamo startup disable   # stop the managed instance and remove login startup
```

The command creates `~/Library/LaunchAgents/com.mamo.menubar.plist`, pointing to this installation's absolute executable path with `--menubar`. Errors go to `~/Library/Logs/mamo/menubar.log`. It uses your GUI login session and does not install anything in `/Library/LaunchDaemons`. macOS Login Items settings can also disable background items; rerunning `mamo startup` explicitly enables and restarts the managed job. Rerunning the command is safe and never creates a second managed job.

**If you previously launched `mamo --menubar` or `nohup ... --menubar` yourself, quit that old instance once before enabling startup to avoid duplicate icons.** Startup commands only manage their own LaunchAgent, never manually launched processes. Choosing **Quit Mamo Menu Bar** stops the managed monitor until your next login or another `mamo startup`; it is not immediately respawned. After `mamo update`, rerun `mamo startup` to restart the background monitor using the new binary now (otherwise it picks up the updated binary at next login). If you move the executable, rerun `mamo startup` from the new installation.

Startup is opt-in and is not enabled by installation or update. An existing unrelated file or symlink at the LaunchAgent path is not overwritten. If activation fails, the command reports the error and attempts to restore the previous configuration/job; use `status` and the error log to inspect it before retrying.

## Views

1. **Overview:** CPU utilization and logical core count, RAM and swap, battery/charging state, disk space, user-process disk I/O, temperatures, network rates, container and process summaries. Scroll to see all sections.
2. **Processes:** expandable app/task groups by default, with CPU, approximate summed resident memory and process counts. Press `g` for individual processes. Inspect commands, directories, parent relationships, owner, status and age in read-only details. Defaults to your account, including its background processes.
3. **Containers:** running Docker and Podman containers, image, name, ID and status. Engine errors are shown rather than mistaken for an empty list. Checks run independently of sampling and rendering, every five seconds, with a two-second timeout per engine.
4. **Network:** interfaces with assigned IP addresses (excluding loopback), receive/transmit rates, cumulative counters and IP addresses. This is local traffic, not an internet connectivity test.

Temperature and network explanations are **shown by default**. Press **`h`** to switch to a compact display or show them again. Notes wrap to fit the terminal and scroll with their readings. Original sensor/interface names remain visible; explanations are conservative label-based hints, not device discovery or a health diagnosis. JSON output is unchanged.

### Linux vs macOS notes

| Reading | Linux | macOS |
| --- | --- | --- |
| Physical adapters | `wl*` usually means Wi-Fi; `en*`/`eth*` usually Ethernet | `en*` can mean Wi-Fi **or** Ethernet; `en0` alone does not establish which |
| VPN/tunnels | `tailscale0` is Tailscale; `tun*`/`tap*` may belong to other apps | `utun*` may belong to a VPN or system service; it is not necessarily Tailscale |
| Container networks | `docker0` and `br-*` often appear on the host | Docker Desktop/Podman networks usually live inside a Linux VM and may not appear on the host |
| Temperatures | Exposed kernel/firmware sensors, often including CPU, chipset and vendor-specific labels | Availability and names depend on the Mac and OS; Apple Silicon may expose no supported readings |

Rates describe actual interface traffic, not maximum connection speed. VPN traffic can also be counted on the physical adapter, so do not sum the two. `0 B/s` means idle during this sample, not that containers are stopped. Generic temperature names such as `Sensor 1`, `Composite`, and numbered Dell sensors do not conclusively identify a physical component.

## Keys

| Key | Action |
| --- | --- |
| `1`–`4`, `Tab` | Select/cycle views |
| `↑` / `↓`, `k` / `j` | Select a process in view 2; scroll other views |
| `Page Up` / `Page Down`, `Home` | Scroll a page / return to top |
| `c` / `m` | Sort processes by CPU / RAM |
| `g` | In view 2, toggle grouped / individual processes |
| `Enter` / `→` | In view 2, expand/collapse a group or open individual process details |
| `←` | Collapse the selected group, or the selected child's group |
| `d` | Open read-only details for a selected individual process |
| `↑↓`, `j/k`, `Page Up/Down`, `Home` | In details, scroll / return to top |
| `Enter`, `d`, `Esc`, `q` | Close details and return to the process list |
| `/` | In view 2, search name, friendly label, command/executable, directory or PID (case-insensitive substring) |
| `Enter` / `Esc` | While searching, apply / clear the filter; Esc also clears an applied filter |
| `x` | In view 2, review the selected process before requesting a stop |
| `y` / `n`, `Esc` | In the stop review, confirm / cancel (`↑↓` scrolls the review) |
| `h` | Hide/show temperature and network explanations |
| `Space` | Pause/resume the displayed snapshot |
| `q`, `Esc`, `Ctrl-C` | Quit |

Minimum terminal size: 60 columns × 16 rows. Resizing is automatic. Process labels are clipped to keep resource columns visible; full commands and paths wrap in scrollable details. Other long table rows are clipped to the terminal width; container engine errors are split across lines for readability.

### Understanding apps and tasks

Open **view 2**. Use **↑/↓** to select a group, **Enter** to expand it, then select an individual process and press **Enter** or **d** for read-only details. You do not need to initiate a stop request to inspect a process. Press **Esc** to return. Use **g** to switch to a flat individual-process list; **c/m** sorts by CPU/RAM in either mode, and **Space** freezes/resumes the displayed snapshot.

Development rows include the directory basename and command arguments when available, helping distinguish jobs sharing names such as `node` or `python`. Details show the full available command/executable, directory (project context, not guaranteed project detection), parent name/PID, process name/PID, owner, status, age and resource readings. Missing metadata is **Unknown**. Details are a fixed, read-only snapshot and can outlive the process; live identity is checked again before any stop. Commands and directories can contain sensitive information—take care when sharing your terminal or screenshots. This additional context is not included in default JSON output.

Application, development and background-service labels are **executable/name-based hints**, not authoritative identification or safety verdicts. Unidentified items remain visible as separate expandable groups. Group membership uses verified parent identities within the sampled user scope, not matching names alone. Shells, service managers, unknown ancestors, unavailable parents and distinct readable development directories form boundaries. Consequently, some related work may remain in separate groups; two unrelated `node` jobs are not merged merely because their names or directories match. Expand a group to inspect its individual members; a group is never itself a stop target.

**Group RAM≈ is an approximate sum of RSS:** shared pages may be counted more than once, so it is not the amount of memory guaranteed to be freed by stopping a task. CPU is summed across members and can exceed 100% across cores. Search filters individual members while preserving their available ancestry: group totals and counts describe only matching members, not necessarily the whole app. The matching/total count in the title counts processes.

Age, repeated names, low activity, and high resource use do **not** establish redundancy. Mamo does not score processes as unnecessary or safe to stop.

## Options

```sh
mamo --interval 2       # sample every two seconds (0.2–3600)
mamo --all-users        # include all regular users
mamo --no-containers    # do not invoke Docker or Podman
mamo --json             # one JSON snapshot, then exit
mamo --menubar          # native macOS menu-bar CPU, RAM and storage percentages
mamo --help
mamo update            # update this installation to the latest stable release
mamo startup           # macOS: menu bar in background now and automatically at login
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

### Stopping a process

Open **view 2**, optionally press **`/`**, type a name, command, directory or PID (for example `firefox`, `server.js`, or `mamo`), and press **Enter**. Search is a case-insensitive substring match across available process names, friendly labels, commands/executables, directories and PIDs. Backspace edits the search; **Esc** clears it. The count shows matching/total processes. While typing, shortcut letters such as `x` are search text, not actions.

Expand a group with **Enter** and select an individual matching process with **↑/↓**, or press **g** for the individual list, then press **`x`**. Selecting a group never implicitly targets its root process. Only the selected individual process is targeted, never the group or every search match; child processes are not separately targeted, and stopping a process does not uninstall the app. Review its name, PID, owner, parent and command, then press **`y`** to request a graceful stop (SIGTERM), or **`n` / `Esc`** to cancel. The review target stays fixed while you decide, even if CPU sorting changes. After a successful request, mamo selects another matching process that has not already received a request (expanding its group if needed) and wakes the sampler to refresh the list. Pending processes stay visible with a `stop requested` marker until they exit; this marker does not mean termination succeeded. If every match has a pending request, use arrows to select one again for review. Resume live updates before stopping a process from a paused view.

Only processes owned by your current user can be stopped, even with `--all-users`. Mamo, its parent chain, and PID 1 are protected. Ownership and process identity are checked again after confirmation; these checks reduce stale-PID mistakes but are not an absolute guarantee against OS-level PID reuse races. There is no force-kill, privilege escalation, automatic stopping, or uninstall action. A successful request does not guarantee the process has exited: apps can ignore SIGTERM, and supervised services can restart.

**How to decide:** save your work and prefer the app's normal Quit action. Stop only apps you recognize and are no longer using. High CPU/RAM alone does not mean an app is unnecessary. Shared runtimes such as `node` or `python` may support active servers, editors or agents; inspect their command and parent. Desktop/session, network, audio and security services should generally be left running. Mamo shows conservative name-based warnings, not a reliable safe/unsafe verdict. Stopping one process is not necessarily the same as closing every process belonging to an app.

The dashboard only observes outside an explicitly confirmed process-stop request: it does not manage containers, change permissions, or adjust power settings. The separate, explicitly invoked `mamo update` command downloads and replaces the installed executable, and `mamo startup` manages an opt-in user LaunchAgent, as described above.

## CI and automatic releases

- `.github/workflows/ci.yml` runs formatting, Clippy, unit/rendering tests, a live JSON smoke test, and offline installer tests on Linux and macOS for pushes to `main` and pull requests.
- `.github/workflows/release.yml` builds and tests four native targets: Linux x86-64/ARM64 (musl) and macOS Intel/Apple Silicon. Only after all builds succeed does it publish a GitHub release with archives and `SHA256SUMS`.
- Release tags must match the version in `Cargo.toml`. No PAT or external deployment service is required; publication uses the workflow's narrowly scoped GitHub token.

### Release with one command

From the repository, commit your finished changes on `main`, then run:

```sh
./scripts/release.sh patch
```

For example, `patch` changes `0.2.2` to `0.2.3`. Other choices:

```sh
./scripts/release.sh minor            # 0.2.2 -> 0.3.0: new features
./scripts/release.sh major            # 0.2.2 -> 1.0.0: breaking changes
./scripts/release.sh 0.3.1            # an explicit, strictly newer stable version
./scripts/release.sh patch --dry-run  # preview without checks, version edits or publishing
./scripts/release.sh patch --yes      # skip confirmation; safety checks still apply
```

The script works when invoked from fish as well as other shells: its shebang selects Bash. Requirements are Git, Rust with `rustfmt` and `clippy`, `jq` (Linux package manager or `brew install jq`), and push access to `origin`. It detects Cargo in `~/.cargo/bin` if needed. GitHub CLI (`gh`) is optional.

**What it does:**

1. Requires a clean working tree on `main`, including no untracked files. It never automatically commits your application changes.
2. Fetches `origin/main` and tags; rejects a behind/diverged branch, reused tags, invalid versions, and version downgrades. A dry run fetches refs but does not edit versions or create/push commits or tags.
3. Shows the plan and asks you to type the exact version tag to confirm (unless `--yes`).
4. Runs formatting, Clippy, Rust tests, the release build, offline installer tests and release-script integration tests.
5. Updates the package version in `Cargo.toml`, then uses `cargo check --offline` to refresh `Cargo.lock` without upgrading dependency versions.
6. Commits the two version files, creates an annotated tag, and **atomically pushes both `main` and the tag**. If the remote rejects either ref, neither is updated.
7. Prints the GitHub Actions and release URLs. The workflow then builds/tests all four platforms and publishes the binaries and checksums.

For example, before your first use of the script, review and commit the script itself and any finished app changes:

```sh
git status
# Review the diff, then stage only files you intend to release.
git add <reviewed-files>
git commit -m "Prepare next release"
./scripts/release.sh patch
```

A successful push is **not** proof that the release has finished. Check the [Release workflow](https://github.com/0xdavid7/mamo/actions/workflows/release.yml), or run `gh run list --workflow Release`. If a build fails, inspect its logs before publishing another version. Existing published tags are never replaced by the script.

If a local step fails, the script reports the stage and leaves the state for inspection rather than resetting your files. In particular, a failed push leaves a local release commit/tag and prints the exact atomic push command to retry after fixing the problem; do not blindly rerun the version bump. A remote that does not support atomic pushes is rejected instead of falling back to a partial push.

The installer selects the latest published GitHub release; it does not install unbuilt commits from `main`. Once the release is published, users can rerun the one-command installer to upgrade.

## Development

```sh
cargo fmt --check
cargo test
cargo clippy --all-targets -- -D warnings
cargo build --release
sh tests/install.sh
bash tests/release.sh
```

Release-script tests use disposable local Git repositories and a mocked Cargo executable; they never push to GitHub. They cover version bumps, clean-tree/branch/tag guards, dry runs, stale branches, successful atomic pushes, failed checks and rejected-push recovery.

Tests cover percentages, process filtering, terminal-control sanitization, command parsing/timeouts, live system collection, and all views at several terminal sizes. Linux is tested locally. `cargo check --target aarch64-apple-darwin` also passes, but macOS still needs a native build and runtime verification on actual Mac hardware.
