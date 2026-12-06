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

pub fn review(mut target: Process) -> Result<Review> {
    let system = System::new_all();
    let process = validate(&system, &target)?;
    // Refresh context only after validating the exact individual identity.
    target.context = crate::process::Context::collect(process, &system);
    let details = review_details(&target);
    Ok(Review { target, details })
}

fn review_details(target: &Process) -> String {
    let (category, label) = crate::process::recognition(target);
    let parent = target
        .context
        .parent
        .map(|(pid, _)| {
            format!(
                "{} (PID {pid})",
                crate::process::known(&target.context.parent_name)
            )
        })
        .unwrap_or_else(|| "Unknown".into());
    format!(
        "Stop this individual process?\nApp/task: {label}\n{} · executable/name-based hint only\nApp/process: {} (PID {})\nOwner: {} · Parent: {}\nExecutable: {}\nCommand: {}\nDirectory / project context: {}\n\n{}\n\nScope: SIGTERM is sent only to PID {}. Child processes are not separately targeted. This is not an entire-app or group stop.\n\nStopping may lose unsaved work or interrupt dependent apps, servers, or connections. Prefer quitting the app normally. The process may ignore SIGTERM; services may restart automatically. It does not uninstall anything.\n\n[y] Confirm stop    [n / Esc] Cancel",
        category.label(), target.name, target.pid, target.user, parent,
        crate::process::known(&target.context.executable), target.context.command(),
        crate::process::known(&target.context.directory), guidance(&target.name), target.pid
    )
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
    if ["node", "nodejs", "npm", "npx", "bun", "deno"].contains(&name.as_str()) {
        return "JavaScript runtime/development tool: may support an active server, agent, build, or editor. Check the command and parent; stopping it may interrupt that work. Name-based hint only, not a safety verdict.";
    }
    if name == "python"
        || name == "python3"
        || name
            .strip_prefix("python3.")
            .is_some_and(|v| !v.is_empty() && v.chars().all(|c| c.is_ascii_digit()))
    {
        return "Python runtime: may run a script, server, automation task, or agent. Check the command and parent; stopping it may interrupt active work. Name-based hint only, not a safety verdict.";
    }
    if [
        "firefox",
        "firefox-bin",
        "chrome",
        "chromium",
        "chromium-browser",
        "google chrome",
        "safari",
    ]
    .contains(&name.as_str())
    {
        return "Browser hint: this may be the main browser or a helper for tabs, extensions, or rendering. Stopping one process can interrupt browsing or lose unsaved form data; prefer closing tabs or quitting the browser normally.";
    }
    if ["code", "code-insiders", "electron"].contains(&name.as_str()) {
        return "Editor/Electron application hint: may host documents, extensions, terminals, or background tasks. Save work and prefer the app's normal Quit action; stopping a helper may disrupt the app.";
    }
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
        "java",
        "go",
        "ruby",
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
            context: Default::default(),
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
        if let Some(parent) = system
            .process(Pid::from_u32(target.pid))
            .and_then(|p| p.parent())
            .and_then(|pid| system.process(pid))
        {
            let mut ancestor = target.clone();
            ancestor.pid = parent.pid().as_u32();
            ancestor.start_time = parent.start_time();
            ancestor.name = clean(&parent.name().to_string_lossy());
            assert!(validate(&system, &ancestor).is_err());
        }
        let original_name = target.name.clone();
        target.name = "different-identity".into();
        assert!(validate(&system, &target)
            .unwrap_err()
            .to_string()
            .contains("identity"));
        target.name = original_name;
        target.start_time += 1;
        assert!(validate(&system, &target)
            .unwrap_err()
            .to_string()
            .contains("identity"));
        target.pid = 1;
        assert!(validate(&system, &target).is_err());
    }
    #[test]
    fn rejects_other_owners_when_visible() {
        let system = System::new_all();
        let uid = unsafe { libc::getuid() };
        // Some restricted environments expose no other user's processes.
        if let Some(p) = system
            .processes()
            .values()
            .find(|p| p.pid().as_u32() > 1 && p.user_id().is_some_and(|owner| **owner != uid))
        {
            let target = Process {
                pid: p.pid().as_u32(),
                start_time: p.start_time(),
                name: clean(&p.name().to_string_lossy()),
                ..Default::default()
            };
            assert!(validate(&system, &target)
                .unwrap_err()
                .to_string()
                .contains("owned"));
        }
    }

    #[test]
    fn guidance_never_promises_safety() {
        assert!(guidance("node").contains("command and parent"));
        assert!(guidance("python3.12").contains("Python runtime"));
        assert!(guidance("firefox").contains("unsaved form"));
        assert!(guidance("pipewire").contains("CAUTION"));
        assert!(guidance("unknown-app").contains("cannot know"));
    }
    #[test]
    fn review_explains_context_and_individual_scope() {
        let mut target = own_target();
        target.name = "node".into();
        target.context.directory = Some("/work/mamo".into());
        target.context.arguments = vec!["node".into(), "server.js".into()];
        let text = review_details(&target);
        for expected in [
            "Development",
            "/work/mamo",
            "server.js",
            "Child processes are not separately targeted",
            "not an entire-app or group stop",
            "may ignore SIGTERM",
            "[y] Confirm stop",
            "command and parent",
        ] {
            assert!(text.contains(expected), "{expected}");
        }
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
        let result = review(target.clone()).and_then(|r| stop(&r.target));
        if result.is_err() {
            let _ = child.kill();
        }
        let status = child.wait().unwrap();
        assert!(result.is_ok(), "{result:?}");
        assert!(!status.success());
        assert!(
            review(target).is_err(),
            "Exited or changed identity must not remain stoppable"
        );
    }
}
