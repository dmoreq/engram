//! Integration tests: dashboard context, security gates, snapshot collection, and Ratatui TestBackend rendering.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::backend::TestBackend;
use ratatui::Terminal;

use engram::dashboard::data::collect_snapshot;
use engram::dashboard::tui::resolve_dashboard_context;
use engram::dashboard::tui::state::{AppState, KeyAction, Tab};
use engram::dashboard::tui::views;

use super::common::*;

fn buffer_text(term: &Terminal<TestBackend>) -> String {
    let buf = term.backend().buffer();
    let mut out = String::new();
    for y in 0..buf.area.height {
        for x in 0..buf.area.width {
            out.push_str(buf[(x, y)].symbol());
        }
        out.push('\n');
    }
    out
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

#[test]
fn dashboard_local_rejects_tracked_engram_dir() {
    let repo = temp_repo("dash-tui-sec");
    fs::create_dir_all(repo.join(".engram")).unwrap();
    fs::write(repo.join(".engram/usage.log"), b"").unwrap();
    let run_git = |args: &[&str]| {
        let mut command = std::process::Command::new("git");
        for key in std::env::vars().map(|(k, _)| k).collect::<Vec<_>>() {
            if key.starts_with("GIT_") {
                command.env_remove(key);
            }
        }
        command.arg("-C").arg(&repo).args(args).status()
    };
    let status = run_git(&["init", "-q"]);
    if !matches!(status, Ok(s) if s.success()) {
        return;
    }
    let added = run_git(&["add", "-f", ".engram/usage.log"]).unwrap();
    assert!(added.success());

    let err = resolve_dashboard_context(Some(&repo), true)
        .err()
        .expect("tracked .engram must be rejected in --local mode");
    assert!(err.to_string().contains("git-tracked"), "{err}");
}

#[test]
fn dashboard_tui_renders_all_tabs_and_preserves_selection_on_refresh() {
    let repo = temp_repo("dash-tui-render");
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(
        repo.join("src/lib.rs"),
        "pub fn alpha() {\n    let x = 1;\n}\n",
    )
    .unwrap();
    let (code, _, _) = mem_write(&repo, "dash-note", "dashboard memory note", "fact");
    assert_eq!(code, 0);

    let log = repo.join(".engram/usage.log");
    fs::create_dir_all(log.parent().unwrap()).unwrap();
    let repo_str = repo.to_string_lossy();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as f64;
    let entries = [
        serde_json::json!({
            "ts": now - 120.0,
            "surface": "cli",
            "tool": "callers",
            "repo": repo_str.as_ref(),
            "repo_name": "dash-tui-render",
            "agent": "codex",
            "shown": 2,
            "result_count": 2,
            "latency_us": 1200.0,
            "exit_code": 0
        }),
        serde_json::json!({
            "ts": now - 60.0,
            "surface": "mcp",
            "tool": "search",
            "repo": repo_str.as_ref(),
            "repo_name": "dash-tui-render",
            "agent": "codex",
            "shown": 1,
            "latency_us": 800.0,
            "args": { "terms": "alpha" },
            "exit_code": 0
        }),
    ];
    let body = entries
        .iter()
        .map(|v| v.to_string())
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    fs::write(&log, body).unwrap();

    let snap = collect_snapshot(Some(&repo), &log, false);
    assert_eq!(snap.summary.total_calls, 2);

    let mut state = AppState::new(false, false);
    state.apply_snapshot(snap.clone(), "updated (live)".to_string());

    let mut term = Terminal::new(TestBackend::new(120, 40)).unwrap();
    term.draw(|f| views::render(f, &state)).unwrap();
    let pulse_txt = buffer_text(&term);
    assert!(pulse_txt.contains("Total Calls"), "{pulse_txt}");
    assert!(pulse_txt.contains("Pillar Token ROI"), "{pulse_txt}");
    assert!(pulse_txt.contains("Anomalies"), "{pulse_txt}");

    // Switch to Efficiency tab (2) and check funnel, tool matrix, and agent scorecard.
    state.handle_key(key(KeyCode::Char('2')));
    assert_eq!(state.tab, Tab::Efficiency);
    term.draw(|f| views::render(f, &state)).unwrap();
    let eff_txt = buffer_text(&term);
    assert!(eff_txt.contains("Tool Efficiency Matrix"), "{eff_txt}");
    assert!(eff_txt.contains("codex"), "{eff_txt}");
    assert!(eff_txt.contains("callers"), "{eff_txt}");

    // Surface filter [s] -> cli -> updates analytics consistently.
    state.handle_key(key(KeyCode::Char('s')));
    assert_eq!(state.analytics.summary.total_calls, 1);
    state.handle_key(key(KeyCode::Char('c')));
    assert_eq!(state.analytics.summary.total_calls, 2);

    // Switch to Reuse tab (3) and check pre-write search + candidate headings.
    state.handle_key(key(KeyCode::Char('3')));
    assert_eq!(state.tab, Tab::Reuse);
    term.draw(|f| views::render(f, &state)).unwrap();
    let reuse_txt = buffer_text(&term);
    assert!(reuse_txt.contains("Preventable LOC"), "{reuse_txt}");
    assert!(reuse_txt.contains("alpha"), "{reuse_txt}");

    // Switch to Memories tab (4), open detail pane, and verify note + analytics KPIs.
    state.handle_key(key(KeyCode::Char('4')));
    assert_eq!(state.tab, Tab::Memories);
    // Filter to this repository's note: the machine-wide store is read from
    // the developer's home and can hold many other notes.
    state.handle_key(key(KeyCode::Char('/')));
    for c in "dash-note".chars() {
        state.handle_key(key(KeyCode::Char(c)));
    }
    state.handle_key(key(KeyCode::Enter));
    state.handle_key(key(KeyCode::Enter));
    assert!(state.detail_open);
    term.draw(|f| views::render(f, &state)).unwrap();
    let mem_txt = buffer_text(&term);
    assert!(mem_txt.contains("Recall Utilization"), "{mem_txt}");
    assert!(mem_txt.contains("dash-note"), "{mem_txt}");
    assert!(mem_txt.contains("Note Detail"), "{mem_txt}");

    // Refresh snapshot preserves active tab, detail_open, and filters.
    state.handle_key(key(KeyCode::Char('f')));
    assert!(state.repo_filter.is_some());
    state.apply_snapshot(snap, "updated (live)".to_string());
    assert_eq!(state.tab, Tab::Memories);
    assert!(state.detail_open);
    assert!(state.repo_filter.is_some());

    // Search mode filters notes and Esc exits search mode.
    state.handle_key(key(KeyCode::Char('/')));
    assert!(state.search_mode);
    for c in "nomatch".chars() {
        state.handle_key(key(KeyCode::Char(c)));
    }
    assert!(state.filtered_notes().is_empty());
    state.handle_key(key(KeyCode::Esc));
    assert!(!state.search_mode);
    state.handle_key(key(KeyCode::Char('c')));
    assert!(state.mem_search.is_empty());

    // Narrow 80x24 viewport renders without panic.
    let mut small = Terminal::new(TestBackend::new(80, 24)).unwrap();
    small.draw(|f| views::render(f, &state)).unwrap();

    // Quit key returns KeyAction::Quit.
    assert_eq!(state.handle_key(key(KeyCode::Char('q'))), KeyAction::Quit);
}
