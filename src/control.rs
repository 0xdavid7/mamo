//! Deliberate, same-user SIGTERM only. Never force-kill or escalate privileges.
use crate::metrics::{clean, Process};
use anyhow::{bail, Context, Result};
use sysinfo::{Pid, Signal, System};

pub struct Review {
    pub target: Process,
    pub details: String,
}

fn validate<'a>(system: &'a System, target: &Process) -> Result<&'a sysinfo::Process> {
    if target.pid <= 1 {
        bail!("System processes cannot be stopped here");
    }
    let process = system
        .process(Pid::from_u32(target.pid))
        .context("Process has already exited")?;
    if process.start_time() != target.start_time
        || clean(&process.name().to_string_lossy()) != target.name
    {
        bail!("Process identity changed; select it again");
    }
    // getuid has no pointer or ownership requirements.
    let uid = unsafe { libc::getuid() };
    if process.user_id().map(|id| **id) != Some(uid) {
        bail!("Only processes owned by your current user can be stopped");
    }
    let mut ancestor = Some(Pid::from_u32(std::process::id()));
    for _ in 0..system.processes().len() + 1 {
        let Some(pid) = ancestor else { break };
        if pid.as_u32() == target.pid {
            bail!("Mamo and its parent processes are protected (terminal/session safety)");
        }
        ancestor = system.process(pid).and_then(|p| p.parent());
    }
    Ok(process)
}

pub fn review(target: Process) -> Result<Review> {
    let system = System::new_all();
    let process = validate(&system, &target)?;
    let command = clean(
        &process
            .cmd()
            .iter()
            .map(|s| s.to_string_lossy())
            .collect::<Vec<_>>()
            .join(" "),
    );
    let parent = process
        .parent()
        .and_then(|pid| system.process(pid))
        .map(|p| clean(&p.name().to_string_lossy()))
        .unwrap_or_else(|| "unknown".into());
    let details = format!(
        "App/process: {} (PID {})\nOwner: {} · Parent: {}\nCommand: {}\n\n{}\n\nStopping may lose unsaved work or interrupt dependent apps. Prefer quitting the app normally. Services may restart automatically. This sends SIGTERM only; it does not uninstall anything.\n\n[y] Confirm stop    [n / Esc] Cancel",
        target.name, target.pid, target.user, parent, command, guidance(&target.name)
    );
    Ok(Review { target, details })
}

pub fn stop(target: &Process) -> Result<String> {
    // Re-read ownership and identity after confirmation, never trust a stale snapshot.
    let system = System::new_all();
    let process = validate(&system, target)?;
    match process.kill_with(Signal::Term) {
        Some(true) => Ok(format!(
            "Stop requested for {} (PID {}). It may take time or ignore SIGTERM.",
            target.name, target.pid
        )),
        Some(false) => bail!("Stop request failed (permission denied or process exited)"),
        None => bail!("Graceful termination is not supported on this platform"),
    }
}

pub fn guidance(name: &str) -> &'static str {
    let name = name.to_ascii_lowercase();
    if [
        "systemd",
        "launchd",
        "dbus",
        "gnome",
        "kwin",
        "plasmashell",
        "windowserver",
        "loginwindow",
        "pipewire",
        "pulseaudio",
        "keyring",
        "ssh",
        "networkmanager",
        "tailscale",
    ]
    .iter()
    .any(|hint| name.contains(hint))
    {
        "CAUTION: name suggests a session, audio, security, or network service. Stopping it may disrupt your desktop or connections. Name-based hint only."
    } else if [
        "node",
        "python",
        "java",
        "pi",
        "hermes",
        "herdr-core",
        "cargo",
        "rustc",
    ]
    .contains(&name.as_str())
    {
        "Shared runtime/development tool: may support an active server, agent, build, or editor. Check the command and parent; the name alone does not establish whether it is safe to stop."
    } else {
        "Mamo cannot know whether you need this process. Only stop an app you recognize and are no longer using; high CPU/RAM alone does not mean it is unnecessary."
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn own_target() -> Process {
        let system = System::new_all();
        let p = system.process(Pid::from_u32(std::process::id())).unwrap();
        Process {
            pid: std::process::id(),
            start_time: p.start_time(),
            name: clean(&p.name().to_string_lossy()),
            user: String::new(),
            cpu: 0.0,
            memory: 0,
            status: String::new(),
            read: 0.0,
            write: 0.0,
        }
    }
    #[test]
    fn protects_self_and_rejects_changed_identity() {
        let system = System::new_all();
        let mut target = own_target();
        assert!(validate(&system, &target)
            .unwrap_err()
            .to_string()
            .contains("protected"));
        target.start_time += 1;
        assert!(validate(&system, &target)
            .unwrap_err()
            .to_string()
            .contains("identity"));
        target.pid = 1;
        assert!(validate(&system, &target).is_err());
    }
    #[test]
    fn guidance_never_promises_safety() {
        assert!(guidance("node").contains("command and parent"));
        assert!(guidance("pipewire").contains("CAUTION"));
        assert!(guidance("unknown-app").contains("cannot know"));
    }
    #[test]
    fn gracefully_stops_only_a_disposable_child() {
        use std::process::{Command, Stdio};
        let mut child = Command::new("sleep")
            .arg("30")
            .stdin(Stdio::null())
            .spawn()
            .unwrap();
        let system = System::new_all();
        let p = system.process(Pid::from_u32(child.id())).unwrap();
        let mut target = own_target();
        target.pid = child.id();
        target.start_time = p.start_time();
        target.name = clean(&p.name().to_string_lossy());
        let result = review(target).and_then(|r| stop(&r.target));
        if result.is_err() {
            let _ = child.kill();
        }
        let status = child.wait().unwrap();
        assert!(result.is_ok(), "{result:?}");
        assert!(!status.success());
    }
}
