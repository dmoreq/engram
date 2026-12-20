//! Story TUI glyph table with UTF-8 default and ASCII fallback for non-UTF-8 locales.
//! This is the sole module authorized to hold block/sparkline characters (`\u{2581}`-`\u{258F}`).

use ratatui::symbols::border;

#[derive(Debug, Clone, Copy)]
pub struct Glyphs {
    pub is_ascii: bool,
    pub ok: &'static str,
    pub warn: &'static str,
    pub error: &'static str,
    pub neutral: &'static str,
    pub second_look: &'static str,
    pub edit: &'static str,
    pub engram_call: &'static str,
    pub bar_fill: &'static str,
    pub bar_track: &'static str,
    pub spark: &'static [char],
    pub rail_top: &'static str,
    pub rail_mid: &'static str,
    pub rail_end: &'static str,
    pub rail_vert: &'static str,
    pub rule: &'static str,
    pub prev_session: &'static str,
    pub enter: &'static str,
    pub delta_up: &'static str,
    pub delta_down: &'static str,
    pub borders: border::Set<'static>,
}

const SPARK_UTF8: &[char] = &['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
const SPARK_ASCII: &[char] = &['.', ':', '-', '=', '+', '*', '#', '%', '@'];

const BOX_UTF8: border::Set<'static> = border::Set {
    top_left: "┌",
    top_right: "┐",
    bottom_left: "└",
    bottom_right: "┘",
    vertical_left: "│",
    vertical_right: "│",
    horizontal_top: "─",
    horizontal_bottom: "─",
};

const BOX_ASCII: border::Set<'static> = border::Set {
    top_left: "+",
    top_right: "+",
    bottom_left: "+",
    bottom_right: "+",
    vertical_left: "|",
    vertical_right: "|",
    horizontal_top: "-",
    horizontal_bottom: "-",
};

impl Glyphs {
    pub fn utf8() -> Self {
        Self {
            is_ascii: false,
            ok: "+",
            warn: "!",
            error: "x",
            neutral: "·",
            second_look: "▲",
            edit: "│",
            engram_call: "●",
            bar_fill: "█",
            bar_track: "░",
            spark: SPARK_UTF8,
            rail_top: "─┬─",
            rail_mid: "─┼─",
            rail_end: "─┴─",
            rail_vert: "│",
            rule: "─",
            prev_session: "‹",
            enter: "↵",
            delta_up: "▲",
            delta_down: "▼",
            borders: BOX_UTF8,
        }
    }

    pub fn ascii() -> Self {
        Self {
            is_ascii: true,
            ok: "+",
            warn: "!",
            error: "x",
            neutral: ".",
            second_look: "^",
            edit: "|",
            engram_call: "o",
            bar_fill: "#",
            bar_track: ".",
            spark: SPARK_ASCII,
            rail_top: "-+-",
            rail_mid: "-+-",
            rail_end: "-+-",
            rail_vert: "|",
            rule: "-",
            prev_session: "<",
            enter: "Enter",
            delta_up: "^",
            delta_down: "v",
            borders: BOX_ASCII,
        }
    }

    pub fn detect(force_ascii: bool) -> Self {
        if force_ascii || locale_lacks_utf8() {
            Self::ascii()
        } else {
            Self::utf8()
        }
    }
}

fn locale_lacks_utf8() -> bool {
    let val = std::env::var("LC_ALL")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var("LANG").ok().filter(|s| !s.is_empty()));
    let Some(locale) = val else {
        return false;
    };
    let lower = locale.to_ascii_lowercase();
    !(lower.contains("utf-8") || lower.contains("utf8"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_glyphs_contain_only_ascii() {
        let g = Glyphs::ascii();
        for s in [
            g.ok,
            g.warn,
            g.error,
            g.neutral,
            g.second_look,
            g.edit,
            g.engram_call,
            g.bar_fill,
            g.bar_track,
            g.rail_top,
            g.rail_mid,
            g.rail_end,
            g.rail_vert,
            g.rule,
            g.prev_session,
            g.enter,
            g.delta_up,
            g.delta_down,
        ] {
            assert!(s.is_ascii(), "non-ascii glyph: {s:?}");
        }
        assert!(g.spark.iter().all(|c| c.is_ascii()));
    }
}
