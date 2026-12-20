//! Integration tests: dashboard context, security gates, Story TUI rendering across
//! 80x24 / 120x36 / 160x48 in EN and VI, ASCII fallback, no-color, and --recap determinism.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::backend::TestBackend;
use ratatui::Terminal;

use engram::dashboard::data::collect_snapshot;
use engram::dashboard::tui::i18n::Lang;
use engram::dashboard::tui::palette::ThemeMode;
use engram::dashboard::tui::recap_print::render_recap_text;
use engram::dashboard::tui::resolve_dashboard_context;
use engram::dashboard::tui::state::{AppState, KeyAction, Screen};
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

fn write_fixture_log(repo: &std::path::Path) -> std::path::PathBuf {
    let log = repo.join(".engram/usage.log");
    fs::create_dir_all(log.parent().unwrap()).unwrap();
    let repo_str = repo.to_string_lossy();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as f64;
    let entries = [
        serde_json::json!({
            "ts": now - 900.0,
            "surface": "mcp",
            "tool": "search",
            "session": "sess-1",
            "repo": repo_str.as_ref(),
            "repo_name": "dash-story",
            "agent": "codex",
            "shown": 5,
            "result_count": 5,
            "src_bytes": 40960,
            "output_bytes": 512,
            "net_saved_tokens": 13000,
            "latency_us": 1900.0,
            "args": { "terms": "stale-ref anchor" },
            "exit_code": 0
        }),
        serde_json::json!({
            "ts": now - 840.0,
            "surface": "mcp",
            "tool": "mem_query",
            "session": "sess-1",
            "repo": repo_str.as_ref(),
            "repo_name": "dash-story",
            "agent": "codex",
            "shown": 1,
            "result_count": 1,
            "net_saved_tokens": 600,
            "mem_keys": ["dash-note"],
            "latency_us": 1100.0,
            "args": { "terms": "dash-note" },
            "exit_code": 0
        }),
        serde_json::json!({
            "ts": now - 600.0,
            "surface": "mcp",
            "tool": "impact",
            "session": "sess-1",
            "repo": repo_str.as_ref(),
            "repo_name": "dash-story",
            "agent": "codex",
            "shown": 0,
            "result_count": 0,
            "latency_us": 800.0,
            "args": { "target": "MissingSym" },
            "exit_code": 1
        }),
        serde_json::json!({
            "ts": now - 595.0,
            "surface": "mcp",
            "tool": "impact",
            "session": "sess-1",
            "repo": repo_str.as_ref(),
            "repo_name": "dash-story",
            "agent": "codex",
            "shown": 0,
            "result_count": 0,
            "latency_us": 700.0,
            "args": { "target": "MissingSym" },
            "exit_code": 1
        }),
        serde_json::json!({
            "ts": now - 590.0,
            "surface": "mcp",
            "tool": "impact",
            "session": "sess-1",
            "repo": repo_str.as_ref(),
            "repo_name": "dash-story",
            "agent": "codex",
            "shown": 0,
            "result_count": 0,
            "latency_us": 700.0,
            "args": { "target": "MissingSym" },
            "exit_code": 1
        }),
    ];
    let body = entries
        .iter()
        .map(|v| v.to_string())
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    fs::write(&log, body).unwrap();
    log
}

#[test]
fn story_screens_render_en_and_vi_across_all_widths() {
    let repo = temp_repo("dash-story-render");
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn alpha() {}\n").unwrap();
    let (code, _, _) = mem_write(&repo, "dash-note", "story dashboard note", "fact");
    assert_eq!(code, 0);
    let log = write_fixture_log(&repo);
    let snap = collect_snapshot(Some(&repo), &log, false);

    for lang in [Lang::En, Lang::Vi] {
        for (w, h) in [(80, 24), (120, 36), (160, 48)] {
            let mut state = AppState::new(false, false, lang, ThemeMode::Dark, false);
            state.apply_snapshot(snap.clone(), "live".to_string());
            let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();

            for (key_ch, expected_screen) in [
                ('1', Screen::Recap),
                ('2', Screen::Replay),
                ('3', Screen::Memory),
                ('4', Screen::Health),
            ] {
                state.handle_key(key(KeyCode::Char(key_ch)));
                assert_eq!(state.screen, expected_screen);
                term.draw(|f| views::render(f, &state)).unwrap();
                let txt = buffer_text(&term);
                assert!(
                    txt.contains("ngram"),
                    "missing wordmark at {w}x{h} {lang:?}"
                );
                assert!(!txt.contains("5 Details"), "legacy tab 5 must not exist");
            }
        }
    }
}

#[test]
fn story_drawers_filters_ticker_and_ascii_fallback() {
    let repo = temp_repo("dash-story-keys");
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn beta() {}\n").unwrap();
    let log = write_fixture_log(&repo);
    let snap = collect_snapshot(Some(&repo), &log, false);

    let mut state = AppState::new(false, true, Lang::En, ThemeMode::Light, true);
    state.apply_snapshot(snap.clone(), "live".to_string());

    let mut term = Terminal::new(TestBackend::new(120, 36)).unwrap();
    term.draw(|f| views::render(f, &state)).unwrap();
    let recap_txt = buffer_text(&term);
    assert!(recap_txt.contains("measured"), "{recap_txt}");
    assert!(recap_txt.contains("Graph"), "{recap_txt}");
    assert!(recap_txt.contains("Notable moments"), "{recap_txt}");

    // Live refresh with a new entry triggers 5s ticker while keeping cursor/screen.
    state.handle_key(key(KeyCode::Char('2')));
    state.handle_key(key(KeyCode::Enter));
    assert!(state.replay_drawer_open);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as f64;
    let extra = serde_json::json!({
        "ts": now - 10.0,
        "surface": "mcp",
        "tool": "search",
        "session": "sess-1",
        "repo": repo.to_string_lossy().as_ref(),
        "repo_name": "dash-story",
        "agent": "codex",
        "shown": 5,
        "result_count": 5,
        "net_saved_tokens": 13000,
        "exit_code": 0
    });
    let mut existing = fs::read_to_string(&log).unwrap();
    existing.push_str(&format!("{extra}\n"));
    fs::write(&log, existing).unwrap();
    let updated = collect_snapshot(Some(&repo), &log, false);
    state.apply_snapshot(updated, "live".to_string());
    assert_eq!(state.screen, Screen::Replay);
    assert!(state.replay_drawer_open);
    assert!(state.active_ticker().is_some());

    // Help overlay opens with ? and closes with Esc.
    state.handle_key(key(KeyCode::Char('?')));
    assert!(state.help_open);
    state.handle_key(key(KeyCode::Esc));
    assert!(!state.help_open);

    // Health screen key b requests RunBuild.
    state.handle_key(key(KeyCode::Char('4')));
    assert_eq!(
        state.handle_key(key(KeyCode::Char('b'))),
        KeyAction::RunBuild
    );

    // Quit key returns KeyAction::Quit.
    assert_eq!(state.handle_key(key(KeyCode::Char('q'))), KeyAction::Quit);
}

#[test]
fn recap_print_is_deterministic_and_handles_empty_journal() {
    let repo = temp_repo("dash-story-recap");
    let log = repo.join(".engram/usage.log");
    fs::create_dir_all(log.parent().unwrap()).unwrap();
    let empty = render_recap_text(
        Some(&repo),
        true,
        true,
        Some(Lang::En),
        ThemeMode::Dark,
        Some(100),
    )
    .unwrap();
    assert!(empty.contains("Nothing yet"), "{empty}");

    write_fixture_log(&repo);
    let r1 = render_recap_text(
        Some(&repo),
        true,
        true,
        Some(Lang::En),
        ThemeMode::Dark,
        Some(100),
    )
    .unwrap();
    let r2 = render_recap_text(
        Some(&repo),
        true,
        true,
        Some(Lang::En),
        ThemeMode::Dark,
        Some(100),
    )
    .unwrap();
    assert_eq!(r1, r2);
    assert!(r1.contains("answered"), "{r1}");
    assert!(r1.contains("measured"), "{r1}");
}
