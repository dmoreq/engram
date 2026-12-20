//! Complete English/Vietnamese string table and parameterized headline builders.
//! Views never embed user-facing copy directly.

use crate::dashboard::data::story::{
    AnchorStatus, Moment, MomentKind, PrevDelta, SessionSummary, StoryWindow,
};
use crate::dashboard::tui::charts::{fmt_dollars_range, fmt_tok_thin};
use crate::dashboard::tui::glyphs::Glyphs;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Lang {
    #[default]
    En,
    Vi,
}

impl Lang {
    pub fn resolve(cli_flag: Option<Lang>) -> Self {
        if let Some(l) = cli_flag {
            return l;
        }
        if let Ok(v) = std::env::var("ENGRAM_LANG") {
            if let Some(l) = Self::parse(&v) {
                return l;
            }
        }
        for key in ["LC_ALL", "LANG"] {
            if let Ok(v) = std::env::var(key) {
                if v.to_ascii_lowercase().starts_with("vi") {
                    return Self::Vi;
                }
            }
        }
        Self::En
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "en" | "eng" | "english" => Some(Self::En),
            "vi" | "vie" | "vietnamese" => Some(Self::Vi),
            _ => None,
        }
    }

    pub fn tab_label(self, idx: usize, compact: bool) -> &'static str {
        match (self, idx, compact) {
            (_, 0, _) => "Recap",
            (_, 1, _) => "Replay",
            (Lang::En, 2, false) => "Memory",
            (Lang::En, 2, true) => "Mem",
            (Lang::Vi, 2, false) => "Trí nhớ",
            (Lang::Vi, 2, true) => "Nhớ",
            (Lang::En, 3, false) => "Health",
            (Lang::En, 3, true) => "Hlth",
            (Lang::Vi, 3, false) => "Sức khỏe",
            (Lang::Vi, 3, true) => "Khỏe",
            _ => "",
        }
    }

    pub fn window_label(self, w: StoryWindow) -> &'static str {
        match (self, w) {
            (Lang::En, StoryWindow::Session) => "session",
            (Lang::En, StoryWindow::Hour1) => "1h",
            (Lang::En, StoryWindow::Hours24) => "24h",
            (Lang::En, StoryWindow::Days7) => "7d",
            (Lang::Vi, StoryWindow::Session) => "phiên",
            (Lang::Vi, StoryWindow::Hour1) => "1g",
            (Lang::Vi, StoryWindow::Hours24) => "24g",
            (Lang::Vi, StoryWindow::Days7) => "7n",
        }
    }

    pub fn chip_to_check(self, n: usize) -> String {
        match self {
            Lang::En => format!("! {n} to check"),
            Lang::Vi => format!("! {n} cần xem"),
        }
    }

    pub fn cumulative_title(self) -> &'static str {
        match self {
            Lang::En => "Saved so far",
            Lang::Vi => "Tiết kiệm cộng dồn",
        }
    }

    pub fn pillars_title(self) -> &'static str {
        match self {
            Lang::En => "Where savings came from",
            Lang::Vi => "Nguồn tiết kiệm",
        }
    }

    pub fn moments_title(self) -> &'static str {
        match self {
            Lang::En => "Notable moments",
            Lang::Vi => "Khoảnh khắc đáng chú ý",
        }
    }

    pub fn checks_title(self, n: usize) -> String {
        match self {
            Lang::En => format!("To check ({n})"),
            Lang::Vi => format!("Cần xem ({n})"),
        }
    }

    pub fn sessions_title(self) -> &'static str {
        match self {
            Lang::En => "Recent sessions",
            Lang::Vi => "Các phiên gần đây",
        }
    }

    pub fn feed_title(self) -> &'static str {
        match self {
            Lang::En => "Just happened",
            Lang::Vi => "Vừa xảy ra",
        }
    }

    pub fn lanes_title(self) -> &'static str {
        match self {
            Lang::En => "Activity lanes",
            Lang::Vi => "Làn hoạt động",
        }
    }

    pub fn now_label(self) -> &'static str {
        match self {
            Lang::En => "now",
            Lang::Vi => "phiên này",
        }
    }

    pub fn empty_session(self) -> &'static str {
        match self {
            Lang::En => "Nothing yet — the first engram call will show up here.",
            Lang::Vi => "Chưa có gì — call engram đầu tiên sẽ hiện ở đây.",
        }
    }

    pub fn measured_label(self, is_estimated: bool) -> &'static str {
        match (self, is_estimated) {
            (Lang::En, false) => "measured",
            (Lang::En, true) => "estimated",
            (Lang::Vi, false) => "đo",
            (Lang::Vi, true) => "ước tính",
        }
    }

    pub fn recap_headline(
        self,
        s: &SessionSummary,
        second_looks: Option<usize>,
        glyphs: &Glyphs,
    ) -> (String, String) {
        let saved = fmt_tok_thin(s.saved_tokens);
        let src = self.measured_label(s.is_estimated);
        let dollars = fmt_dollars_range(s.dollars_low, s.dollars_high);
        let line1 = match self {
            Lang::En => format!(
                "This session engram answered {}/{} questions and saved ~{} tokens ({}), about {}.",
                s.answered, s.calls, saved, src, dollars
            ),
            Lang::Vi => format!(
                "Phiên này engram trả lời {}/{} câu hỏi và tiết kiệm ~{} token ({}), khoảng {}.",
                s.answered, s.calls, saved, src, dollars
            ),
        };
        let mut parts = Vec::new();
        match s.prev_delta {
            PrevDelta::Pct { pct, better } => {
                let arrow = if better {
                    glyphs.delta_up
                } else {
                    glyphs.delta_down
                };
                let abs = pct.unsigned_abs();
                match self {
                    Lang::En => parts.push(format!("{arrow} {abs}% vs the previous session.")),
                    Lang::Vi => parts.push(format!(
                        "{} {arrow} {abs}% so với phiên trước.",
                        if better { "Cao hơn" } else { "Thấp hơn" }
                    )),
                }
            }
            PrevDelta::SmallBase { prev_saved, .. } => match self {
                Lang::En => parts.push(format!(
                    "{} vs {} last session.",
                    saved,
                    fmt_tok_thin(prev_saved)
                )),
                Lang::Vi => parts.push(format!(
                    "{} so với {} phiên trước.",
                    saved,
                    fmt_tok_thin(prev_saved)
                )),
            },
            PrevDelta::None => {}
        }
        if let Some(n) = second_looks.filter(|&n| n > 0) {
            match self {
                Lang::En => parts.push(format!("The agent had to grep again {n} times.")),
                Lang::Vi => parts.push(format!("Agent grep lại {n} lần.")),
            }
        }
        (line1, parts.join(" "))
    }

    pub fn moment_text(self, m: &Moment) -> String {
        match &m.kind {
            MomentKind::TopSaving {
                shown, src_bytes, ..
            } => {
                if *src_bytes > 0 {
                    let kb = (*src_bytes as f64 / 1024.0).round() as usize;
                    match self {
                        Lang::En => format!("{shown} results instead of {kb} KB read"),
                        Lang::Vi => format!("{shown} kết quả thay cho {kb} KB phải đọc"),
                    }
                } else {
                    match self {
                        Lang::En => format!("{shown} results"),
                        Lang::Vi => format!("{shown} kết quả"),
                    }
                }
            }
            MomentKind::EmptyRun { count, .. } => match self {
                Lang::En => format!("returned nothing {count} times in a row: check the name"),
                Lang::Vi => format!("trả về rỗng {count} lần liền: kiểm tra lại tên symbol"),
            },
            MomentKind::MemoryBeforeEdit { mem_key, dir } => match self {
                Lang::En => format!("recalled {mem_key} right before editing {dir}"),
                Lang::Vi => format!("nhắc lại {mem_key} trước khi sửa {dir}"),
            },
        }
    }

    pub fn chapter_label(self, n: usize, title: &str) -> String {
        match self {
            Lang::En => format!("Chapter {n} · {title}"),
            Lang::Vi => format!("Chương {n} · {title}"),
        }
    }

    pub fn replay_headline(self, n: usize, titles: &[String]) -> String {
        if n == 0 {
            return self.empty_session().to_string();
        }
        let sample: Vec<&str> = titles.iter().take(3).map(String::as_str).collect();
        let list = sample.join(", ");
        match self {
            Lang::En => format!("This session went through {n} chapters: {list}."),
            Lang::Vi => format!("Phiên đi qua {n} chương: {list}."),
        }
    }

    pub fn replay_drawer_title(self, hhmm: &str, tool: &str) -> String {
        match self {
            Lang::En => format!("Call detail {hhmm} · {tool}"),
            Lang::Vi => format!("Chi tiết call {hhmm} · {tool}"),
        }
    }

    pub fn memory_headline(
        self,
        total: usize,
        recalled: usize,
        unused: usize,
        lost: usize,
    ) -> String {
        match self {
            Lang::En => {
                if lost > 0 {
                    format!("{total} notes: {recalled} recalled in the last 7 days, {unused} never used. {lost} lost their anchor.")
                } else {
                    format!("{total} notes: {recalled} recalled in the last 7 days, {unused} never used.")
                }
            }
            Lang::Vi => {
                if lost > 0 {
                    format!("{total} note: {recalled} được nhắc lại trong 7 ngày qua, {unused} chưa dùng lần nào. {lost} note mất anchor.")
                } else {
                    format!("{total} note: {recalled} được nhắc lại trong 7 ngày qua, {unused} chưa dùng lần nào.")
                }
            }
        }
    }

    pub fn memory_most_recalled(self) -> &'static str {
        match self {
            Lang::En => "Most recalled",
            Lang::Vi => "Được nhắc nhiều nhất",
        }
    }

    pub fn memory_written_week(self) -> &'static str {
        match self {
            Lang::En => "Written this week — used yet?",
            Lang::Vi => "Ghi trong tuần này · đã được dùng chưa?",
        }
    }

    pub fn memory_lost_anchor(self, n: usize) -> String {
        match self {
            Lang::En => format!("Lost anchor ({n})"),
            Lang::Vi => format!("Mất anchor ({n})"),
        }
    }

    pub fn anchor_status_text(self, status: AnchorStatus, r: &str) -> String {
        match (self, status) {
            (Lang::En, AnchorStatus::Broken) => format!("ref {r} missing or deleted"),
            (Lang::En, AnchorStatus::Modified) => format!("ref {r} changed"),
            (Lang::Vi, AnchorStatus::Broken) => format!("ref {r} đã bị xóa"),
            (Lang::Vi, AnchorStatus::Modified) => format!("ref {r} đã đổi"),
        }
    }

    pub fn health_headline(self, do_n: usize, could_n: usize) -> String {
        match self {
            Lang::En => {
                format!("{do_n} things to do and {could_n} you could do. Everything else is fine.")
            }
            Lang::Vi => {
                format!("Có {do_n} việc nên làm và {could_n} việc có thể làm. Mọi thứ khác đều ổn.")
            }
        }
    }

    pub fn health_do(self) -> &'static str {
        match self {
            Lang::En => "Do",
            Lang::Vi => "Nên làm",
        }
    }

    pub fn health_could_do(self) -> &'static str {
        match self {
            Lang::En => "Could do",
            Lang::Vi => "Có thể làm",
        }
    }

    pub fn health_fine(self) -> &'static str {
        match self {
            Lang::En => "Fine",
            Lang::Vi => "Đang ổn",
        }
    }

    pub fn footer_live(self, paused: bool) -> &'static str {
        match (self, paused) {
            (Lang::En, false) => "live",
            (Lang::En, true) => "paused",
            (Lang::Vi, false) => "live",
            (Lang::Vi, true) => "tạm dừng",
        }
    }

    pub fn footer_keys_recap(self, compact: bool) -> &'static str {
        match (self, compact) {
            (Lang::En, false) => "←/→ session · w window · 1-4 screen · Enter source · q quit",
            (Lang::En, true) => "←→ sess · 1-4 screen · q quit",
            (Lang::Vi, false) => "←/→ phiên · w cửa sổ · 1-4 màn · Enter xem nguồn · q thoát",
            (Lang::Vi, true) => "←→ phiên · 1-4 màn · q thoát",
        }
    }

    pub fn footer_keys_replay(self) -> &'static str {
        match self {
            Lang::En => "j/k row · n/p chapter · Enter detail · Esc Recap · q quit",
            Lang::Vi => "j/k dòng · n/p chương · Enter chi tiết · Esc về Recap · q thoát",
        }
    }

    pub fn footer_keys_memory(self) -> &'static str {
        match self {
            Lang::En => "j/k note · Enter timeline · / search · g global · q quit",
            Lang::Vi => "j/k note · Enter dòng thời gian · / tìm · g global · q thoát",
        }
    }

    pub fn footer_keys_health(self) -> &'static str {
        match self {
            Lang::En => "j/k item · Enter open · b eg build · q quit",
            Lang::Vi => "j/k việc · Enter mở · b eg build · q thoát",
        }
    }

    pub fn help_title(self) -> &'static str {
        match self {
            Lang::En => "Keyboard shortcuts (Esc or ? to close)",
            Lang::Vi => "Phím tắt (Esc hoặc ? để đóng)",
        }
    }
}
