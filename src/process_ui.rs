//! Identity-based, non-destructive grouped/individual process navigation.
use crate::{
    metrics::Process,
    process::{self, identity, Identity},
    ui::{human, App},
};
use ratatui::{
    prelude::*,
    widgets::{Block, Paragraph},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKey {
    Group(Identity),
    Process(Identity),
}

struct Row {
    key: RowKey,
    label: String,
    cpu: f32,
    memory: u64,
    count: usize,
    process: Option<Process>,
    hint: String,
}

// Fixed cell-width names keep resource columns visible even for Unicode paths.
fn fit(value: &str, width: usize) -> String {
    let value = crate::metrics::clean(value);
    let mut output = String::new();
    let mut cells = 0;
    for ch in value.chars() {
        let size = Span::raw(ch.to_string()).width();
        if cells + size > width {
            break;
        }
        output.push(ch);
        cells += size;
    }
    output.push_str(&" ".repeat(width.saturating_sub(cells)));
    output
}

impl App {
    pub fn toggle_process_mode(&mut self) {
        self.individual = !self.individual;
        self.advance_after_stop = false;
        self.row_key = None;
        self.selected = None;
        self.selection_delta = 0;
        self.offset = 0;
        self.message.clear();
    }

    pub fn activate_row(&mut self, timestamp: u64) {
        match self.row_key {
            Some(RowKey::Group(key)) => {
                if !self.expanded.remove(&key) {
                    self.expanded.insert(key);
                }
            }
            _ => self.open_details(timestamp),
        }
    }

    pub fn collapse_group(&mut self) {
        let key = match self.row_key {
            Some(RowKey::Group(key)) => Some(key),
            Some(RowKey::Process(key)) if !self.individual => {
                self.group_membership.get(&key).copied()
            }
            _ => None,
        };
        if let Some(key) = key {
            self.expanded.remove(&key);
            self.row_key = Some(RowKey::Group(key));
            self.selected = None;
            self.selection_delta = 0;
        }
    }

    pub fn render_processes(
        &mut self,
        frame: &mut Frame,
        processes: &[Process],
        body: Rect,
        footer: Rect,
        scope: &str,
    ) {
        let mut rows = Vec::new();
        let advance = if self.advance_after_stop {
            processes
                .iter()
                .find(|p| {
                    process::matches(p, &self.search) && !self.stop_requests.contains(&identity(p))
                })
                .map(identity)
        } else {
            None
        };
        if let Some(key) = advance {
            self.row_key = Some(RowKey::Process(key));
            self.advance_after_stop = false;
        }
        if self.selection_delta != 0 {
            self.advance_after_stop = false;
        }
        self.group_membership.clear();
        let matching = processes
            .iter()
            .filter(|p| process::matches(p, &self.search))
            .count();
        let mut push_process = |p: &Process, child: bool| {
            let pending = self.stop_requests.contains(&identity(p));
            rows.push(Row {
                key: RowKey::Process(identity(p)),
                label: format!(
                    "{}{}{}",
                    if child { "  " } else { "" },
                    if pending { "[stop requested] " } else { "" },
                    process::task_label(p)
                ),
                cpu: p.cpu,
                memory: p.memory,
                count: 1,
                process: Some(p.clone()),
                hint: format!(
                    "{} · PID {} · {} · Enter/d details",
                    p.name,
                    p.pid,
                    process::recognition(p).0.label()
                ),
            });
        };
        if self.individual {
            for p in processes
                .iter()
                .filter(|p| process::matches(p, &self.search))
            {
                push_process(p, false);
            }
        } else {
            // Group the whole snapshot before filtering, so contextual searches do
            // not break ancestry simply because the root doesn't match the query.
            let mut groups = process::groups(processes, self.memory_sort);
            let live_groups = groups
                .iter()
                .map(|g| g.key)
                .collect::<std::collections::HashSet<_>>();
            self.expanded.retain(|key| live_groups.contains(key));
            for group in &groups {
                for p in &group.members {
                    self.group_membership.insert(identity(p), group.key);
                    if Some(identity(p)) == advance {
                        self.expanded.insert(group.key);
                    }
                }
            }
            for group in &mut groups {
                group.members.retain(|p| process::matches(p, &self.search));
                group.cpu = group.members.iter().map(|p| p.cpu).sum();
                group.memory = group
                    .members
                    .iter()
                    .fold(0u64, |total, p| total.saturating_add(p.memory));
            }
            groups.retain(|g| !g.members.is_empty());
            groups.sort_by(|a, b| {
                if self.memory_sort {
                    b.memory.cmp(&a.memory)
                } else {
                    b.cpu.total_cmp(&a.cpu)
                }
                .then_with(|| a.key.cmp(&b.key))
            });
            for group in groups {
                let pending = group
                    .members
                    .iter()
                    .filter(|p| self.stop_requests.contains(&identity(p)))
                    .count();
                rows.push(Row {
                    key: RowKey::Group(group.key),
                    label: format!(
                        "{} {}{}",
                        if self.expanded.contains(&group.key) {
                            "▾"
                        } else {
                            "▸"
                        },
                        if pending > 0 {
                            format!("[{pending} pending] ")
                        } else {
                            String::new()
                        },
                        group.label
                    ),
                    cpu: group.cpu,
                    memory: group.memory,
                    count: group.members.len(),
                    process: None,
                    hint: format!(
                        "{} · root PID {} · Enter expand/collapse; select a child to stop",
                        group.category.label(),
                        group.key.0
                    ),
                });
                if self.expanded.contains(&group.key) {
                    for p in group.members {
                        let pending = self.stop_requests.contains(&identity(&p));
                        rows.push(Row {
                            key: RowKey::Process(identity(&p)),
                            label: format!(
                                "  {}{}",
                                if pending { "[stop requested] " } else { "" },
                                process::task_label(&p)
                            ),
                            cpu: p.cpu,
                            memory: p.memory,
                            count: 1,
                            hint: format!("{} · PID {} · Enter/d read-only details", p.name, p.pid),
                            process: Some(p),
                        });
                    }
                }
            }
        }
        let previous = self
            .row_key
            .or_else(|| self.selected.as_ref().map(|p| RowKey::Process(identity(p))));
        let index = previous
            .and_then(|key| rows.iter().position(|r| r.key == key))
            .or_else(|| {
                if self.advance_after_stop {
                    None
                } else {
                    rows.iter().position(|r| match r.key {
                        RowKey::Group(_) => true,
                        RowKey::Process(key) => !self.stop_requests.contains(&key),
                    })
                }
            });
        let index = index
            .or_else(|| (self.selection_delta != 0 && !rows.is_empty()).then_some(0))
            .map(|i| {
                i.saturating_add_signed(self.selection_delta)
                    .min(rows.len().saturating_sub(1))
            });
        self.selection_delta = 0;
        self.row_key = index.map(|i| rows[i].key);
        // This is the ONLY source of the stop target. Groups always clear it.
        self.selected = index.and_then(|i| rows[i].process.clone());

        let block = Block::bordered().title(format!(
            "{} · {scope} · {matching}/{} · {}",
            if self.individual {
                "INDIVIDUAL"
            } else {
                "APP / TASK GROUPS"
            },
            processes.len(),
            if self.memory_sort { "RAM" } else { "CPU" }
        ));
        let inner = block.inner(body);
        frame.render_widget(block, body);
        let [header, list, preview] = Layout::vertical([
            Constraint::Length(if self.search.is_empty() { 2 } else { 3 }),
            Constraint::Min(1),
            Constraint::Length(if self.message.is_empty() { 1 } else { 2 }),
        ])
        .areas(inner);
        let name_width = list.width.saturating_sub(30) as usize;
        let mut headings = vec![
            Line::raw(if self.individual {
                format!(
                    "  {} {:>6} {:>6} {:>10}",
                    fit("APP / PROCESS", name_width),
                    "PID",
                    "CPU%",
                    "RSS"
                )
            } else {
                format!(
                    "  {} {:>6} {:>10} {:>4}",
                    fit("APP / TASK", name_width),
                    "CPU%",
                    "RAM≈",
                    "COUNT"
                )
            }),
            Line::styled(
                if self.individual {
                    "g grouped · c/m sort · Enter/d details · Space pause"
                } else if self.search.is_empty() {
                    "g mode · c/m sort · RAM≈ sums RSS (shared may repeat)"
                } else {
                    "Totals/counts match filter; RAM≈ may count shared pages"
                },
                Style::default().fg(Color::DarkGray),
            ),
        ];
        if !self.search.is_empty() {
            headings.push(Line::raw(format!(
                "Filter: {} · / edit · Esc clear",
                self.search
            )));
        }
        frame.render_widget(Paragraph::new(headings), header);
        let visible = list.height as usize;
        if let Some(i) = index {
            if i < self.offset {
                self.offset = i;
            } else if i >= self.offset + visible {
                self.offset = i.saturating_sub(visible.saturating_sub(1));
            }
        }
        self.offset = self.offset.min(rows.len().saturating_sub(visible));
        let lines = rows
            .iter()
            .enumerate()
            .skip(self.offset)
            .take(visible)
            .map(|(i, row)| {
                let marker = if Some(i) == index { "›" } else { " " };
                let value = if let Some(p) = &row.process {
                    format!(
                        "{marker} {} {:>6} {:>5.1}% {:>10}",
                        fit(&row.label, name_width),
                        p.pid,
                        row.cpu,
                        human(row.memory as f64)
                    )
                } else {
                    format!(
                        "{marker} {} {:>5.1}% {:>10} {:>3}p",
                        fit(&row.label, name_width),
                        row.cpu,
                        human(row.memory as f64),
                        row.count
                    )
                };
                Line::styled(
                    value,
                    if Some(i) == index {
                        Style::default().fg(Color::Cyan).bold()
                    } else {
                        Style::default()
                    },
                )
            })
            .collect::<Vec<_>>();
        if rows.is_empty() {
            frame.render_widget(
                Paragraph::new("No matching processes. / edit · Esc clear"),
                list,
            );
        } else {
            frame.render_widget(Paragraph::new(lines), list);
        }
        let hint = index.map(|i| rows[i].hint.clone()).unwrap_or_else(|| {
            "Stop already requested for all matches; waiting for exit. ↑↓ selects again.".into()
        });
        let mut hints = vec![Line::styled(hint, Style::default().fg(Color::DarkGray))];
        if !self.message.is_empty() {
            hints.push(Line::raw(crate::metrics::clean(&self.message)));
        }
        frame.render_widget(Paragraph::new(hints), preview);
        frame.render_widget(
            Paragraph::new(if self.searching {
                format!("Search: {}▏ · Enter apply · Esc clear", self.search)
            } else if matches!(self.row_key, Some(RowKey::Group(_))) {
                "/ search · ↑↓ select · Enter expand · g mode · q quit".into()
            } else {
                "/ search · ↑↓ select · Enter details · x stop · g mode".into()
            })
            .style(Style::default().bg(Color::DarkGray)),
            footer,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{metrics::Snapshot, process::Context};
    use ratatui::{backend::TestBackend, Terminal};

    fn fixture(pid: u32, parent: Option<Identity>, cpu: f32) -> Process {
        Process {
            pid,
            start_time: 100,
            name: "node".into(),
            user: "test".into(),
            cpu,
            memory: 1024,
            context: Context {
                parent,
                directory: Some("/work/mamo".into()),
                arguments: vec!["node".into(), format!("job-{pid}.js")],
                ..Default::default()
            },
            ..Default::default()
        }
    }

    #[test]
    fn grouped_navigation_has_no_implicit_stop_target_and_keeps_expansion() {
        let mut snapshot = Snapshot {
            timestamp: 200,
            processes: vec![
                fixture(10, None, 20.0),
                fixture(20, Some((10, 100)), 10.0),
                fixture(30, None, 15.0),
            ],
            ..Default::default()
        };
        let mut app = App {
            page: 1,
            ..Default::default()
        };
        let mut terminal = Terminal::new(TestBackend::new(60, 16)).unwrap();
        terminal.draw(|f| app.render(f, &snapshot, "test")).unwrap();
        assert_eq!(app.row_key, Some(RowKey::Group((10, 100))));
        assert!(app.selected.is_none());
        app.open_details(200); // d on aggregate cannot implicitly choose its root
        assert!(app.details.is_none());
        app.activate_row(200);
        terminal.draw(|f| app.render(f, &snapshot, "test")).unwrap();
        assert!(app.selected.is_none());
        assert!(app.expanded.contains(&(10, 100)));
        app.selection_delta = 1;
        terminal.draw(|f| app.render(f, &snapshot, "test")).unwrap();
        assert_eq!(app.selected.as_ref().unwrap().pid, 10);
        app.activate_row(200);
        assert!(app.details.is_some());
        assert!(app.review.is_none());
        app.details = None;
        snapshot.processes[1].cpu = 200.0;
        app.memory_sort = true;
        terminal.draw(|f| app.render(f, &snapshot, "test")).unwrap();
        assert_eq!(app.selected.as_ref().unwrap().pid, 10);
        assert!(app.expanded.contains(&(10, 100)));
        app.collapse_group();
        assert!(app.selected.is_none());
        terminal.draw(|f| app.render(f, &snapshot, "test")).unwrap();
        assert_eq!(app.row_key, Some(RowKey::Group((10, 100))));
        app.toggle_process_mode();
        terminal.draw(|f| app.render(f, &snapshot, "test")).unwrap();
        assert!(app.individual);
        assert!(app.selected.is_some());
        app.toggle_process_mode();
        snapshot.processes.clear();
        terminal.draw(|f| app.render(f, &snapshot, "test")).unwrap();
        assert!(app.expanded.is_empty());
        assert!(app.selected.is_none());
    }

    #[test]
    fn search_keeps_full_ancestry_and_pause_freezes_groups() {
        let mut snapshot = Snapshot {
            timestamp: 200,
            processes: vec![
                fixture(10, None, 20.0),
                fixture(20, Some((10, 100)), 10.0),
                fixture(30, None, 15.0),
            ],
            ..Default::default()
        };
        let mut app = App {
            page: 1,
            ..Default::default()
        };
        app.set_search("job-20".into());
        let mut terminal = Terminal::new(TestBackend::new(100, 24)).unwrap();
        terminal.draw(|f| app.render(f, &snapshot, "test")).unwrap();
        assert_eq!(app.row_key, Some(RowKey::Group((10, 100))));
        let output: String = terminal
            .backend()
            .buffer()
            .content
            .iter()
            .map(|c| c.symbol())
            .collect();
        assert!(output.contains("1/3"));
        assert!(output.contains("Totals/counts match filter"));
        app.activate_row(200);
        app.selection_delta = 1;
        terminal.draw(|f| app.render(f, &snapshot, "test")).unwrap();
        assert_eq!(app.selected.as_ref().unwrap().pid, 20);
        app.paused = Some(snapshot.clone());
        snapshot.processes.clear();
        terminal.draw(|f| app.render(f, &snapshot, "test")).unwrap();
        assert_eq!(app.selected.as_ref().unwrap().pid, 20);
        app.paused = None;
        terminal.draw(|f| app.render(f, &snapshot, "test")).unwrap();
        assert!(app.selected.is_none());
    }

    #[test]
    fn group_pending_markers_survive_until_identity_exits() {
        let mut snapshot = Snapshot {
            timestamp: 200,
            processes: vec![fixture(10, None, 20.0), fixture(20, Some((10, 100)), 10.0)],
            ..Default::default()
        };
        let mut app = App {
            page: 1,
            ..Default::default()
        };
        let mut terminal = Terminal::new(TestBackend::new(100, 24)).unwrap();
        terminal.draw(|f| app.render(f, &snapshot, "test")).unwrap();
        app.activate_row(200);
        app.selection_delta = 1;
        terminal.draw(|f| app.render(f, &snapshot, "test")).unwrap();
        app.record_stop_request(&snapshot.processes[0]);
        terminal.draw(|f| app.render(f, &snapshot, "test")).unwrap();
        let output: String = terminal
            .backend()
            .buffer()
            .content
            .iter()
            .map(|c| c.symbol())
            .collect();
        assert!(output.contains("1 pending"));
        assert!(output.contains("stop requested"));
        assert_eq!(app.selected.as_ref().unwrap().pid, 20);
        app.record_stop_request(&snapshot.processes[1]);
        terminal.draw(|f| app.render(f, &snapshot, "test")).unwrap();
        assert!(app.selected.is_none());
        assert!(app.row_key.is_none());
        snapshot.processes[0].start_time += 1;
        snapshot.processes.remove(1);
        terminal.draw(|f| app.render(f, &snapshot, "test")).unwrap();
        assert!(app.stop_requests.is_empty());
        assert!(!app.expanded.contains(&(10, 100)));
    }

    #[test]
    fn cell_width_fit() {
        assert_eq!(Span::raw(fit("界界界", 5)).width(), 5);
        assert_eq!(fit("abc\n", 4), "abc?");
    }
}
