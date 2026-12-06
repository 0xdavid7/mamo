//! Interactive-only process context. Never serialized with metric snapshots.
use crate::metrics::{clean, Process};

pub type Identity = (u32, u64);

#[derive(Clone, Default, Debug)]
pub struct Context {
    pub parent: Option<Identity>,
    pub parent_name: Option<String>,
    pub executable: Option<String>,
    pub arguments: Vec<String>,
    pub directory: Option<String>,
}

fn optional(value: String) -> Option<String> {
    (!value.is_empty()).then(|| clean(&value))
}

impl Context {
    pub fn collect(process: &sysinfo::Process, system: &sysinfo::System) -> Self {
        let parent = process.parent().and_then(|pid| system.process(pid));
        Self {
            parent: parent.map(|p| (p.pid().as_u32(), p.start_time())),
            parent_name: parent.and_then(|p| optional(p.name().to_string_lossy().into_owned())),
            executable: process
                .exe()
                .and_then(|p| optional(p.to_string_lossy().into_owned())),
            arguments: process
                .cmd()
                .iter()
                .map(|s| clean(&s.to_string_lossy()))
                .collect(),
            directory: process
                .cwd()
                .and_then(|p| optional(p.to_string_lossy().into_owned())),
        }
    }

    pub fn command(&self) -> String {
        if self.arguments.is_empty() {
            "Unknown".into()
        } else {
            // Debug quoting preserves argument boundaries and escapes embedded quotes.
            self.arguments
                .iter()
                .map(|s| format!("{s:?}"))
                .collect::<Vec<_>>()
                .join(" ")
        }
    }
}

pub fn identity(process: &Process) -> Identity {
    (process.pid, process.start_time)
}

pub fn known(value: &Option<String>) -> &str {
    value.as_deref().unwrap_or("Unknown")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Application,
    Development,
    Service,
    Unknown,
}

impl Category {
    pub fn label(self) -> &'static str {
        match self {
            Self::Application => "Application hint",
            Self::Development => "Development hint",
            Self::Service => "Background service hint",
            Self::Unknown => "Unidentified",
        }
    }
}

pub fn recognition(p: &Process) -> (Category, String) {
    let executable = p
        .context
        .executable
        .as_deref()
        .and_then(|s| s.rsplit('/').next())
        .unwrap_or(&p.name)
        .to_ascii_lowercase();
    let result = recognize_name(&executable, &p.name);
    if result.0 == Category::Unknown {
        recognize_name(&p.name.to_ascii_lowercase(), &p.name)
    } else {
        result
    }
}

fn recognize_name(name: &str, raw: &str) -> (Category, String) {
    let app = match name {
        "firefox" | "firefox-bin" => Some("Firefox"),
        "chrome" | "google chrome" | "chromium" | "chromium-browser" => Some("Chromium / Chrome"),
        "code" | "code-insiders" | "electron" => Some("Editor / Electron app"),
        "safari" => Some("Safari"),
        _ => None,
    };
    if let Some(label) = app {
        return (Category::Application, label.into());
    }
    let development = [
        "node", "nodejs", "npm", "npx", "python", "python3", "java", "cargo", "rustc", "go",
        "ruby", "deno", "bun", "pi", "codex",
    ];
    if development.contains(&name)
        || (name.starts_with("python3.") && name[8..].chars().all(|c| c.is_ascii_digit()))
    {
        return (Category::Development, format!("Development · {raw}"));
    }
    if [
        "systemd",
        "launchd",
        "dbus-daemon",
        "dbus-broker",
        "pipewire",
        "pipewire-pulse",
        "wireplumber",
        "pulseaudio",
        "gnome-shell",
        "kwin_wayland",
        "plasmashell",
        "networkmanager",
        "tailscaled",
        "sshd",
        "gnome-keyring-daemon",
        "windowserver",
        "loginwindow",
    ]
    .contains(&name)
    {
        return (Category::Service, format!("Background · {raw}"));
    }
    (Category::Unknown, raw.into())
}

/// Compact recognizable context; category hints are displayed separately.
pub fn task_label(p: &Process) -> String {
    let (category, label) = recognition(p);
    if category != Category::Development {
        return label;
    }
    let mut label = p.name.clone();
    if let Some(directory) = &p.context.directory {
        label.push_str(&format!(
            " · {}",
            directory
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .filter(|s| !s.is_empty())
                .unwrap_or("/")
        ));
    }
    if p.context.arguments.len() > 1 {
        label.push_str(&format!(
            " · {}",
            p.context.arguments[1..]
                .join(" ")
                .chars()
                .take(80)
                .collect::<String>()
        ));
    }
    label
}

pub fn matches(p: &Process, query: &str) -> bool {
    if query.is_empty() {
        return true;
    }
    let query = query.to_lowercase();
    let (_, label) = recognition(p);
    [
        p.name.as_str(),
        label.as_str(),
        p.context.executable.as_deref().unwrap_or(""),
        p.context.directory.as_deref().unwrap_or(""),
    ]
    .iter()
    .any(|s| s.to_lowercase().contains(&query))
        || p.context
            .arguments
            .iter()
            .any(|s| s.to_lowercase().contains(&query))
        || p.context.command().to_lowercase().contains(&query)
        || p.pid.to_string().contains(&query)
}

pub fn age(p: &Process, timestamp: u64) -> String {
    if p.start_time == 0 || p.start_time > timestamp {
        return "Unknown".into();
    }
    let seconds = timestamp - p.start_time;
    if seconds >= 86400 {
        format!("{}d {}h", seconds / 86400, seconds % 86400 / 3600)
    } else if seconds >= 3600 {
        format!("{}h {}m", seconds / 3600, seconds % 3600 / 60)
    } else {
        format!("{}m {}s", seconds / 60, seconds % 60)
    }
}

pub fn details(p: &Process, timestamp: u64) -> String {
    let (category, label) = recognition(p);
    let parent = p
        .context
        .parent
        .map(|(pid, _)| format!("{} (PID {pid})", known(&p.context.parent_name)))
        .unwrap_or_else(|| "Unknown".into());
    format!("{label}\n{} · executable/name-based, not a safety verdict\nProcess: {} · PID {} · Owner: {}\nCPU: {:.1}% · RAM (RSS): {} · Status: {}\nRunning for: {}\nExecutable: {}\nCommand: {}\nDirectory / project context: {}\nParent: {}\n\n{}\n\nSnapshot context (timestamp {}); the process may have changed or exited. Commands and directories may contain sensitive information. CPU can exceed 100% across cores.\n\nOnly stop recognized work you no longer need. Save work and prefer the app's normal Quit action.",
        category.label(), p.name, p.pid, p.user, p.cpu, crate::ui::human(p.memory as f64), p.status, age(p, timestamp), known(&p.context.executable), p.context.command(), known(&p.context.directory), parent, crate::control::guidance(&p.name), timestamp)
}

#[derive(Clone, Debug)]
pub struct Group {
    pub key: Identity,
    pub label: String,
    pub category: Category,
    pub members: Vec<Process>,
    pub cpu: f32,
    pub memory: u64,
}

fn boundary(p: &Process) -> bool {
    let name = p
        .context
        .executable
        .as_deref()
        .and_then(|s| s.rsplit('/').next())
        .unwrap_or(&p.name);
    [
        "sh", "bash", "zsh", "fish", "dash", "nu", "systemd", "launchd",
    ]
    .contains(&name)
        || [
            "sh", "bash", "zsh", "fish", "dash", "nu", "systemd", "launchd",
        ]
        .contains(&p.name.as_str())
        || recognition(p).0 == Category::Service
}

/// Group only verified ancestry through recognized app/task parents. A missing
/// parent, user boundary, shell/service, cwd boundary or cycle stops inference.
pub fn groups(processes: &[Process], memory_sort: bool) -> Vec<Group> {
    use std::collections::{BTreeMap, HashMap, HashSet};
    let by_id: HashMap<_, _> = processes.iter().map(|p| (identity(p), p)).collect();
    let mut result = BTreeMap::<Identity, Group>::new();
    for p in processes {
        let mut root = p;
        let mut seen = HashSet::from([identity(p)]);
        while !boundary(root) {
            let Some(parent) = root.context.parent.and_then(|key| by_id.get(&key).copied()) else {
                break;
            };
            if !seen.insert(identity(parent)) {
                root = p;
                break;
            }
            let category = recognition(parent).0;
            if parent.user != p.user
                || parent.start_time == 0
                || root.start_time == 0
                || parent.start_time > root.start_time
                || boundary(parent)
                || ![Category::Application, Category::Development].contains(&category)
            {
                break;
            }
            if category == Category::Development
                && recognition(root).0 == Category::Development
                && matches!((&parent.context.directory, &root.context.directory), (Some(a), Some(b)) if a != b)
            {
                break;
            }
            root = parent;
        }
        let key = identity(root);
        let group = result.entry(key).or_insert_with(|| {
            let category = recognition(root).0;
            let label = task_label(root);
            Group {
                key,
                label,
                category,
                members: Vec::new(),
                cpu: 0.0,
                memory: 0,
            }
        });
        group.cpu += p.cpu;
        group.memory = group.memory.saturating_add(p.memory);
        group.members.push(p.clone());
    }
    let mut groups = result.into_values().collect::<Vec<_>>();
    for group in &mut groups {
        group.members.sort_by(|a, b| compare(a, b, memory_sort));
    }
    groups.sort_by(|a, b| {
        if memory_sort {
            b.memory.cmp(&a.memory)
        } else {
            b.cpu.total_cmp(&a.cpu)
        }
        .then_with(|| a.key.cmp(&b.key))
    });
    groups
}

pub fn compare(a: &Process, b: &Process, memory_sort: bool) -> std::cmp::Ordering {
    if memory_sort {
        b.memory.cmp(&a.memory)
    } else {
        b.cpu.total_cmp(&a.cpu)
    }
    .then_with(|| identity(a).cmp(&identity(b)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(pid: u32, name: &str, parent: Option<Identity>, directory: &str) -> Process {
        Process {
            pid,
            start_time: 100,
            name: name.into(),
            user: "test".into(),
            cpu: 2.0,
            memory: 1024,
            context: Context {
                parent,
                directory: Some(directory.into()),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    #[test]
    fn groups_verified_ancestry_not_matching_names() {
        let processes = vec![
            fixture(10, "node", None, "/a"),
            fixture(20, "node", Some((10, 100)), "/a"),
            fixture(30, "helper", Some((20, 100)), "/a"),
            fixture(40, "node", None, "/a"), // same name/cwd is NOT evidence of a group
            fixture(50, "node", Some((10, 100)), "/b"), // different development job
            fixture(51, "node", Some((50, 100)), "/b"),
            fixture(60, "unknown", None, "/a"),
            fixture(61, "unknown", Some((60, 100)), "/a"),
            fixture(70, "node", Some((10, 99)), "/a"), // reused parent PID
            fixture(80, "bash", Some((10, 100)), "/a"),
            fixture(81, "node", Some((80, 100)), "/a"),
        ];
        let groups = groups(&processes, false);
        assert_eq!(groups.len(), 8);
        let app = groups.iter().find(|g| g.key == (10, 100)).unwrap();
        assert_eq!(
            app.members.iter().map(|p| p.pid).collect::<Vec<_>>(),
            [10, 20, 30]
        );
        assert_eq!(app.cpu, 6.0);
        assert_eq!(app.memory, 3072);
        assert!(app.label.contains("/a".trim_start_matches('/')));
        assert_eq!(
            groups
                .iter()
                .find(|g| g.key == (50, 100))
                .unwrap()
                .members
                .len(),
            2
        );
        assert!(groups
            .iter()
            .filter(|g| g.key.0 == 60 || g.key.0 == 61)
            .all(|g| g.category == Category::Unknown));
    }

    #[test]
    fn grouping_handles_missing_parents_cycles_and_user_boundaries() {
        let mut a = fixture(10, "node", Some((20, 100)), "/a");
        let b = fixture(20, "node", Some((10, 100)), "/a");
        assert_eq!(groups(&[a.clone(), b.clone()], false).len(), 2);
        a.context.parent = Some((999, 100));
        assert_eq!(groups(&[a.clone()], true)[0].key, (10, 100));
        a.context.parent = Some((20, 100));
        a.user = "other".into();
        assert_eq!(groups(&[a, b], false).len(), 2);
        let a = fixture(10, "pipewire", None, "/a");
        let b = fixture(20, "node", Some((10, 100)), "/a");
        assert_eq!(groups(&[a, b], false).len(), 2);
    }

    #[test]
    fn unknown_start_times_do_not_establish_ancestry() {
        let mut parent = fixture(10, "node", None, "/a");
        let mut child = fixture(20, "node", Some((10, 0)), "/a");
        parent.start_time = 0;
        child.start_time = 0;
        assert_eq!(groups(&[parent, child], false).len(), 2);
    }

    #[test]
    fn recognizes_raw_names_when_executables_are_wrapped() {
        let p = Process {
            name: "pipewire".into(),
            context: Context {
                executable: Some("/store/bin/.pipewire-wrapped".into()),
                ..Default::default()
            },
            ..Default::default()
        };
        assert_eq!(recognition(&p).0, Category::Service);
        let p = Process {
            name: "bash".into(),
            context: Context {
                executable: Some("/store/bin/.bash-wrapped".into()),
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(boundary(&p));
    }

    #[test]
    fn contextual_search_and_cautious_details() {
        let p = Process {
            pid: 123,
            name: "node".into(),
            start_time: 50,
            context: Context {
                executable: Some("/usr/bin/node".into()),
                arguments: vec!["node".into(), "server.js".into()],
                directory: Some("/work/mamo".into()),
                ..Default::default()
            },
            ..Default::default()
        };
        for query in [
            "development",
            "NODE",
            "server.js",
            "mamo",
            "123",
            "/usr/bin",
        ] {
            assert!(matches(&p, query), "{query}");
        }
        assert!(!matches(&p, "firefox"));
        assert_eq!(age(&p, 125), "1m 15s");
        assert_eq!(age(&p, 20), "Unknown");
        let text = details(&p, 125);
        assert!(text.contains("Parent: Unknown"));
        assert!(text.contains("not a safety verdict"));
        assert!(text.contains("command and parent"));
        assert_eq!(
            recognition(&Process {
                name: "unfamiliar".into(),
                ..Default::default()
            })
            .0,
            Category::Unknown
        );
    }

    #[test]
    fn unavailable_context_and_sanitization() {
        let context = Context::default();
        assert_eq!(context.command(), "Unknown");
        assert_eq!(known(&context.directory), "Unknown");
        assert_eq!(optional(String::new()), None);
        assert_eq!(optional("path\n\x1b".into()).as_deref(), Some("path??"));
    }

    #[test]
    fn collects_own_context_without_serializing_it() {
        let system = sysinfo::System::new_all();
        let own = system
            .process(sysinfo::Pid::from_u32(std::process::id()))
            .unwrap();
        let context = Context::collect(own, &system);
        assert!(!context.arguments.is_empty());
        assert!(context
            .arguments
            .iter()
            .all(|s| !s.chars().any(char::is_control)));
        if let Some((pid, start)) = context.parent {
            let parent = system.process(sysinfo::Pid::from_u32(pid)).unwrap();
            assert_eq!(start, parent.start_time());
        }
        let p = Process {
            context,
            ..Default::default()
        };
        let json = serde_json::to_value(p).unwrap();
        let mut keys = json
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>();
        keys.sort();
        assert_eq!(
            keys,
            ["cpu", "memory", "name", "pid", "read", "status", "user", "write"]
        );
    }
}
