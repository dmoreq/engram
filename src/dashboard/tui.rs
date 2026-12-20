//! Interactive terminal UI (Ratatui + Crossterm) for the engram Story dashboard.

pub mod charts;
pub mod glyphs;
pub mod i18n;
pub mod palette;
pub mod recap_print;
pub mod state;
pub mod views;

use std::io::{self, Stdout};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use crossterm::event::{self, Event};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;

use crate::dashboard::data::{self, story::AnchorIssue, DashboardSnapshot};
use crate::db;
use crate::error::{EgError, Result};
use i18n::Lang;
use palette::ThemeMode;
use state::{AppState, KeyAction};

pub struct DashboardOpts<'a> {
    pub root: Option<&'a Path>,
    pub local: bool,
    pub refresh_ms: u64,
    pub no_color: bool,
    pub recap: bool,
    pub lang: Option<Lang>,
    pub theme: ThemeMode,
}

pub struct DashboardContext {
    pub root_path: Option<PathBuf>,
    pub log_path: PathBuf,
    pub is_global: bool,
}

/// Resolve dashboard log/root paths and enforce `--local` journal security gates.
pub fn resolve_dashboard_context(root: Option<&Path>, local: bool) -> Result<DashboardContext> {
    let root_path: Option<PathBuf> = if local && root.is_none() {
        match crate::walk::discover_root(None) {
            Ok(root) => Some(root),
            Err(e) => {
                return Err(EgError::Usage(format!(
                    "--local needs a resolvable repository root: {e}"
                )))
            }
        }
    } else {
        root.map(Path::to_path_buf)
    };

    let log_path = if local {
        let r = root_path
            .as_deref()
            .ok_or_else(|| EgError::Usage("--local needs a repository root".to_string()))?;
        crate::db::reject_unsafe_journal(r)?;
        crate::journal::usage_log_path(r)
    } else {
        db::global_usage_log_path().unwrap_or_else(|_| PathBuf::from("usage.log"))
    };

    Ok(DashboardContext {
        root_path,
        log_path,
        is_global: !local,
    })
}

struct TerminalGuard {
    terminal: Terminal<CrosstermBackend<Stdout>>,
}

impl TerminalGuard {
    fn enter() -> io::Result<Self> {
        enable_raw_mode()?;
        let mut stdout = io::stdout();
        if let Err(e) = execute!(stdout, EnterAlternateScreen) {
            let _ = disable_raw_mode();
            return Err(e);
        }
        let backend = CrosstermBackend::new(stdout);
        match Terminal::new(backend) {
            Ok(terminal) => Ok(Self { terminal }),
            Err(e) => {
                let _ = disable_raw_mode();
                let _ = execute!(io::stdout(), LeaveAlternateScreen);
                Err(e)
            }
        }
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(self.terminal.backend_mut(), LeaveAlternateScreen);
        let _ = self.terminal.show_cursor();
    }
}

fn install_panic_hook() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), LeaveAlternateScreen, crossterm::cursor::Show);
        prev(info);
    }));
}

enum WorkerMsg {
    Snapshot(Box<DashboardSnapshot>),
    Anchors(Vec<AnchorIssue>),
    BuildDone(std::result::Result<String, String>),
    ReplayHint(Option<String>),
    Error(String),
}

fn spawn_fetch_worker(ctx: &DashboardContext, tx: mpsc::Sender<WorkerMsg>) {
    let root = ctx.root_path.clone();
    let log = ctx.log_path.clone();
    let global = ctx.is_global;
    thread::spawn(move || {
        if !global {
            if let Some(r) = root.as_deref() {
                if let Err(err) = crate::db::reject_unsafe_journal(r) {
                    let _ = tx.send(WorkerMsg::Error(err.to_string()));
                    return;
                }
            }
        }
        let snap = data::collect_snapshot(root.as_deref(), &log, global);
        let _ = tx.send(WorkerMsg::Snapshot(Box::new(snap)));
    });
}

fn spawn_anchors_worker(root: Option<PathBuf>, tx: mpsc::Sender<WorkerMsg>) {
    thread::spawn(move || {
        let issues = data::story::memory_index::collect_anchor_issues(root.as_deref());
        let _ = tx.send(WorkerMsg::Anchors(issues));
    });
}

fn spawn_build_worker(root: Option<PathBuf>, tx: mpsc::Sender<WorkerMsg>) {
    thread::spawn(move || {
        let res = crate::build::run_build(root.as_deref(), false, 0.2)
            .map(|(line, _, _)| line.trim().to_string())
            .map_err(|e| e.to_string());
        let _ = tx.send(WorkerMsg::BuildDone(res));
    });
}

fn spawn_hint_worker(root: Option<PathBuf>, target: String, tx: mpsc::Sender<WorkerMsg>) {
    thread::spawn(move || {
        let hint = data::story::lookup_empty_call_hint(root.as_deref(), &target);
        let _ = tx.send(WorkerMsg::ReplayHint(hint));
    });
}

pub fn run_tui(opts: &DashboardOpts<'_>) -> Result<()> {
    let ctx = resolve_dashboard_context(opts.root, opts.local)?;
    install_panic_hook();
    let mut guard = TerminalGuard::enter()
        .map_err(|e| EgError::Internal(format!("failed to initialize terminal: {e}")))?;

    let lang = Lang::resolve(opts.lang);
    let mut state = AppState::new(ctx.is_global, opts.no_color, lang, opts.theme, false);
    state.paused = opts.refresh_ms == 0;
    let (tx, rx) = mpsc::channel::<WorkerMsg>();
    let mut in_flight = true;
    spawn_fetch_worker(&ctx, tx.clone());

    let interval = (opts.refresh_ms > 0).then(|| Duration::from_millis(opts.refresh_ms.max(250)));
    let mut last_tick = Instant::now();
    let mut dirty = true;

    loop {
        let (msg_dirty, need_refresh) = drain_worker_msgs(&rx, &mut state, &mut in_flight);
        dirty |= msg_dirty;
        if need_refresh && !in_flight {
            in_flight = true;
            last_tick = Instant::now();
            spawn_fetch_worker(&ctx, tx.clone());
            spawn_anchors_worker(ctx.root_path.clone(), tx.clone());
        }

        if let Some(iv) = interval {
            if !in_flight && last_tick.elapsed() >= iv {
                in_flight = true;
                last_tick = Instant::now();
                spawn_fetch_worker(&ctx, tx.clone());
            }
        }

        if dirty {
            guard
                .terminal
                .draw(|f| views::render(f, &state))
                .map_err(|e| EgError::Internal(format!("terminal draw failed: {e}")))?;
            dirty = false;
        }

        if event::poll(Duration::from_millis(100))
            .map_err(|e| EgError::Internal(format!("terminal poll failed: {e}")))?
        {
            let ev = event::read()
                .map_err(|e| EgError::Internal(format!("terminal read failed: {e}")))?;
            let (redraw, action) = handle_terminal_event(&mut state, ev);
            dirty |= redraw;
            match action {
                KeyAction::Quit => break,
                KeyAction::Refresh if !in_flight => {
                    in_flight = true;
                    last_tick = Instant::now();
                    spawn_fetch_worker(&ctx, tx.clone());
                }
                KeyAction::RunBuild => {
                    spawn_build_worker(ctx.root_path.clone(), tx.clone());
                }
                KeyAction::LoadAnchors => {
                    spawn_anchors_worker(ctx.root_path.clone(), tx.clone());
                }
                KeyAction::LookupReplayHint { target } => {
                    spawn_hint_worker(ctx.root_path.clone(), target, tx.clone());
                }
                KeyAction::Refresh | KeyAction::None => {}
            }
        }
    }

    Ok(())
}

/// Apply every queued worker message; returns `(needs_redraw, trigger_refresh)`.
fn drain_worker_msgs(
    rx: &mpsc::Receiver<WorkerMsg>,
    state: &mut AppState,
    in_flight: &mut bool,
) -> (bool, bool) {
    let mut changed = false;
    let mut refresh = false;
    while let Ok(msg) = rx.try_recv() {
        changed = true;
        match msg {
            WorkerMsg::Snapshot(snap) => {
                *in_flight = false;
                state.apply_snapshot(*snap, "live".to_string());
            }
            WorkerMsg::Anchors(issues) => state.apply_anchors(issues),
            WorkerMsg::BuildDone(res) => {
                state.build_in_flight = false;
                match res {
                    Ok(line) => {
                        state.status_text = line;
                        state.error_banner = None;
                        refresh = true;
                    }
                    Err(err) => {
                        state.error_banner = Some(format!("eg build failed: {err}"));
                    }
                }
            }
            WorkerMsg::ReplayHint(hint) => state.replay_hint = hint,
            WorkerMsg::Error(err) => {
                *in_flight = false;
                state.status_text = "error".to_string();
                state.error_banner = Some(err);
            }
        }
    }
    (changed, refresh)
}

fn handle_terminal_event(state: &mut AppState, event: Event) -> (bool, KeyAction) {
    match event {
        Event::Key(key) => (true, state.handle_key(key)),
        Event::Resize(_, _) => (true, KeyAction::None),
        _ => (false, KeyAction::None),
    }
}
