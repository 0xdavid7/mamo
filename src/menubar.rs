//! Native AppKit UI; only CPU, memory and disk counters are sampled here.
#[cfg(target_os = "macos")]
use crate::metrics::percent;
#[cfg(any(target_os = "macos", test))]
use crate::metrics::Disk;

#[cfg(any(target_os = "macos", test))]
fn system_disk(disks: &[Disk]) -> Option<&Disk> {
    // APFS volumes share capacity. Never sum them or select an external drive.
    ["/System/Volumes/Data", "/"]
        .iter()
        .find_map(|mount| disks.iter().find(|d| d.mount == *mount && d.total > 0))
}

#[cfg(any(target_os = "macos", test))]
fn shell_quote(path: &str) -> String {
    format!("'{}'", path.replace('\'', "'\\''"))
}

#[cfg(target_os = "macos")]
mod native {
    use super::*;
    use anyhow::{Context, Result};
    use std::{
        ffi::{c_void, CString},
        sync::{
            atomic::{AtomicBool, Ordering},
            Arc, Mutex,
        },
        thread,
        time::{Duration, Instant},
    };
    use sysinfo::{Disks, System};

    // Must match MamoReadings in menubar.m. Negative values mean unavailable.
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Readings {
        cpu: f64,
        ram: f64,
        ssd: f64,
    }
    impl Default for Readings {
        fn default() -> Self {
            Self {
                cpu: -1.0,
                ram: -1.0,
                ssd: -1.0,
            }
        }
    }

    extern "C" {
        fn mamo_menubar_run(
            context: *const c_void,
            read: extern "C" fn(*const c_void, *mut Readings),
            dashboard: *const std::ffi::c_char,
        );
    }

    extern "C" fn read(context: *const c_void, output: *mut Readings) {
        // AppKit calls synchronously on the main thread, only while run() owns
        // the Arc. No Rust panic or borrowed string crosses the C ABI.
        let shared = unsafe { &*context.cast::<Mutex<Readings>>() };
        let value = shared.lock().map(|v| *v).unwrap_or_default();
        unsafe {
            *output = value;
        }
    }

    pub fn run(interval: Duration) -> Result<()> {
        let executable = std::env::current_exe().context("locating Mamo executable")?;
        let path = executable
            .to_str()
            .context("executable path is not UTF-8")?;
        let dashboard = CString::new(format!("exec {}", shell_quote(path)))?;
        let shared = Arc::new(Mutex::new(Readings::default()));
        let output = shared.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let sampler = thread::spawn(move || {
            let mut system = System::new();
            let mut disks = Disks::new_with_refreshed_list();
            system.refresh_cpu_usage();
            thread::park_timeout(interval);
            while !stopping.load(Ordering::Relaxed) {
                let started = Instant::now();
                system.refresh_cpu_usage();
                system.refresh_memory();
                disks.refresh(true);
                let disks: Vec<_> = disks
                    .iter()
                    .map(|d| {
                        let total = d.total_space();
                        let used = total.saturating_sub(d.available_space());
                        Disk {
                            mount: d.mount_point().to_string_lossy().into_owned(),
                            used,
                            total,
                            percent: percent(used, total),
                        }
                    })
                    .collect();
                let readings = Readings {
                    cpu: f64::from(system.global_cpu_usage()),
                    ram: if system.total_memory() > 0 {
                        percent(system.used_memory(), system.total_memory())
                    } else {
                        -1.0
                    },
                    ssd: system_disk(&disks).map_or(-1.0, |d| d.percent),
                };
                if let Ok(mut value) = output.lock() {
                    *value = readings;
                }
                thread::park_timeout(
                    interval
                        .saturating_sub(started.elapsed())
                        .max(Duration::from_millis(20)),
                );
            }
        });
        // NSApplication must run on the main thread. The native side retains
        // neither the context nor dashboard string after returning.
        unsafe {
            mamo_menubar_run(Arc::as_ptr(&shared).cast(), read, dashboard.as_ptr());
        }
        stop.store(true, Ordering::Relaxed);
        sampler.thread().unpark();
        sampler
            .join()
            .map_err(|_| anyhow::anyhow!("menu bar sampler panicked"))?;
        Ok(())
    }
}

pub fn run(interval: std::time::Duration) -> anyhow::Result<()> {
    #[cfg(target_os = "macos")]
    {
        native::run(interval)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = interval;
        anyhow::bail!("--menubar is only supported on macOS");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn disk(mount: &str, total: u64) -> Disk {
        Disk {
            mount: mount.into(),
            used: 40,
            total,
            percent: 40.0,
        }
    }
    #[test]
    fn prefers_data_volume_without_summing_apfs() {
        let disks = [
            disk("/", 100),
            disk("/Volumes/External", 500),
            disk("/System/Volumes/Data", 100),
        ];
        assert_eq!(system_disk(&disks).unwrap().mount, "/System/Volumes/Data");
    }
    #[test]
    fn falls_back_to_root_and_ignores_unavailable_or_external_disks() {
        assert_eq!(system_disk(&[disk("/", 100)]).unwrap().mount, "/");
        assert!(system_disk(&[disk("/Volumes/External", 100), disk("/", 0)]).is_none());
        assert!(system_disk(&[]).is_none());
    }
    #[test]
    fn shell_paths_are_single_arguments() {
        assert_eq!(shell_quote("/a b/mamo"), "'/a b/mamo'");
        assert_eq!(shell_quote("/a'b/$(x)"), "'/a'\\''b/$(x)'");
    }
}
