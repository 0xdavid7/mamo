mod control;
mod explain;
mod menubar;
mod metrics;
mod process;
mod process_ui;
mod startup;
mod ui;
mod update;

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use metrics::{Collector, Containers, Snapshot};
use std::{
    io::{self, IsTerminal},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Parser)]
#[command(
    version,
    args_conflicts_with_subcommands = true,
    about = "Native Linux/macOS system dashboard. No root required."
)]
struct Args {
    #[command(subcommand)]
    command: Option<Commands>,
    /// Sampling interval in seconds (minimum 0.2)
    #[arg(long, default_value_t = 1.0)]
    interval: f64,
    /// Include all regular user accounts, excluding conventional system UIDs
    #[arg(long)]
    all_users: bool,
    /// Do not invoke Docker or Podman
    #[arg(long)]
    no_containers: bool,
    /// Print one JSON snapshot and exit
    #[arg(long)]
    json: bool,
    /// Show CPU, RAM and system storage in the macOS menu bar (no terminal needed)
    #[arg(long, conflicts_with_all = ["json", "all_users", "no_containers"])]
    menubar: bool,
}

#[derive(Subcommand)]
enum Commands {
    /// Update this installation to the latest official release (no sudo)
    Update,
    /// Start the macOS menu bar now and at login; defaults to enable (no sudo)
    Startup {
        #[command(subcommand)]
        action: Option<startup::Action>,
    },
}

fn run_ui(shared: Arc<Mutex<Snapshot>>, scope: &str, sampler: &thread::Thread) -> Result<()> {
    // Ratatui installs a panic hook which restores the terminal before reporting.
    let mut terminal = ratatui::init();
    let result = (|| -> Result<()> {
        let mut app = ui::App::default();
        loop {
            let snapshot = shared.lock().unwrap().clone();
            terminal.draw(|f| app.render(f, &snapshot, scope))?;
            if !event::poll(Duration::from_millis(100))? {
                continue;
            }
            if let Event::Key(key) = event::read()? {
                if key.kind == KeyEventKind::Release {
                    continue;
                }
                if app.review.is_some() {
                    match key.code {
                        KeyCode::Char('y') if key.kind == KeyEventKind::Press => {
                            let review = app.review.take().unwrap();
                            app.message = match control::stop(&review.target) {
                                Ok(message) => {
                                    app.record_stop_request(&review.target);
                                    sampler.unpark();
                                    message
                                }
                                Err(error) => format!("Not stopped: {error}"),
                            };
                        }
                        KeyCode::Char('n') | KeyCode::Esc | KeyCode::Char('q') => {
                            app.review = None;
                            app.message = "Stop cancelled; no signal sent.".into();
                        }
                        KeyCode::Down | KeyCode::Char('j') => {
                            app.review_scroll = app.review_scroll.saturating_add(1)
                        }
                        KeyCode::Up | KeyCode::Char('k') => {
                            app.review_scroll = app.review_scroll.saturating_sub(1)
                        }
                        KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                            break
                        }
                        _ => {}
                    }
                    continue;
                }
                if app.details.is_some() {
                    if key.code == KeyCode::Char('c')
                        && key.modifiers.contains(KeyModifiers::CONTROL)
                    {
                        break;
                    }
                    app.details_key(key.code, terminal.size()?.height);
                    continue;
                }
                if app.searching {
                    if key.code == KeyCode::Char('c')
                        && key.modifiers.contains(KeyModifiers::CONTROL)
                    {
                        break;
                    }
                    if !key
                        .modifiers
                        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
                    {
                        app.edit_search(key.code);
                    }
                    continue;
                }
                match key.code {
                    KeyCode::Char('/') if app.page == 1 => app.searching = true,
                    KeyCode::Enter | KeyCode::Right if app.page == 1 => {
                        app.activate_row(snapshot.timestamp)
                    }
                    KeyCode::Char('d') if app.page == 1 => app.open_details(snapshot.timestamp),
                    KeyCode::Left if app.page == 1 => app.collapse_group(),
                    KeyCode::Char('g') if app.page == 1 => app.toggle_process_mode(),
                    KeyCode::Esc if app.page == 1 && !app.search.is_empty() => {
                        app.set_search(String::new())
                    }
                    KeyCode::Char('x') if app.page == 1 && key.kind == KeyEventKind::Press => {
                        if app.paused.is_some() {
                            app.message =
                                "Resume live updates (Space) before stopping a process.".into();
                        } else if let Some(target) = app.selected.clone() {
                            match control::review(target) {
                                Ok(review) => {
                                    app.review = Some(review);
                                    app.review_scroll = 0;
                                }
                                Err(error) => app.message = format!("Not stopped: {error}"),
                            }
                        } else {
                            app.message = "Select an individual process first: Enter expands a group; g switches to individual mode. A stop may already be pending.".into();
                        }
                    }
                    KeyCode::Down | KeyCode::Char('j') if app.page == 1 => app.selection_delta = 1,
                    KeyCode::Up | KeyCode::Char('k') if app.page == 1 => app.selection_delta = -1,
                    KeyCode::PageDown if app.page == 1 => {
                        app.selection_delta =
                            terminal.size()?.height.saturating_sub(10).max(1) as isize
                    }
                    KeyCode::PageUp if app.page == 1 => {
                        app.selection_delta =
                            -(terminal.size()?.height.saturating_sub(10).max(1) as isize)
                    }
                    KeyCode::Home if app.page == 1 => {
                        app.advance_after_stop = false;
                        app.row_key = None;
                        app.selected = None;
                        app.offset = 0;
                    }
                    KeyCode::Char('q') | KeyCode::Esc => break,
                    KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => break,
                    KeyCode::Char(c @ '1'..='4') => {
                        app.page = c as usize - '1' as usize;
                        app.offset = 0;
                    }
                    KeyCode::Tab => {
                        app.page = (app.page + 1) % 4;
                        app.offset = 0;
                    }
                    KeyCode::Down | KeyCode::Char('j') => app.offset = app.offset.saturating_add(1),
                    KeyCode::Up | KeyCode::Char('k') => app.offset = app.offset.saturating_sub(1),
                    KeyCode::PageDown => {
                        app.offset = app.offset.saturating_add(
                            terminal.size()?.height.saturating_sub(10).max(1) as usize,
                        )
                    }
                    KeyCode::PageUp => {
                        app.offset = app.offset.saturating_sub(
                            terminal.size()?.height.saturating_sub(10).max(1) as usize,
                        )
                    }
                    KeyCode::Home => app.offset = 0,
                    KeyCode::Char('h') => {
                        app.hide_notes = !app.hide_notes;
                        app.offset = 0;
                    }
                    KeyCode::Char('c') => app.memory_sort = false,
                    KeyCode::Char('m') => app.memory_sort = true,
                    KeyCode::Char(' ') => {
                        app.paused = if app.paused.is_some() {
                            None
                        } else {
                            Some(snapshot)
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    })();
    ratatui::restore();
    result
}

fn main() -> Result<()> {
    let args = Args::parse();
    match args.command {
        Some(Commands::Update) => return update::run(),
        Some(Commands::Startup { action }) => {
            return startup::run(action.unwrap_or(startup::Action::Enable))
        }
        None => {}
    }
    if !args.interval.is_finite() || !(0.2..=3600.0).contains(&args.interval) {
        bail!("--interval must be a finite number between 0.2 and 3600 seconds");
    }
    if args.menubar {
        return menubar::run(Duration::from_secs_f64(args.interval));
    }
    if !args.json && (!io::stdin().is_terminal() || !io::stdout().is_terminal()) {
        bail!("a terminal is required; use --json for non-interactive output");
    }
    let interval = Duration::from_secs_f64(args.interval);
    if args.json {
        let mut collector = Collector::new(args.all_users);
        collector.collect(Containers::default());
        thread::sleep(interval);
        let mut snapshot = collector.collect(Containers::default());
        snapshot.containers = if args.no_containers {
            Containers {
                note: "Disabled".into(),
                ..Default::default()
            }
        } else {
            metrics::check_containers()
        };
        println!("{}", serde_json::to_string_pretty(&snapshot)?);
        return Ok(());
    }
    let stop = Arc::new(AtomicBool::new(false));
    let (containers, container_thread) =
        metrics::container_worker(!args.no_containers, stop.clone());
    let shared = Arc::new(Mutex::new(Snapshot::default()));
    let output = shared.clone();
    let stopping = stop.clone();
    let sampler = thread::spawn(move || {
        let mut collector = Collector::new(args.all_users);
        // Prime CPU and process counters before publishing a sample.
        collector.collect(Containers::default());
        thread::park_timeout(interval);
        while !stopping.load(Ordering::Relaxed) {
            let started = Instant::now();
            let snapshot = collector.collect(containers.lock().unwrap().clone());
            *output.lock().unwrap() = snapshot;
            thread::park_timeout(
                interval
                    .saturating_sub(started.elapsed())
                    .max(Duration::from_millis(20)),
            );
        }
    });
    let scope = if args.all_users {
        "all regular users"
    } else {
        "current user"
    };
    let result = run_ui(shared, scope, sampler.thread());
    stop.store(true, Ordering::Relaxed);
    sampler.thread().unpark();
    container_thread.thread().unpark();
    sampler
        .join()
        .map_err(|_| anyhow::anyhow!("metrics worker panicked"))?;
    container_thread
        .join()
        .map_err(|_| anyhow::anyhow!("container worker panicked"))?;
    result.context("terminal UI failed")
}

#[cfg(test)]
mod cli_tests {
    use super::*;

    #[test]
    fn startup_defaults_to_enable_and_supports_explicit_actions() {
        assert!(matches!(
            Args::try_parse_from(["mamo", "startup"]).unwrap().command,
            Some(Commands::Startup { action: None })
        ));
        for (name, expected) in [
            ("enable", startup::Action::Enable),
            ("disable", startup::Action::Disable),
            ("status", startup::Action::Status),
        ] {
            assert!(
                matches!(Args::try_parse_from(["mamo", "startup", name]).unwrap().command, Some(Commands::Startup { action: Some(value) }) if value == expected)
            );
        }
        assert!(Args::try_parse_from(["mamo", "--json", "startup"]).is_err());
    }

    #[test]
    fn menubar_accepts_sampling_interval() {
        let args = Args::try_parse_from(["mamo", "--menubar", "--interval", "2"]).unwrap();
        assert!(args.menubar);
        assert_eq!(args.interval, 2.0);
    }

    #[test]
    fn menubar_rejects_unrelated_modes() {
        for option in [
            "--json",
            "--all-users",
            "--no-containers",
            "update",
            "startup",
        ] {
            assert!(Args::try_parse_from(["mamo", "--menubar", option]).is_err());
        }
    }
}
