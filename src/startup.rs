//! User-scoped macOS LaunchAgent management; never a system daemon or sudo.
use clap::Subcommand;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Subcommand)]
pub enum Action {
    /// Start the menu bar now and automatically at login (the default)
    Enable,
    /// Stop the managed menu bar and remove automatic login startup
    Disable,
    /// Show the startup file and managed launchd job status
    Status,
}

pub fn run(action: Action) -> anyhow::Result<()> {
    #[cfg(target_os = "macos")]
    {
        use anyhow::{bail, Context};
        let uid = unsafe { libc::getuid() };
        if uid == 0 {
            bail!("Run mamo startup as your logged-in user, without sudo.");
        }
        let home = std::env::var_os("HOME").context("HOME is not set")?;
        let paths = agent::Paths::new(std::path::Path::new(&home))?;
        let executable = std::env::current_exe()?.canonicalize()?;
        let message = agent::manage(
            action,
            &paths,
            &executable,
            &format!("gui/{uid}"),
            &mut agent::System,
        )?;
        println!("{message}");
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = action;
        anyhow::bail!("mamo startup is only supported on macOS (menu-bar login startup)");
    }
}

#[cfg(any(target_os = "macos", test))]
mod agent {
    use super::Action;
    use anyhow::{bail, Context, Result};
    use std::{
        fs,
        io::Write,
        path::{Path, PathBuf},
    };

    pub const LABEL: &str = "com.mamo.menubar";
    const MARKER: &str = "<!-- Managed by mamo startup. -->";

    pub struct Paths {
        pub file: PathBuf,
        pub log: PathBuf,
    }
    impl Paths {
        pub fn new(home: &Path) -> Result<Self> {
            if !home.is_absolute() {
                bail!("HOME must be an absolute path");
            }
            Ok(Self {
                file: home
                    .join("Library/LaunchAgents")
                    .join(format!("{LABEL}.plist")),
                log: home.join("Library/Logs/mamo/menubar.log"),
            })
        }
    }

    fn utf8(path: &Path) -> Result<&str> {
        path.to_str().context("Startup paths must be UTF-8")
    }
    fn xml(value: &str) -> Result<String> {
        if value.chars().any(|c| c.is_control()) {
            bail!("Startup paths cannot contain control characters");
        }
        Ok(value
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
            .replace('\'', "&apos;"))
    }
    pub fn plist(executable: &Path, log: &Path) -> Result<String> {
        if !executable.is_absolute() {
            bail!("Executable path must be absolute");
        }
        let executable = xml(utf8(executable)?)?;
        let log = xml(utf8(log)?)?;
        Ok(format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
{MARKER}
<plist version="1.0"><dict>
<key>Label</key><string>{LABEL}</string>
<key>ProgramArguments</key><array><string>{executable}</string><string>--menubar</string></array>
<key>RunAtLoad</key><true/>
<key>KeepAlive</key><false/>
<key>LimitLoadToSessionType</key><string>Aqua</string>
<key>ProcessType</key><string>Interactive</string>
<key>StandardOutPath</key><string>/dev/null</string>
<key>StandardErrorPath</key><string>{log}</string>
</dict></plist>
"#
        ))
    }

    pub struct Reply {
        pub code: i32,
        pub output: String,
    }
    pub trait Runner {
        fn call(&mut self, args: &[&str]) -> Result<Reply>;
    }
    #[cfg(target_os = "macos")]
    pub struct System;
    #[cfg(target_os = "macos")]
    impl Runner for System {
        fn call(&mut self, args: &[&str]) -> Result<Reply> {
            let output = std::process::Command::new("/bin/launchctl")
                .args(args)
                .output()
                .context("Could not run /bin/launchctl")?;
            Ok(Reply {
                code: output.status.code().unwrap_or(-1),
                output: format!(
                    "{}{}",
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr)
                ),
            })
        }
    }
    fn checked(runner: &mut impl Runner, args: &[&str]) -> Result<Reply> {
        let reply = runner.call(args)?;
        if reply.code != 0 {
            bail!(
                "launchctl {} failed ({}): {}",
                args.join(" "),
                reply.code,
                crate::metrics::clean(reply.output.trim())
            );
        }
        Ok(reply)
    }
    fn job(runner: &mut impl Runner, target: &str) -> Result<Option<String>> {
        let reply = runner.call(&["print", target])?;
        match reply.code {
            0 => Ok(Some(reply.output)),
            3 | 113 => Ok(None), // ESRCH / service not found in the validated GUI domain
            _ => bail!(
                "Cannot inspect startup job: {}",
                crate::metrics::clean(reply.output.trim())
            ),
        }
    }
    fn previous(file: &Path) -> Result<Option<String>> {
        let metadata = match fs::symlink_metadata(file) {
            Ok(value) => value,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        if !metadata.is_file() {
            bail!(
                "Refusing to replace a symlink or non-file at {}",
                file.display()
            );
        }
        let value = fs::read_to_string(file)?;
        if !value.contains(MARKER) {
            bail!(
                "{} already exists and is not managed by mamo startup; refusing to overwrite it",
                file.display()
            );
        }
        Ok(Some(value))
    }
    fn write(file: &Path, contents: &str) -> Result<()> {
        let parent = file.parent().context("LaunchAgent path has no parent")?;
        fs::create_dir_all(parent)?;
        let mut temp = tempfile::NamedTempFile::new_in(parent)?;
        temp.write_all(contents.as_bytes())?;
        temp.as_file().sync_all()?;
        temp.persist(file)
            .map_err(|e| e.error)
            .context("Could not atomically write LaunchAgent")?;
        Ok(())
    }
    fn restore(file: &Path, old: Option<&str>) -> Result<()> {
        if let Some(old) = old {
            write(file, old)
        } else {
            fs::remove_file(file).context("Could not remove failed startup configuration")
        }
    }

    pub fn manage(
        action: Action,
        paths: &Paths,
        executable: &Path,
        domain: &str,
        runner: &mut impl Runner,
    ) -> Result<String> {
        let target = format!("{domain}/{LABEL}");
        let path = utf8(&paths.file)?;
        // A GUI LaunchAgent is meaningful only in the logged-in user's domain.
        checked(runner, &["print", domain]).context("No accessible macOS GUI login session. Run this from Terminal while logged in, without sudo.")?;
        let loaded = job(runner, &target)?;
        if action == Action::Status {
            let details = loaded
                .as_ref()
                .map(|output| {
                    output
                        .lines()
                        .map(str::trim)
                        .filter(|line| {
                            line.starts_with("state =")
                                || line.starts_with("pid =")
                                || line.starts_with("last exit code =")
                        })
                        .take(3)
                        .collect::<Vec<_>>()
                        .join("\n")
                })
                .unwrap_or_default();
            return Ok(format!(
                "Startup file: {} ({})\nManaged job: {}\n{}\nError log: {}",
                paths.file.display(),
                if paths.file.exists() {
                    "installed"
                } else {
                    "not installed"
                },
                if loaded.is_some() {
                    "loaded"
                } else {
                    "not loaded"
                },
                details,
                paths.log.display()
            ));
        }
        let old = previous(&paths.file)?;
        if action == Action::Disable {
            if loaded.is_some() {
                checked(runner, &["bootout", &target])?;
            }
            checked(runner, &["disable", &target])?;
            if old.is_some() {
                fs::remove_file(&paths.file)?;
            }
            return Ok("Startup disabled. The managed menu-bar job is stopped; manually launched instances are not affected.".into());
        }
        let contents = plist(executable, &paths.log)?;
        fs::create_dir_all(paths.log.parent().context("Log path has no parent")?)?;
        write(&paths.file, &contents)?;
        let mut stopped = false;
        let attempt = (|| -> Result<()> {
            checked(runner, &["enable", &target])?;
            if loaded.is_some() {
                checked(runner, &["bootout", &target])?;
                stopped = true;
            }
            checked(runner, &["bootstrap", domain, path])?;
            Ok(())
        })();
        if let Err(error) = attempt {
            let file_restore = restore(&paths.file, old.as_deref());
            let job_restore = if stopped && old.is_some() && file_restore.is_ok() {
                checked(runner, &["bootstrap", domain, path]).map(|_| ())
            } else {
                Ok(())
            };
            bail!("Could not start the menu-bar LaunchAgent: {error}. Startup file restoration: {}. Previous job restoration: {}. Inspect mamo startup status and {} before retrying.", if file_restore.is_ok() { "OK" } else { "FAILED" }, if job_restore.is_ok() { "OK / not needed" } else { "FAILED" }, paths.log.display());
        }
        Ok(format!("Menu-bar startup enabled and started in the background. It will run at each macOS login.\nLaunchAgent: {}\nStatus: mamo startup status\nDisable: mamo startup disable\nIf you already launched --menubar manually, quit that old instance once to avoid duplicate icons. Quitting the managed menu-bar app stops it until the next login or mamo startup.", paths.file.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::{agent::*, *};
    use std::{fs, path::Path};

    #[derive(Default)]
    struct Fake {
        loaded: bool,
        fail: Option<&'static str>,
        calls: Vec<Vec<String>>,
    }
    impl Runner for Fake {
        fn call(&mut self, args: &[&str]) -> anyhow::Result<Reply> {
            self.calls
                .push(args.iter().map(|s| s.to_string()).collect());
            if self.fail == Some(args[0]) {
                self.fail = None;
                return Ok(Reply {
                    code: 1,
                    output: "test failure".into(),
                });
            }
            let code = match args[0] {
                "print" if args[1].contains(LABEL) && !self.loaded => 113,
                "bootout" => {
                    self.loaded = false;
                    0
                }
                "bootstrap" => {
                    self.loaded = true;
                    0
                }
                _ => 0,
            };
            Ok(Reply {
                code,
                output: "state = running\npid = 42".into(),
            })
        }
    }
    fn run(action: Action, paths: &Paths, fake: &mut Fake) -> anyhow::Result<String> {
        manage(
            action,
            paths,
            Path::new("/Users/test/a b/mamo"),
            "gui/501",
            fake,
        )
    }
    #[test]
    fn xml_paths_are_escaped_and_program_is_not_a_shell_command() {
        let text = plist(Path::new("/Users/A & B/<mamo>'\""), Path::new("/tmp/log")).unwrap();
        assert!(text.contains("A &amp; B/&lt;mamo&gt;&apos;&quot;"));
        assert!(text.contains("<string>--menubar</string>"));
        assert!(text.contains("<key>KeepAlive</key><false/>"));
        assert!(!text.contains("/bin/sh"));
        assert!(plist(Path::new("/bad\npath"), Path::new("/tmp/log")).is_err());
        assert!(Paths::new(Path::new("relative")).is_err());
    }
    #[test]
    fn enable_is_repeatable_and_disable_removes_only_managed_file() {
        let home = tempfile::tempdir().unwrap();
        let paths = Paths::new(home.path()).unwrap();
        let mut fake = Fake::default();
        run(Action::Enable, &paths, &mut fake).unwrap();
        let content = fs::read_to_string(&paths.file).unwrap();
        assert!(content.contains("/Users/test/a b/mamo"));
        assert!(fake.loaded);
        run(Action::Enable, &paths, &mut fake).unwrap();
        assert!(fake.loaded);
        assert!(fake.calls.iter().any(|call| call[0] == "bootout"));
        assert!(run(Action::Status, &paths, &mut fake)
            .unwrap()
            .contains("pid = 42"));
        run(Action::Disable, &paths, &mut fake).unwrap();
        assert!(!paths.file.exists());
        assert!(!fake.loaded);
        run(Action::Disable, &paths, &mut fake).unwrap();
        assert!(run(Action::Status, &paths, &mut fake)
            .unwrap()
            .contains("not installed"));
    }
    #[test]
    fn bootstrap_failure_restores_previous_file_and_job() {
        let home = tempfile::tempdir().unwrap();
        let paths = Paths::new(home.path()).unwrap();
        let mut fake = Fake::default();
        run(Action::Enable, &paths, &mut fake).unwrap();
        let old = fs::read_to_string(&paths.file)
            .unwrap()
            .replace("/Users/test/a b/mamo", "/Users/test/old/mamo");
        fs::write(&paths.file, &old).unwrap();
        fake.fail = Some("bootstrap");
        assert!(run(Action::Enable, &paths, &mut fake).is_err());
        assert_eq!(fs::read_to_string(&paths.file).unwrap(), old);
        assert!(fake.loaded);
    }
    #[test]
    fn status_is_read_only_and_activation_failure_preserves_live_job() {
        let home = tempfile::tempdir().unwrap();
        let paths = Paths::new(home.path()).unwrap();
        let mut fake = Fake::default();
        assert!(run(Action::Status, &paths, &mut fake)
            .unwrap()
            .contains("not installed"));
        assert!(!home.path().join("Library").exists());
        run(Action::Enable, &paths, &mut fake).unwrap();
        let old = fs::read_to_string(&paths.file).unwrap();
        fake.fail = Some("enable");
        assert!(run(Action::Enable, &paths, &mut fake).is_err());
        assert!(fake.loaded);
        assert_eq!(fs::read_to_string(&paths.file).unwrap(), old);
    }

    #[test]
    fn failed_first_enable_leaves_no_startup_file() {
        let home = tempfile::tempdir().unwrap();
        let paths = Paths::new(home.path()).unwrap();
        let mut fake = Fake {
            fail: Some("bootstrap"),
            ..Default::default()
        };
        assert!(run(Action::Enable, &paths, &mut fake).is_err());
        assert!(!paths.file.exists());
    }
    #[test]
    fn failed_inspection_or_bootout_does_not_remove_configuration() {
        let home = tempfile::tempdir().unwrap();
        let paths = Paths::new(home.path()).unwrap();
        let mut fake = Fake::default();
        run(Action::Enable, &paths, &mut fake).unwrap();
        let original = fs::read_to_string(&paths.file).unwrap();
        fake.fail = Some("print");
        assert!(run(Action::Disable, &paths, &mut fake).is_err());
        fake.fail = Some("bootout");
        assert!(run(Action::Disable, &paths, &mut fake).is_err());
        assert_eq!(fs::read_to_string(&paths.file).unwrap(), original);
    }
    #[test]
    fn unrelated_files_and_symlinks_are_not_overwritten() {
        let home = tempfile::tempdir().unwrap();
        let paths = Paths::new(home.path()).unwrap();
        fs::create_dir_all(paths.file.parent().unwrap()).unwrap();
        fs::write(&paths.file, "user file").unwrap();
        let mut fake = Fake::default();
        assert!(run(Action::Enable, &paths, &mut fake).is_err());
        assert!(run(Action::Disable, &paths, &mut fake).is_err());
        assert_eq!(fs::read_to_string(&paths.file).unwrap(), "user file");
        fs::remove_file(&paths.file).unwrap();
        let other = home.path().join("other");
        fs::write(&other, "unrelated").unwrap();
        std::os::unix::fs::symlink(&other, &paths.file).unwrap();
        assert!(run(Action::Enable, &paths, &mut fake).is_err());
        assert_eq!(fs::read_to_string(other).unwrap(), "unrelated");
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn launchagent_is_valid_apple_plist() {
        let home = tempfile::tempdir().unwrap();
        let file = home.path().join("test.plist");
        fs::write(
            &file,
            plist(Path::new("/Users/A & B/mamo"), Path::new("/tmp/mamo.log")).unwrap(),
        )
        .unwrap();
        assert!(std::process::Command::new("/usr/bin/plutil")
            .arg("-lint")
            .arg(&file)
            .status()
            .unwrap()
            .success());
    }
}
