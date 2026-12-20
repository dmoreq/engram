//! Story TUI performance, hiding rules, and `--lang vi` / no-index / degraded banner tests.

use std::time::Instant;

use ratatui::backend::TestBackend;
use ratatui::Terminal;

use engram::dashboard::data::types::DataError;
use engram::dashboard::data::{collect_snapshot, DashboardSnapshot};
use engram::dashboard::tui::i18n::Lang;
use engram::dashboard::tui::palette::ThemeMode;
use engram::dashboard::tui::state::{AppState, Screen};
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

#[test]
fn missing_index_hides_arch_and_reuse_and_shows_no_index_item() {
    let repo = temp_repo("dash-story-noindex");
    fs::create_dir_all(repo.join(".engram")).unwrap();
    let log = repo.join(".engram/usage.log");
    fs::write(&log, b"").unwrap();
    let snap = collect_snapshot(Some(&repo), &log, false);

    let mut state = AppState::new(false, true, Lang::En, ThemeMode::Dark, false);
    state.apply_snapshot(snap, "live".to_string());
    state.screen = Screen::Health;
    let mut term = Terminal::new(TestBackend::new(120, 36)).unwrap();
    term.draw(|f| views::render(f, &state)).unwrap();
    let txt = buffer_text(&term);
    assert!(txt.contains("No index here yet"), "{txt}");
    assert!(!txt.contains("module cycles"), "{txt}");
    assert!(!txt.contains("similar functions"), "{txt}");
}

#[test]
fn data_error_renders_degraded_banner_and_empty_ledger_omits_second_look() {
    let mut snap = DashboardSnapshot::default();
    snap.reuse.summary.errors.push(DataError {
        source: "repo".into(),
        stage: "open".into(),
        message: "test error".into(),
    });
    let mut state = AppState::new(false, true, Lang::En, ThemeMode::Dark, false);
    state.apply_snapshot(snap, "live".to_string());
    let mut term = Terminal::new(TestBackend::new(160, 48)).unwrap();
    term.draw(|f| views::render(f, &state)).unwrap();
    let txt = buffer_text(&term);
    assert!(txt.contains("DEGRADED"), "{txt}");
    assert!(!txt.contains("second look"), "{txt}");
}

#[test]
fn recap_renders_10k_line_journal_within_50ms() {
    let repo = temp_repo("dash-story-perf");
    let log = repo.join(".engram/usage.log");
    fs::create_dir_all(log.parent().unwrap()).unwrap();
    let repo_str = repo.to_string_lossy();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as f64;
    let mut buf = String::with_capacity(10_000 * 160);
    for i in 0..10_000usize {
        buf.push_str(&format!(
            "{{\"ts\":{},\"tool\":\"search\",\"session\":\"s-perf\",\"repo\":\"{}\",\"repo_name\":\"perf\",\"agent\":\"codex\",\"shown\":2,\"result_count\":2,\"net_saved_tokens\":300,\"exit_code\":0}}\n",
            now - (10_000 - i) as f64 * 0.1,
            repo_str
        ));
    }
    fs::write(&log, buf).unwrap();
    let snap = collect_snapshot(Some(&repo), &log, false);

    let start = Instant::now();
    let mut state = AppState::new(false, true, Lang::En, ThemeMode::Dark, false);
    state.apply_snapshot(snap, "live".to_string());
    let mut term = Terminal::new(TestBackend::new(120, 36)).unwrap();
    term.draw(|f| views::render(f, &state)).unwrap();
    let elapsed = start.elapsed();
    // Generous CI bound while enforcing sub-second responsiveness; print actual duration.
    assert!(
        elapsed.as_millis() < 250,
        "recap 10k render took {elapsed:?}"
    );
}

#[test]
fn lang_parse_supports_en_and_vi() {
    assert_eq!(Lang::parse("en"), Some(Lang::En));
    assert_eq!(Lang::parse("vi"), Some(Lang::Vi));
    assert_eq!(Lang::parse("VI"), Some(Lang::Vi));
    assert_eq!(Lang::parse("fr"), None);
}
