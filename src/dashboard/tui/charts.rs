//! Story TUI chart primitives: cumulative sparkline, proportional bars,
//! wide-mode activity lanes, and thin numeric formatters.

use ratatui::style::Style;
use ratatui::text::{Line, Span};

use super::glyphs::Glyphs;
use super::i18n::Lang;
use super::palette::Palette;

pub fn fmt_tok_thin(n: usize) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 100_000 {
        format!("{}k", (n as f64 / 1_000.0).round() as usize)
    } else if n >= 1_000 {
        format!("{:.1}k", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

pub fn fmt_ms_thin(ms: f64) -> String {
    if ms >= 10.0 {
        format!("{} ms", ms.round() as usize)
    } else {
        format!("{ms:.1} ms")
    }
}

pub fn fmt_dollars_range(lo: f64, hi: f64) -> String {
    format!("${lo:.2}–{hi:.2}")
}

pub fn fmt_duration(secs: u64, lang: Lang) -> String {
    let mins = (secs / 60).max(1);
    if mins >= 60 {
        let h = mins / 60;
        let m = mins % 60;
        match lang {
            Lang::En => format!("{h}h {m}m"),
            Lang::Vi => format!("{h}g {m}p"),
        }
    } else {
        match lang {
            Lang::En => format!("{mins}m"),
            Lang::Vi => format!("{mins} phút"),
        }
    }
}

pub fn fmt_hhmm(ts_secs: f64) -> String {
    let secs = ts_secs.max(0.0) as i64;
    let tod = secs.rem_euclid(86_400);
    format!("{:02}:{:02}", tod / 3600, (tod % 3600) / 60)
}

pub fn fmt_hhmmss(ts_secs: f64) -> String {
    let secs = ts_secs.max(0.0) as i64;
    let tod = secs.rem_euclid(86_400);
    format!("{:02}:{:02}:{:02}", tod / 3600, (tod % 3600) / 60, tod % 60)
}

pub fn fmt_num_thin(n: usize) -> String {
    crate::journal::format_number_with_commas(n)
}

/// Resample cumulative running values to `width` cells; newest cell renders in full `ok`.
pub fn render_spark(
    values: &[usize],
    width: usize,
    glyphs: &Glyphs,
    pal: &Palette,
) -> Vec<Span<'static>> {
    if width == 0 {
        return Vec::new();
    }
    if values.is_empty() {
        let track = glyphs.bar_track.repeat(width);
        return vec![Span::styled(track, pal.subtle())];
    }
    let max_val = values.iter().copied().max().unwrap_or(1).max(1);
    let levels = glyphs.spark.len();
    let mut out = Vec::with_capacity(width);
    for i in 0..width {
        let src_idx = if width == 1 {
            values.len() - 1
        } else {
            (i * (values.len() - 1)) / (width - 1)
        };
        let v = values[src_idx];
        let bucket = ((v as f64 / max_val as f64) * (levels - 1) as f64).round() as usize;
        let ch = glyphs.spark[bucket.min(levels - 1)];
        let style = if i + 1 == width {
            pal.ok()
        } else {
            pal.muted()
        };
        out.push(Span::styled(ch.to_string(), style));
    }
    out
}

/// Fixed-width horizontal proportional bar using Story fill/track glyphs.
pub fn render_bar(
    ratio: f64,
    width: usize,
    glyphs: &Glyphs,
    fill_style: Style,
    track_style: Style,
) -> Vec<Span<'static>> {
    if width == 0 {
        return Vec::new();
    }
    let clamped = if ratio.is_finite() {
        ratio.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let filled = (clamped * width as f64).round() as usize;
    let filled = filled.min(width);
    let empty = width.saturating_sub(filled);
    vec![
        Span::styled(glyphs.bar_fill.repeat(filled), fill_style),
        Span::styled(glyphs.bar_track.repeat(empty), track_style),
    ]
}

/// Render 3 activity lanes (`engram`, optional `grep`, optional `edit`) for wide mode.
pub fn render_activity_lanes(
    engram: &[bool],
    grep: &[Option<bool>],
    edits: &[usize],
    has_ledger: bool,
    glyphs: &Glyphs,
    pal: &Palette,
) -> Vec<Line<'static>> {
    let mut eg_spans = vec![Span::styled("engram ", pal.muted())];
    for &ok in engram {
        if ok {
            eg_spans.push(Span::styled(glyphs.engram_call, pal.ok()));
        } else {
            eg_spans.push(Span::styled(glyphs.error, pal.danger()));
        }
    }
    let mut lines = vec![Line::from(eg_spans)];
    if has_ledger {
        let mut g_spans = vec![Span::styled("grep   ", pal.muted())];
        for slot in grep {
            match slot {
                Some(true) => g_spans.push(Span::styled(glyphs.second_look, pal.warn())),
                Some(false) => g_spans.push(Span::styled(glyphs.neutral, pal.subtle())),
                None => g_spans.push(Span::raw(" ")),
            }
        }
        lines.push(Line::from(g_spans));

        let mut e_spans = vec![Span::styled("edit   ", pal.muted())];
        for &count in edits {
            if count > 0 {
                e_spans.push(Span::styled(glyphs.edit, pal.subtle()));
            } else {
                e_spans.push(Span::raw(" "));
            }
        }
        lines.push(Line::from(e_spans));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thin_formatters_match_handoff_examples() {
        assert_eq!(fmt_tok_thin(212_000), "212k");
        assert_eq!(fmt_tok_thin(13_000), "13.0k");
        assert_eq!(fmt_tok_thin(850), "850");
        assert_eq!(fmt_ms_thin(1.9), "1.9 ms");
        assert_eq!(fmt_ms_thin(4.0), "4.0 ms");
        assert_eq!(fmt_ms_thin(12.3), "12 ms");
        assert_eq!(fmt_dollars_range(0.03, 0.06), "$0.03–0.06");
    }
}
