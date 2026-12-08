//! Explicit self-update from official HTTPS releases, reusing the embedded
//! checksum-verified installer. Never download or execute a remote shell script.
use anyhow::{bail, Context, Result};
use std::{
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

const REPOSITORY: &str = "0xdavid7/mamo";
const INSTALLER: &str = include_str!("../install.sh");

fn version(value: &str) -> Result<(u64, u64, u64)> {
    let fields = value
        .strip_prefix('v')
        .unwrap_or(value)
        .split('.')
        .collect::<Vec<_>>();
    if fields.len() != 3
        || fields.iter().any(|s| {
            s.is_empty()
                || (s.len() > 1 && s.starts_with('0'))
                || !s.bytes().all(|b| b.is_ascii_digit())
        })
    {
        bail!("Expected a stable release version, got {value:?}");
    }
    Ok((fields[0].parse()?, fields[1].parse()?, fields[2].parse()?))
}

fn release_tag(url: &str) -> Result<&str> {
    let tag = url
        .trim()
        .strip_prefix("https://github.com/0xdavid7/mamo/releases/tag/")
        .context(
            "No published official release found; check your network and GitHub availability",
        )?;
    if !tag.starts_with('v') {
        bail!("Unexpected release tag {tag:?}");
    }
    version(tag)?;
    Ok(tag)
}

fn install_directory(executable: &Path) -> Result<PathBuf> {
    let path = executable
        .canonicalize()
        .context("Cannot resolve the installed executable")?;
    if path.file_name().and_then(|s| s.to_str()) != Some("mamo") {
        bail!("Self-update requires an executable named mamo. Reinstall using the official installer instead.");
    }
    if path.starts_with("/nix/store")
        || path.starts_with("/opt/local")
        || path.starts_with("/snap")
        || path.starts_with("/usr/bin")
        || path.starts_with("/usr/sbin")
        || path
            .components()
            .any(|c| c.as_os_str() == "Cellar" || c.as_os_str() == "Caskroom")
    {
        bail!("This looks like a package-managed installation. Update mamo using that package manager instead.");
    }
    Ok(path
        .parent()
        .context("Executable has no installation directory")?
        .to_owned())
}

fn installer(directory: &Path, tag: &str) -> Command {
    let mut command = Command::new("/bin/sh");
    command
        .arg("-c")
        .arg(INSTALLER)
        .arg("mamo-update")
        // Explicit values prevent unrelated installer environment overrides from
        // redirecting a self-update to another repository, version, or directory.
        .env("MAMO_REPO", REPOSITORY)
        .env("VERSION", tag)
        .env("INSTALL_DIR", directory);
    command
}

pub fn run() -> Result<()> {
    println!(
        "Checking for updates (installed v{})…",
        env!("CARGO_PKG_VERSION")
    );
    let resolved = crate::metrics::command_output(
        "curl",
        &[
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--tlsv1.2",
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--retry",
            "3",
            "--connect-timeout",
            "15",
            "--max-time",
            "60",
            "--output",
            "/dev/null",
            "--write-out",
            "%{url_effective}",
            "https://github.com/0xdavid7/mamo/releases/latest",
        ],
        Duration::from_secs(75),
    )
    .map_err(|e| {
        anyhow::anyhow!("Cannot check for updates: {e}. Requires curl and access to github.com.")
    })?;
    let tag = release_tag(&resolved)?;
    if version(tag)? <= version(env!("CARGO_PKG_VERSION"))? {
        println!(
            "mamo v{} is up to date (latest release: {tag}).",
            env!("CARGO_PKG_VERSION")
        );
        return Ok(());
    }
    let directory = install_directory(
        &std::env::current_exe().context("Cannot locate the running executable")?,
    )?;
    println!("Updating to {tag} in {}…", directory.display());
    let status = installer(&directory, tag)
        .status()
        .context("Could not start the embedded installer (/bin/sh)")?;
    if !status.success() {
        bail!("Update failed. The installer keeps the existing binary until verified atomic replacement succeeds. Check network access, required tools, and write permission; no sudo is invoked.");
    }
    println!("Update complete. Run mamo again to use {tag}.");
    #[cfg(target_os = "macos")]
    println!("A menu-bar monitor already running keeps the old version until restarted. If login startup is enabled, run mamo startup to restart it now.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_version_ordering_and_strict_official_urls() {
        assert!(version("v0.10.0").unwrap() > version("0.9.99").unwrap());
        for bad in [
            "v01.2.3",
            "1.2",
            "1.2.3.4",
            "1.2.3-beta",
            "1.2.3/evil",
            "1.2.3?x",
            "1.2.-3",
            "18446744073709551616.0.0",
        ] {
            assert!(version(bad).is_err(), "{bad}");
        }
        assert_eq!(
            release_tag("https://github.com/0xdavid7/mamo/releases/tag/v0.4.0\n").unwrap(),
            "v0.4.0"
        );
        for bad in [
            "https://github.com/evil/mamo/releases/tag/v0.4.0",
            "http://github.com/0xdavid7/mamo/releases/tag/v0.4.0",
            "https://github.com/0xdavid7/mamo/releases",
            "https://github.com/0xdavid7/mamo/releases/tag/v0.4.0/extra",
        ] {
            assert!(release_tag(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn targets_actual_install_directory_and_rejects_renamed_binary() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("custom install");
        std::fs::create_dir(&bin).unwrap();
        let executable = bin.join("mamo");
        std::fs::write(&executable, b"original").unwrap();
        assert_eq!(
            install_directory(&executable).unwrap(),
            bin.canonicalize().unwrap()
        );
        let link = dir.path().join("mamo-link");
        std::os::unix::fs::symlink(&executable, &link).unwrap();
        assert_eq!(
            install_directory(&link).unwrap(),
            bin.canonicalize().unwrap()
        );
        let renamed = bin.join("different-name");
        std::fs::write(&renamed, b"original").unwrap();
        assert!(install_directory(&renamed).is_err());
    }

    #[test]
    fn refuses_recognized_package_managed_locations() {
        let dir = tempfile::tempdir().unwrap();
        let managed = dir.path().join("Cellar").join("mamo").join("bin");
        std::fs::create_dir_all(&managed).unwrap();
        let executable = managed.join("mamo");
        std::fs::write(&executable, b"original").unwrap();
        assert!(install_directory(&executable)
            .unwrap_err()
            .to_string()
            .contains("package manager"));
    }

    #[test]
    fn installer_pins_repository_version_and_destination() {
        let command = installer(Path::new("/custom install"), "v0.4.0");
        let env = command
            .get_envs()
            .map(|(k, v)| {
                (
                    k.to_string_lossy().into_owned(),
                    v.unwrap().to_string_lossy().into_owned(),
                )
            })
            .collect::<std::collections::BTreeMap<_, _>>();
        assert_eq!(env["MAMO_REPO"], REPOSITORY);
        assert_eq!(env["VERSION"], "v0.4.0");
        assert_eq!(env["INSTALL_DIR"], "/custom install");
        assert_eq!(command.get_program(), "/bin/sh");
        assert_eq!(command.get_args().nth(1).unwrap(), INSTALLER);
    }
}
