use crate::metrics::{clean, percent, Snapshot};
use ratatui::{
    layout::{Constraint, Layout},
    prelude::*,
    widgets::{Block, Borders, Gauge, Paragraph},
};

#[derive(Default)]
pub struct App {
    pub page: usize,
    pub offset: usize,
    pub memory_sort: bool,
    pub paused: Option<Snapshot>,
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
impl App {
    pub fn render(&mut self, frame: &mut Frame, snapshot: &Snapshot, scope: &str) {
        let s = self.paused.as_ref().unwrap_or(snapshot);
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
            Paragraph::new("q quit · 1–4/Tab views · ↑↓/j/k scroll · c/m sort · Space pause")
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
        let mut processes = s.processes.clone();
        processes.sort_by(|a, b| {
            if self.memory_sort {
                b.memory.cmp(&a.memory)
            } else {
                b.cpu.total_cmp(&a.cpu)
            }
        });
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
                        "RAM {} / {} · {:.1}%",
                        human(s.memory_used as f64),
                        human(s.memory_total as f64),
                        percent(s.memory_used, s.memory_total)
                    ),
                    percent(s.memory_used, s.memory_total),
                ),
                (
                    2,
                    format!(
                        "Swap {} / {}",
                        human(s.swap_used as f64),
                        human(s.swap_total as f64)
                    ),
                    percent(s.swap_used, s.swap_total),
                ),
            ] {
                frame.render_widget(
                    Gauge::default()
                        .ratio((value / 100.0).clamp(0.0, 1.0))
                        .label(label)
                        .gauge_style(Style::default().fg(if value >= 90.0 {
                            Color::Yellow
                        } else {
                            Color::Green
                        })),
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
            lines.push(heading("TEMPERATURE"));
            if s.temperatures.is_empty() {
                lines.push(text(&s.temperature_note));
            }
            for t in &s.temperatures {
                lines.push(text(format!("{:5.1}°C  {}", t.celsius, t.name)));
            }
            lines.push(heading("NETWORK · interfaces with IP addresses"));
            for n in &s.network {
                lines.push(text(format!(
                    "{:<12} ↓ {}/s  ↑ {}/s",
                    n.name,
                    human(n.received),
                    human(n.sent)
                )));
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
                1 => {
                    lines.push(heading(format!(
                        "PROCESSES · {scope} · {} · sorted by {}",
                        processes.len(),
                        if self.memory_sort { "RAM" } else { "CPU" }
                    )));
                    lines.push(heading(
                        "    PID    CPU%        RAM  USER             NAME / STATUS",
                    ));
                    for p in processes {
                        lines.push(text(format!(
                            "{:7} {:7.1} {:>10}  {:16} {} [{}]",
                            p.pid,
                            p.cpu,
                            human(p.memory as f64),
                            p.user.chars().take(16).collect::<String>(),
                            p.name,
                            p.status
                        )));
                    }
                }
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
    fn units() {
        assert_eq!(human(1024.0), "1.0KiB");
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
