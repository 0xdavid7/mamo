use crate::{
    explain,
    metrics::{clean, percent, Snapshot},
};
use ratatui::{
    layout::{Constraint, Layout},
    prelude::*,
    widgets::{Block, Borders, Paragraph},
};

#[derive(Default)]
pub struct App {
    pub page: usize,
    pub offset: usize,
    pub memory_sort: bool,
    pub paused: Option<Snapshot>,
    pub hide_notes: bool,
    pub selected: Option<crate::metrics::Process>,
    pub selection_delta: isize,
    pub review: Option<crate::control::Review>,
    pub message: String,
    pub review_scroll: u16,
    pub search: String,
    pub searching: bool,
    pub stop_requests: std::collections::HashSet<(u32, u64)>,
    pub details: Option<(crate::metrics::Process, u64)>,
    pub details_scroll: usize,
    pub individual: bool,
    pub advance_after_stop: bool,
    pub row_key: Option<crate::process_ui::RowKey>,
    pub expanded: std::collections::HashSet<crate::process::Identity>,
    pub group_membership:
        std::collections::HashMap<crate::process::Identity, crate::process::Identity>,
}
pub fn human(mut value: f64) -> String {
    for unit in ["B", "KiB", "MiB", "GiB", "TiB"] {
        if value.abs() < 1024.0 || unit == "TiB" {
            return format!("{value:.1}{unit}");
        }
        value /= 1024.0;
    }
    unreachable!()
}
fn heading(text: impl Into<String>) -> Line<'static> {
    Line::styled(text.into(), Style::default().fg(Color::Cyan).bold())
}
fn text(value: impl Into<String>) -> Line<'static> {
    Line::raw(clean(&value.into()))
}
// Wrap notes into physical rows so scrolling remains accurate at narrow sizes.
fn note(lines: &mut Vec<Line<'static>>, message: &str, width: u16) {
    let limit = width.saturating_sub(4).max(1) as usize;
    let mut row = String::new();
    for word in message.split_whitespace() {
        if !row.is_empty() && row.len() + word.len() + 1 > limit {
            lines.push(Line::styled(
                format!("  {row}"),
                Style::default().fg(Color::DarkGray),
            ));
            row.clear();
        }
        if !row.is_empty() {
            row.push(' ');
        }
        row.push_str(word);
    }
    if !row.is_empty() {
        lines.push(Line::styled(
            format!("  {row}"),
            Style::default().fg(Color::DarkGray),
        ));
    }
}

fn network_notes(lines: &mut Vec<Line<'static>>, width: u16) {
    note(
        lines,
        "Down arrow = received; up arrow = sent. KiB/s = 1,024 bytes/second, not bits/second.",
        width,
    );
    note(lines, "Rates are current traffic, not connection speed. VPN and physical interfaces may count the same traffic: do not add them together. 0 B/s means idle during this sample.", width);
    note(
        lines,
        explain::network_platform(std::env::consts::OS),
        width,
    );
}

// Reserve room for the labels so all overview meters share the same 0–100% track.
fn meter(label: String, value: f64, width: u16) -> Line<'static> {
    let track_width = width.saturating_sub(40) as usize;
    let filled = ((value / 100.0).clamp(0.0, 1.0) * track_width as f64).round() as usize;
    let color = if value >= 90.0 {
        Color::Yellow
    } else {
        Color::Green
    };
    Line::from(vec![
        Span::raw("["),
        Span::styled("█".repeat(filled), Style::default().fg(color)),
        Span::styled(
            "░".repeat(track_width - filled),
            Style::default().fg(Color::DarkGray),
        ),
        Span::raw(format!("] {label}")),
    ])
}
// Wrap even unbroken paths/commands, measuring terminal cell width rather than bytes.
fn wrapped_details(value: &str, width: u16) -> Vec<Line<'static>> {
    let width = width.max(1) as usize;
    let mut lines = Vec::new();
    for source in value.split('\n') {
        let mut row = String::new();
        let mut cells = 0;
        for ch in clean(source).chars() {
            let size = Span::raw(ch.to_string()).width();
            if cells + size > width && !row.is_empty() {
                lines.push(text(std::mem::take(&mut row)));
                cells = 0;
            }
            row.push(ch);
            cells += size;
        }
        lines.push(text(row));
    }
    lines
}

impl App {
    pub fn open_details(&mut self, timestamp: u64) {
        if let Some(p) = self.selected.clone() {
            self.details = Some((p, self.paused.as_ref().map_or(timestamp, |s| s.timestamp)));
            self.details_scroll = 0;
        }
    }

    pub fn details_key(&mut self, key: crossterm::event::KeyCode, height: u16) {
        use crossterm::event::KeyCode;
        match key {
            KeyCode::Esc | KeyCode::Enter | KeyCode::Char('d' | 'q') => self.details = None,
            KeyCode::Down | KeyCode::Char('j') => {
                self.details_scroll = self.details_scroll.saturating_add(1)
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.details_scroll = self.details_scroll.saturating_sub(1)
            }
            KeyCode::PageDown => {
                self.details_scroll = self
                    .details_scroll
                    .saturating_add(height.saturating_sub(6).max(1) as usize)
            }
            KeyCode::PageUp => {
                self.details_scroll = self
                    .details_scroll
                    .saturating_sub(height.saturating_sub(6).max(1) as usize)
            }
            KeyCode::Home => self.details_scroll = 0,
            _ => {}
        }
    }

    pub fn record_stop_request(&mut self, target: &crate::metrics::Process) {
        self.stop_requests.insert((target.pid, target.start_time));
        self.advance_after_stop = true;
        self.row_key = None;
        self.selected = None;
        self.selection_delta = 0;
    }

    pub fn set_search(&mut self, query: String) {
        self.search = query;
        self.advance_after_stop = false;
        self.row_key = None;
        self.selected = None;
        self.selection_delta = 0;
        self.offset = 0;
        self.message.clear();
    }

    pub fn edit_search(&mut self, key: crossterm::event::KeyCode) {
        use crossterm::event::KeyCode;
        let mut query = self.search.clone();
        match key {
            KeyCode::Enter => self.searching = false,
            KeyCode::Esc => {
                self.searching = false;
                query.clear();
            }
            KeyCode::Backspace => {
                query.pop();
            }
            KeyCode::Char(c) if !c.is_control() && query.chars().count() < 128 => query.push(c),
            _ => {}
        }
        if query != self.search {
            self.set_search(query);
        }
    }

    pub fn render(&mut self, frame: &mut Frame, snapshot: &Snapshot, scope: &str) {
        let frozen = self.paused.clone();
        let s = frozen.as_ref().unwrap_or(snapshot);
        let area = frame.area();
        let [header, body, footer] = Layout::vertical([
            Constraint::Length(3),
            Constraint::Min(0),
            Constraint::Length(1),
        ])
        .areas(area);
        let pages = ["Overview", "Processes", "Containers", "Network"];
        let tabs = pages
            .iter()
            .enumerate()
            .map(|(i, name)| format!("{}{} {name}", if i == self.page { "›" } else { " " }, i + 1))
            .collect::<Vec<_>>()
            .join("  ");
        let title = format!(
            "mamo · {} · {}{}",
            sysinfo::System::host_name().unwrap_or_default(),
            std::env::consts::OS,
            if self.paused.is_some() {
                " · PAUSED"
            } else {
                ""
            }
        );
        frame.render_widget(Paragraph::new(vec![heading(title), text(tabs)]), header);
        frame.render_widget(
            Paragraph::new(if self.searching {
                format!("Search context: {}▏ · Enter apply · Esc clear", self.search)
            } else if self.page == 1 {
                "/ search · ↑↓ select · Enter details · x stop · q quit".into()
            } else {
                "q quit · h notes · 1–4/Tab views · ↑↓ scroll · c/m sort · Space pause".into()
            })
            .style(Style::default().bg(Color::DarkGray)),
            footer,
        );
        if area.width < 60 || area.height < 16 {
            frame.render_widget(
                Paragraph::new("Resize terminal to at least 60 columns × 16 rows."),
                body,
            );
            return;
        }
        if s.timestamp == 0 {
            frame.render_widget(Paragraph::new("Collecting first sample…"), body);
            return;
        }
        if let Some(review) = &self.review {
            let lines = wrapped_details(&review.details, body.width.saturating_sub(2));
            let maximum = lines
                .len()
                .saturating_sub(body.height.saturating_sub(2) as usize);
            self.review_scroll = self
                .review_scroll
                .min(maximum.min(u16::MAX as usize) as u16);
            frame.render_widget(
                Paragraph::new(
                    lines
                        .into_iter()
                        .skip(self.review_scroll as usize)
                        .collect::<Vec<_>>(),
                )
                .block(Block::bordered().title("Stop? · y confirm · Esc cancel · ↑↓ scroll")),
                body,
            );
            frame.render_widget(
                Paragraph::new("y confirm individual stop · n/Esc cancel · ↑↓ scroll"),
                footer,
            );
            return;
        }
        if let Some((process, timestamp)) = &self.details {
            let lines = wrapped_details(
                &crate::process::details(process, *timestamp),
                body.width.saturating_sub(2),
            );
            let visible = body.height.saturating_sub(2) as usize;
            self.details_scroll = self.details_scroll.min(lines.len().saturating_sub(visible));
            frame.render_widget(
                Paragraph::new(
                    lines
                        .into_iter()
                        .skip(self.details_scroll)
                        .collect::<Vec<_>>(),
                )
                .block(Block::bordered().title("Details · read-only · ↑↓/Pg scroll · Esc back")),
                body,
            );
            frame.render_widget(
                Paragraph::new("↑↓/Pg scroll · Home top · Enter/Esc back · no stop here"),
                footer,
            );
            return;
        }
        self.stop_requests.retain(|&(pid, start_time)| {
            s.processes
                .iter()
                .any(|p| p.pid == pid && p.start_time == start_time)
        });
        let mut processes = s.processes.clone();
        processes.sort_by(|a, b| {
            if self.memory_sort {
                b.memory.cmp(&a.memory)
            } else {
                b.cpu.total_cmp(&a.cpu)
            }
            .then_with(|| a.pid.cmp(&b.pid))
        });
        if self.page == 1 {
            self.render_processes(frame, &processes, body, footer, scope);
            return;
        }
        let selected_row: Option<usize> = None;
        let mut lines = Vec::new();
        let content = if self.page == 0 {
            let [meters, content] =
                Layout::vertical([Constraint::Length(5), Constraint::Min(0)]).areas(body);
            let rows = Layout::vertical([Constraint::Length(1); 5]).split(meters);
            for (index, label, value) in [
                (
                    0,
                    format!("CPU {:.1}% · {} logical cores", s.cpu, s.cores),
                    s.cpu as f64,
                ),
                (
                    1,
                    format!(
                        "RAM {:.1}% · {} / {}",
                        percent(s.memory_used, s.memory_total),
                        human(s.memory_used as f64),
                        human(s.memory_total as f64)
                    ),
                    percent(s.memory_used, s.memory_total),
                ),
                (
                    2,
                    format!(
                        "Swap {:.1}% · {} / {}",
                        percent(s.swap_used, s.swap_total),
                        human(s.swap_used as f64),
                        human(s.swap_total as f64)
                    ),
                    percent(s.swap_used, s.swap_total),
                ),
            ] {
                frame.render_widget(
                    Paragraph::new(meter(label, value, rows[index].width)),
                    rows[index],
                );
            }
            let power = s
                .battery
                .as_ref()
                .map(|b| {
                    format!(
                        "Battery {:.1}% · {}{}",
                        b.percent,
                        b.state,
                        b.seconds_left
                            .map(|v| format!(
                                " · ~{}h {}m left",
                                v as u64 / 3600,
                                v as u64 % 3600 / 60
                            ))
                            .unwrap_or_default()
                    )
                })
                .unwrap_or_else(|| "Power: no readable battery; AC state unavailable".into());
            frame.render_widget(Paragraph::new(power), rows[3]);
            lines.push(heading("STORAGE · space used, not SSD wear"));
            for d in &s.disks {
                lines.push(text(format!(
                    "{:5.1}%  {} / {}  {}",
                    d.percent,
                    human(d.used as f64),
                    human(d.total as f64),
                    d.mount
                )));
            }
            let read: f64 = s.processes.iter().map(|p| p.read).sum();
            let write: f64 = s.processes.iter().map(|p| p.write).sum();
            lines.push(text(format!(
                "User process disk I/O: read {}/s · write {}/s",
                human(read),
                human(write)
            )));
            lines.push(heading("TEMPERATURE · h toggles explanations"));
            let note_width = content.width.saturating_sub(2);
            if !self.hide_notes {
                note(&mut lines, "Degrees Celsius, hottest first. These are separate sensors, not whole-machine temperatures or a health verdict; limits depend on the component.", note_width);
                note(
                    &mut lines,
                    explain::temperature_platform(std::env::consts::OS),
                    note_width,
                );
            }
            if s.temperatures.is_empty() {
                lines.push(text(&s.temperature_note));
            }
            for t in &s.temperatures {
                lines.push(text(format!("{:5.1}°C  {}", t.celsius, t.name)));
                if !self.hide_notes {
                    note(&mut lines, explain::temperature(&t.name), note_width);
                }
            }
            lines.push(heading("NETWORK · interfaces with IP addresses"));
            if !self.hide_notes {
                network_notes(&mut lines, note_width);
            }
            for n in &s.network {
                lines.push(text(format!(
                    "{:<12} ↓ {}/s  ↑ {}/s",
                    n.name,
                    human(n.received),
                    human(n.sent)
                )));
                if !self.hide_notes {
                    note(
                        &mut lines,
                        explain::network(&n.name, std::env::consts::OS),
                        note_width,
                    );
                }
            }
            lines.push(heading(format!(
                "CONTAINERS · {} running · view 3 for details",
                s.containers.rows.len()
            )));
            lines.push(text(&s.containers.note));
            lines.push(heading(format!(
                "USER PROCESSES · {} · view 2 for details",
                s.processes.len()
            )));
            for p in processes.iter().take(5) {
                lines.push(text(format!(
                    "{:7} {:6.1}% {:>10}  {}",
                    p.pid,
                    p.cpu,
                    human(p.memory as f64),
                    p.name
                )));
            }
            content
        } else {
            match self.page {
                1 => unreachable!("process view rendered separately"),
                2 => {
                    lines.push(heading(format!(
                        "RUNNING CONTAINERS · {} · refresh every 5s",
                        s.containers.rows.len()
                    )));
                    // Wrap long engine failures explicitly so they remain readable when scrolling.
                    let note = clean(&s.containers.note);
                    let chars: Vec<_> = note.chars().collect();
                    for chunk in chars.chunks(body.width.saturating_sub(4).max(1) as usize) {
                        lines.push(text(chunk.iter().collect::<String>()));
                    }
                    for c in &s.containers.rows {
                        lines.push(text(format!(
                            "{} {} {}  {}  {}",
                            c.engine, c.id, c.name, c.image, c.status
                        )));
                    }
                    if s.containers.rows.is_empty() {
                        lines.push(text(
                            "No running containers reported. Check engine status above.",
                        ));
                    }
                }
                _ => {
                    lines.push(heading(
                        "NETWORK · local traffic, not an internet connectivity test",
                    ));
                    let note_width = body.width.saturating_sub(2);
                    if !self.hide_notes {
                        network_notes(&mut lines, note_width);
                    }
                    for n in &s.network {
                        lines.push(text(format!(
                            "{}  ↓ {}/s  ↑ {}/s",
                            n.name,
                            human(n.received),
                            human(n.sent)
                        )));
                        lines.push(text(format!(
                            "  Received {} · sent {}",
                            human(n.total_received as f64),
                            human(n.total_sent as f64)
                        )));
                        lines.push(text(format!("  {}", n.addresses.join(", "))));
                        if !self.hide_notes {
                            note(
                                &mut lines,
                                explain::network(&n.name, std::env::consts::OS),
                                note_width,
                            );
                        }
                        lines.push(text(""));
                    }
                }
            }
            body
        };
        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::DarkGray));
        let visible = content.height.saturating_sub(2) as usize;
        if let Some(row) = selected_row {
            if row < self.offset {
                self.offset = row;
            } else if row >= self.offset + visible {
                self.offset = row.saturating_sub(visible.saturating_sub(1));
            }
        }
        self.offset = self.offset.min(lines.len().saturating_sub(visible));
        // Slice rather than u16 scroll coordinates, allowing large process lists.
        frame.render_widget(
            Paragraph::new(lines.into_iter().skip(self.offset).collect::<Vec<_>>()).block(block),
            content,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{backend::TestBackend, Terminal};
    #[test]
    fn process_selection_follows_identity_and_review_keeps_target() {
        fn process(pid: u32, cpu: f32) -> crate::metrics::Process {
            crate::metrics::Process {
                pid,
                start_time: 1,
                cpu,
                memory: 1024,
                user: "test".into(),
                name: format!("app-{pid}"),
                status: "Running".into(),
                read: 0.0,
                write: 0.0,
                context: Default::default(),
            }
        }
        let mut snapshot = Snapshot {
            timestamp: 1,
            processes: vec![process(10, 20.0), process(20, 10.0)],
            ..Default::default()
        };
        let mut app = App {
            page: 1,
            individual: true,
            ..Default::default()
        };
        let mut terminal = Terminal::new(TestBackend::new(60, 16)).unwrap();
        terminal.draw(|f| app.render(f, &snapshot, "test")).unwrap();
        assert_eq!(app.selected.as_ref().unwrap().pid, 10);
        app.selection_delta = 1;
        terminal.draw(|f| app.render(f, &snapshot, "test")).unwrap();
        assert_eq!(app.selected.as_ref().unwrap().pid, 20);
        snapshot.processes[1].cpu = 100.0;
        terminal.draw(|f| app.render(f, &snapshot, "test")).unwrap();
        assert_eq!(app.selected.as_ref().unwrap().pid, 20);
        app.review = Some(crate::control::Review {
            target: app.selected.clone().unwrap(),
            details: "App/process: app-20\n[y] Confirm stop    [n / Esc] Cancel".into(),
        });
        snapshot.processes.clear();
        terminal.draw(|f| app.render(f, &snapshot, "test")).unwrap();
        assert_eq!(app.review.as_ref().unwrap().target.pid, 20);
        let buffer = terminal.backend().buffer();
        let rendered: String = buffer.content.iter().map(|c| c.symbol()).collect();
        assert!(rendered.contains("app-20"));
        assert!(rendered.contains("[y] Confirm stop"));
    }
    #[test]
    fn name_search_filters_and_clears_selection_when_empty() {
        let snapshot = Snapshot {
            timestamp: 1,
            processes: ["Firefox", "firefox-web", "node"]
                .into_iter()
                .enumerate()
                .map(|(i, name)| crate::metrics::Process {
                    pid: i as u32 + 10,
                    start_time: 1,
                    cpu: 0.0,
                    memory: 0,
                    user: "test".into(),
                    name: name.into(),
                    status: "Running".into(),
                    read: 0.0,
                    write: 0.0,
                    context: Default::default(),
                })
                .collect(),
            ..Default::default()
        };
        let mut app = App {
            page: 1,
            individual: true,
            ..Default::default()
        };
        let mut terminal = Terminal::new(TestBackend::new(100, 24)).unwrap();
        app.set_search("FIRE".into());
        terminal.draw(|f| app.render(f, &snapshot, "test")).unwrap();
        assert_eq!(app.selected.as_ref().unwrap().name, "Firefox");
        app.selection_delta = 1;
        terminal.draw(|f| app.render(f, &snapshot, "test")).unwrap();
        assert_eq!(app.selected.as_ref().unwrap().name, "firefox-web");
        let rendered: String = terminal
            .backend()
            .buffer()
            .content
            .iter()
            .map(|c| c.symbol())
            .collect();
        assert!(rendered.contains("2/3"));
        assert!(!rendered.contains("node"));
        app.set_search("no-such-app".into());
        terminal.draw(|f| app.render(f, &snapshot, "test")).unwrap();
        assert!(app.selected.is_none());
        let rendered: String = terminal
            .backend()
            .buffer()
            .content
            .iter()
            .map(|c| c.symbol())
            .collect();
        assert!(rendered.contains("No matching processes"));
        app.set_search(String::new());
        terminal.draw(|f| app.render(f, &snapshot, "test")).unwrap();
        assert!(app.selected.is_some());
    }

    #[test]
    fn consecutive_stops_select_remaining_matches_before_sampler_refresh() {
        let mut snapshot = Snapshot {
            timestamp: 1,
            processes: (10..13)
                .map(|pid| crate::metrics::Process {
                    pid,
                    start_time: 1,
                    cpu: 0.0,
                    memory: 0,
                    user: "test".into(),
                    name: "test-app".into(),
                    status: "Running".into(),
                    read: 0.0,
                    write: 0.0,
                    context: Default::default(),
                })
                .collect(),
            ..Default::default()
        };
        let mut app = App {
            page: 1,
            individual: true,
            ..Default::default()
        };
        app.set_search("test-app".into());
        let mut terminal = Terminal::new(TestBackend::new(100, 24)).unwrap();
        terminal.draw(|f| app.render(f, &snapshot, "test")).unwrap();
        for expected_pid in 10..13 {
            let target = app.selected.clone().unwrap();
            assert_eq!(target.pid, expected_pid);
            app.record_stop_request(&target);
            // Deliberately render the old snapshot: sampler has not caught up yet.
            terminal.draw(|f| app.render(f, &snapshot, "test")).unwrap();
        }
        assert!(app.selected.is_none());
        assert_eq!(app.stop_requests.len(), 3);
        // Pending rows remain visible: a sent signal is not proof of exit.
        let rendered: String = terminal
            .backend()
            .buffer()
            .content
            .iter()
            .map(|c| c.symbol())
            .collect();
        assert!(rendered.contains("stop requested"));
        assert!(rendered.contains("waiting for exit"));
        snapshot.processes.clear();
        terminal.draw(|f| app.render(f, &snapshot, "test")).unwrap();
        assert!(app.stop_requests.is_empty());
        // A new process reusing a PID must not inherit its old request marker.
        let new_process = crate::metrics::Process {
            pid: 10,
            start_time: 2,
            cpu: 0.0,
            memory: 0,
            user: "test".into(),
            name: "test-app".into(),
            status: "Running".into(),
            read: 0.0,
            write: 0.0,
            context: Default::default(),
        };
        snapshot.processes.push(new_process);
        terminal.draw(|f| app.render(f, &snapshot, "test")).unwrap();
        assert_eq!(app.selected.as_ref().unwrap().start_time, 2);
    }

    #[test]
    fn search_input_treats_action_keys_as_text() {
        use crossterm::event::KeyCode;
        let mut app = App {
            searching: true,
            ..Default::default()
        };
        for c in "xyq/é".chars() {
            app.edit_search(KeyCode::Char(c));
        }
        assert_eq!(app.search, "xyq/é");
        assert!(app.review.is_none());
        app.edit_search(KeyCode::Backspace);
        assert_eq!(app.search, "xyq/");
        app.edit_search(KeyCode::Enter);
        assert!(!app.searching);
        assert_eq!(app.search, "xyq/");
        app.searching = true;
        app.edit_search(KeyCode::Esc);
        assert!(!app.searching);
        assert!(app.search.is_empty());
    }

    #[test]
    fn read_only_details_wrap_and_scroll_at_minimum_size() {
        use crossterm::event::KeyCode;
        let p = crate::metrics::Process {
            pid: 123,
            name: "node".into(),
            context: crate::process::Context {
                directory: Some(format!("/project/{}", "界".repeat(100))),
                arguments: vec!["node".into(), "server.js".into()],
                ..Default::default()
            },
            ..Default::default()
        };
        let snapshot = Snapshot {
            timestamp: 100,
            processes: vec![p.clone()],
            ..Default::default()
        };
        let mut app = App {
            page: 1,
            selected: Some(p.clone()),
            ..Default::default()
        };
        app.open_details(100);
        assert!(app.review.is_none());
        let lines = wrapped_details(&crate::process::details(&p, 100), 58);
        assert!(lines.iter().all(|l| l.width() <= 58));
        let mut terminal = Terminal::new(TestBackend::new(60, 16)).unwrap();
        terminal.draw(|f| app.render(f, &snapshot, "test")).unwrap();
        app.details_key(KeyCode::PageDown, 16);
        terminal.draw(|f| app.render(f, &snapshot, "test")).unwrap();
        assert!(app.details_scroll > 0);
        app.details_key(KeyCode::Home, 16);
        assert_eq!(app.details_scroll, 0);
        // A details view is never promoted to a stop review by action letters.
        app.details_key(KeyCode::Char('x'), 16);
        assert!(app.review.is_none());
        app.details_key(KeyCode::Esc, 16);
        assert!(app.details.is_none());
        app.paused = Some(Snapshot {
            timestamp: 50,
            ..snapshot.clone()
        });
        app.open_details(100);
        assert_eq!(app.details.as_ref().unwrap().1, 50);
    }

    #[test]
    fn units() {
        assert_eq!(human(1024.0), "1.0KiB");
    }
    #[test]
    fn meters_show_full_track_and_distinct_usage() {
        for width in [60, 100, 180] {
            let track_width = (width - 40) as usize;
            for (value, expected) in [
                (-10.0, 0),
                (0.0, 0),
                (25.0, track_width / 4),
                (100.0, track_width),
                (110.0, track_width),
            ] {
                let line = meter("RAM 25.0% · 1.0GiB / 4.0GiB".into(), value, width);
                assert_eq!(line.spans[1].content.chars().count(), expected);
                assert_eq!(
                    line.spans[2].content.chars().count(),
                    track_width - expected
                );
                assert_eq!(
                    line.spans[1].style.fg,
                    Some(if value >= 90.0 {
                        Color::Yellow
                    } else {
                        Color::Green
                    })
                );
                assert_eq!(line.spans[2].style.fg, Some(Color::DarkGray));
                assert!(line.to_string().ends_with("] RAM 25.0% · 1.0GiB / 4.0GiB"));
                assert!(line.width() <= width as usize);
            }
        }
    }
    #[test]
    fn overview_shows_memory_percentages_before_sizes() {
        let snapshot = Snapshot {
            timestamp: 1,
            memory_used: 1024,
            memory_total: 4096,
            swap_used: 512,
            swap_total: 1024,
            ..Default::default()
        };
        let mut terminal = Terminal::new(TestBackend::new(60, 16)).unwrap();
        terminal
            .draw(|f| App::default().render(f, &snapshot, "test user"))
            .unwrap();
        let buffer = terminal.backend().buffer();
        for (y, label) in [
            (4, "RAM 25.0% · 1.0KiB / 4.0KiB"),
            (5, "Swap 50.0% · 512.0B / 1.0KiB"),
        ] {
            let row: String = (0..60).map(|x| buffer[(x, y)].symbol()).collect();
            assert!(row.contains(label), "{row}");
            assert!(row.starts_with("["));
            assert!(row.contains('█') && row.contains('░'));
        }
    }
    #[test]
    fn explanatory_notes_can_be_hidden() {
        let snapshot = Snapshot {
            timestamp: 1,
            temperatures: vec![crate::metrics::Temperature {
                name: "Core 0".into(),
                celsius: 57.0,
            }],
            network: vec![crate::metrics::Network {
                name: "tailscale0".into(),
                received: 1024.0,
                sent: 2048.0,
                total_received: 1024,
                total_sent: 2048,
                addresses: vec!["100.64.0.1".into()],
            }],
            ..Default::default()
        };
        for page in [0, 3] {
            for hide_notes in [false, true] {
                let mut terminal = Terminal::new(TestBackend::new(100, 60)).unwrap();
                let mut app = App {
                    page,
                    hide_notes,
                    ..Default::default()
                };
                terminal
                    .draw(|f| app.render(f, &snapshot, "test user"))
                    .unwrap();
                let rendered: String = terminal
                    .backend()
                    .buffer()
                    .content()
                    .iter()
                    .map(|c| c.symbol())
                    .collect();
                assert_eq!(rendered.contains("Tailscale VPN"), !hide_notes);
                assert_eq!(rendered.contains("not connection speed"), !hide_notes);
                assert!(rendered.contains("tailscale0"));
                if page == 0 {
                    assert_eq!(rendered.contains("CPU sensor"), !hide_notes);
                    assert!(rendered.contains("57.0°C"));
                }
            }
        }
    }

    #[test]
    fn notes_wrap_at_minimum_terminal_width() {
        let mut lines = Vec::new();
        network_notes(&mut lines, 58);
        assert!(lines.len() > 3);
        assert!(lines.iter().all(|line| line.width() <= 58));
        let mut terminal = Terminal::new(TestBackend::new(60, 16)).unwrap();
        let snapshot = Snapshot {
            timestamp: 1,
            ..Default::default()
        };
        for hide_notes in [false, true] {
            let mut app = App {
                page: 3,
                hide_notes,
                offset: usize::MAX,
                ..Default::default()
            };
            terminal
                .draw(|f| app.render(f, &snapshot, "test user"))
                .unwrap();
            assert!(app.offset < usize::MAX);
        }
    }

    #[test]
    fn renders_views_and_sizes() {
        let snapshot = crate::metrics::Collector::new(false).collect(Default::default());
        for (width, height) in [(100, 24), (60, 16), (20, 8), (180, 50)] {
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            for page in 0..4 {
                let mut app = App {
                    page,
                    offset: usize::MAX,
                    ..Default::default()
                };
                terminal
                    .draw(|f| app.render(f, &snapshot, "test user"))
                    .unwrap();
            }
        }
    }
}
