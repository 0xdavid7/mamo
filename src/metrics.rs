use serde::Serialize;
use std::{
    collections::BTreeMap,
    fs::File,
    io::{Read, Seek, SeekFrom},
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use sysinfo::{Components, Disks, Networks, System};
use wait_timeout::ChildExt;

#[derive(Clone, Default, Serialize)]
pub struct Snapshot {
    pub timestamp: u64,
    pub cpu: f32,
    pub cores: usize,
    pub memory_used: u64,
    pub memory_total: u64,
    pub swap_used: u64,
    pub swap_total: u64,
    pub disks: Vec<Disk>,
    pub battery: Option<Power>,
    pub temperatures: Vec<Temperature>,
    pub temperature_note: String,
    pub network: Vec<Network>,
    pub processes: Vec<Process>,
    pub containers: Containers,
}
#[derive(Clone, Serialize)]
pub struct Disk {
    pub mount: String,
    pub used: u64,
    pub total: u64,
    pub percent: f64,
}
#[derive(Clone, Serialize)]
pub struct Power {
    pub percent: f32,
    pub state: String,
    pub seconds_left: Option<f32>,
}
#[derive(Clone, Serialize)]
pub struct Temperature {
    pub name: String,
    pub celsius: f32,
}
#[derive(Clone, Serialize)]
pub struct Network {
    pub name: String,
    pub received: f64,
    pub sent: f64,
    pub total_received: u64,
    pub total_sent: u64,
    pub addresses: Vec<String>,
}
#[derive(Clone, Default, Debug, Serialize)]
pub struct Process {
    #[serde(skip_serializing)]
    pub context: crate::process::Context,
    pub pid: u32,
    #[serde(skip_serializing)]
    pub start_time: u64,
    pub user: String,
    pub name: String,
    pub cpu: f32,
    pub memory: u64,
    pub status: String,
    pub read: f64,
    pub write: f64,
}
#[derive(Clone, Default, Serialize)]
pub struct Containers {
    pub rows: Vec<Container>,
    pub note: String,
}
#[derive(Clone, Serialize)]
pub struct Container {
    pub engine: String,
    pub id: String,
    pub name: String,
    pub image: String,
    pub status: String,
}

pub fn percent(used: u64, total: u64) -> f64 {
    if total == 0 {
        0.0
    } else {
        (used as f64 / total as f64 * 100.0).clamp(0.0, 100.0)
    }
}
pub fn regular_user(uid: u32, current: u32, all: bool) -> bool {
    if !all {
        return uid == current;
    }
    let minimum = if cfg!(target_os = "macos") { 500 } else { 1000 };
    (minimum..65534).contains(&uid)
}
pub fn clean(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { '?' } else { c })
        .collect()
}

pub struct Collector {
    system: System,
    disks: Disks,
    networks: Networks,
    components: Components,
    battery: Option<battery::Manager>,
    previous: Instant,
    all_users: bool,
}
impl Collector {
    pub fn new(all_users: bool) -> Self {
        Self {
            system: System::new(),
            disks: Disks::new_with_refreshed_list(),
            networks: Networks::new_with_refreshed_list(),
            components: Components::new_with_refreshed_list(),
            battery: battery::Manager::new().ok(),
            previous: Instant::now(),
            all_users,
        }
    }
    pub fn collect(&mut self, containers: Containers) -> Snapshot {
        self.system.refresh_specifics(
            sysinfo::RefreshKind::everything().with_processes(
                sysinfo::ProcessRefreshKind::everything()
                    .without_environ()
                    .without_root()
                    .with_cmd(sysinfo::UpdateKind::Always)
                    .with_exe(sysinfo::UpdateKind::Always)
                    .with_cwd(sysinfo::UpdateKind::Always),
            ),
        );
        self.disks.refresh(true);
        self.networks.refresh(true);
        self.components.refresh(true);
        let now = Instant::now();
        let elapsed = now.duration_since(self.previous).as_secs_f64().max(0.001);
        self.previous = now;
        let mut addresses: BTreeMap<String, Vec<String>> = BTreeMap::new();
        if let Ok(interfaces) = if_addrs::get_if_addrs() {
            for interface in interfaces {
                addresses
                    .entry(interface.name.clone())
                    .or_default()
                    .push(interface.ip().to_string());
            }
        }
        let mut network: Vec<_> = self
            .networks
            .iter()
            .filter(|(name, _)| *name != "lo" && *name != "lo0")
            .filter(|(name, _)| addresses.contains_key(*name))
            .map(|(name, data)| Network {
                name: name.clone(),
                received: data.received() as f64 / elapsed,
                sent: data.transmitted() as f64 / elapsed,
                total_received: data.total_received(),
                total_sent: data.total_transmitted(),
                addresses: addresses.get(name).cloned().unwrap_or_default(),
            })
            .collect();
        network.sort_by(|a, b| (b.received + b.sent).total_cmp(&(a.received + a.sent)));
        // getuid is read-only and has no pointer or ownership requirements.
        let current_uid = unsafe { libc::getuid() };
        let users = sysinfo::Users::new_with_refreshed_list();
        let processes = self
            .system
            .processes()
            .iter()
            .filter_map(|(pid, p)| {
                // sysinfo also exposes Linux tasks; do not count threads as processes.
                if p.thread_kind().is_some() {
                    return None;
                }
                let uid = p.user_id()?;
                let number = **uid;
                if !regular_user(number, current_uid, self.all_users) {
                    return None;
                }
                let io = p.disk_usage();
                Some(Process {
                    context: crate::process::Context::collect(p, &self.system),
                    pid: pid.as_u32(),
                    start_time: p.start_time(),
                    user: users
                        .get_user_by_id(uid)
                        .map(|u| u.name().to_owned())
                        .unwrap_or_else(|| number.to_string()),
                    name: clean(&p.name().to_string_lossy()),
                    cpu: p.cpu_usage(),
                    memory: p.memory(),
                    status: p.status().to_string(),
                    read: io.read_bytes as f64 / elapsed,
                    write: io.written_bytes as f64 / elapsed,
                })
            })
            .collect();
        let disks = self
            .disks
            .iter()
            .filter(|d| {
                d.total_space() > 0
                    && !["squashfs", "iso9660", "udf", "romfs"]
                        .contains(&d.file_system().to_string_lossy().as_ref())
            })
            .map(|d| {
                let total = d.total_space();
                let used = total.saturating_sub(d.available_space());
                Disk {
                    mount: clean(&d.mount_point().to_string_lossy()),
                    used,
                    total,
                    percent: percent(used, total),
                }
            })
            .collect();
        let mut temperatures: Vec<_> = self
            .components
            .iter()
            .filter_map(|c| {
                c.temperature()
                    .filter(|v| v.is_finite())
                    .map(|celsius| Temperature {
                        name: clean(c.label()),
                        celsius,
                    })
            })
            .collect();
        temperatures.sort_by(|a, b| b.celsius.total_cmp(&a.celsius));
        let temperature_note = if temperatures.is_empty() {
            if cfg!(target_os = "macos") {
                "Unavailable: hardware/OS did not expose supported sensors"
            } else {
                "Unavailable: no readable hardware sensors"
            }
        } else {
            ""
        }
        .to_string();
        let battery = self
            .battery
            .as_ref()
            .and_then(|manager| manager.batteries().ok())
            .and_then(|mut batteries| batteries.find_map(Result::ok))
            .map(|b| Power {
                percent: b.state_of_charge().value * 100.0,
                state: match b.state() {
                    battery::State::Charging => "AC / charging",
                    battery::State::Full => "AC / full",
                    battery::State::Discharging => "On battery / discharging",
                    battery::State::Empty => "Empty",
                    _ => "Idle / power state unknown",
                }
                .to_string(),
                seconds_left: b.time_to_empty().map(|t| t.value),
            });
        Snapshot {
            timestamp: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            cpu: self.system.global_cpu_usage(),
            cores: self.system.cpus().len(),
            memory_used: self.system.used_memory(),
            memory_total: self.system.total_memory(),
            swap_used: self.system.used_swap(),
            swap_total: self.system.total_swap(),
            disks,
            battery,
            temperatures,
            temperature_note,
            network,
            processes,
            containers,
        }
    }
}

// Files instead of pipes: a verbose child cannot block on a full stdout/stderr pipe.
// A timeout always kills and reaps the direct child. No shell or sudo is involved.
pub fn command_output(program: &str, args: &[&str], timeout: Duration) -> Result<String, String> {
    let mut stdout = tempfile::tempfile().map_err(|e| e.to_string())?;
    let mut stderr = tempfile::tempfile().map_err(|e| e.to_string())?;
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(stdout.try_clone().map_err(|e| e.to_string())?)
        .stderr(stderr.try_clone().map_err(|e| e.to_string())?)
        .spawn()
        .map_err(|e| e.to_string())?;
    let status = match child.wait_timeout(timeout) {
        Ok(Some(status)) => status,
        result => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(match result {
                Ok(None) => "timed out".into(),
                Err(e) => e.to_string(),
                _ => unreachable!(),
            });
        }
    };
    fn read(file: &mut File) -> Result<String, String> {
        file.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
        let mut bytes = Vec::new();
        file.take(256 * 1024)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }
    if status.success() {
        read(&mut stdout)
    } else {
        Err(clean(
            &read(&mut stderr)?
                .lines()
                .next()
                .unwrap_or("engine not accessible")
                .chars()
                .take(180)
                .collect::<String>(),
        ))
    }
}
pub fn parse_containers(engine: &str, output: &str) -> Vec<Container> {
    output
        .lines()
        .filter_map(|line| {
            let fields: Vec<_> = line.splitn(4, '\t').collect();
            if fields.len() != 4 {
                return None;
            }
            Some(Container {
                engine: engine.into(),
                id: clean(fields[0]),
                name: clean(fields[1]),
                image: clean(fields[2]),
                status: clean(fields[3]),
            })
        })
        .collect()
}
pub fn check_containers() -> Containers {
    let mut state = Containers::default();
    let mut notes = Vec::new();
    for engine in ["docker", "podman"] {
        match command_output(
            engine,
            &[
                "ps",
                "--format",
                "{{.ID}}\t{{.Names}}\t{{.Image}}\t{{.Status}}",
            ],
            Duration::from_secs(2),
        ) {
            Ok(output) => {
                state.rows.extend(parse_containers(engine, &output));
                notes.push(format!("{engine}: connected"));
            }
            Err(error) => notes.push(format!("{engine}: {error}")),
        }
    }
    state.note = notes.join("; ");
    state
}
pub fn container_worker(
    enabled: bool,
    stop: Arc<std::sync::atomic::AtomicBool>,
) -> (Arc<Mutex<Containers>>, thread::JoinHandle<()>) {
    use std::sync::atomic::Ordering;
    let state = Arc::new(Mutex::new(Containers {
        rows: vec![],
        note: if enabled {
            "Checking engines…"
        } else {
            "Disabled"
        }
        .into(),
    }));
    let shared = state.clone();
    let worker = thread::spawn(move || {
        if !enabled {
            return;
        }
        while !stop.load(Ordering::Relaxed) {
            let result = check_containers();
            *shared.lock().unwrap() = result;
            // park_timeout allows shutdown to wake this timer immediately.
            thread::park_timeout(Duration::from_secs(5));
        }
    });
    (state, worker)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn percentages() {
        assert_eq!(percent(1, 4), 25.0);
        assert_eq!(percent(0, 0), 0.0);
    }
    #[test]
    fn filters() {
        assert!(regular_user(1001, 1001, false));
        assert!(!regular_user(0, 1001, true));
        assert!(!regular_user(65534, 1001, true));
        assert!(regular_user(1001, 1002, true));
    }
    #[test]
    fn sanitizes() {
        assert_eq!(clean("abc\x1b\n"), "abc??");
    }
    #[test]
    fn containers() {
        let rows = parse_containers("docker", "abc\tweb\tnginx\tUp 3 hours\ninvalid");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].name, "web");
    }
    #[test]
    fn command_success() {
        assert_eq!(
            command_output("/bin/echo", &["hello"], Duration::from_secs(1)).unwrap(),
            "hello\n"
        );
    }
    #[test]
    fn command_timeout() {
        assert!(
            command_output("/bin/sleep", &["5"], Duration::from_millis(20))
                .unwrap_err()
                .contains("timed out")
        );
    }
    #[test]
    fn live_snapshot() {
        let s = Collector::new(false).collect(Containers::default());
        assert!(s.memory_total > 0);
        assert!(s.cpu >= 0.0 && s.cpu <= 100.0);
        serde_json::to_string(&s).unwrap();
    }
}
