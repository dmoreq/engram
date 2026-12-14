//! Pure-ASCII chart primitives and delta formatters for the analytics TUI.

use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use crate::dashboard::data::types::{DeltaMetric, HistMetric, OutcomeFunnel, TimeBucket};

use super::views::{boxed, fmt_num, Theme};

pub fn ascii_bar(ratio: f64, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    let clamped = if ratio.is_finite() {
        ratio.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let filled = (clamped * width as f64).round() as usize;
    let filled = filled.min(width);
    let mut s = String::with_capacity(width + 2);
    s.push('[');
    for i in 0..width {
        s.push(if i < filled { '#' } else { '.' });
    }
    s.push(']');
    s
}

pub fn fmt_compact(n: usize) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 10_000 {
        format!("{:.1}k", n as f64 / 1_000.0)
    } else {
        fmt_num(n)
    }
}

pub fn fmt_delta(
    m: &DeltaMetric,
    is_pp: bool,
    lower_better: bool,
    unit: &str,
    theme: &Theme,
) -> (String, Style) {
    let Some(prev) = m.previous else {
        return (
            if m.prev_base > 0 { "-" } else { "no prior" }.to_string(),
            theme.muted(),
        );
    };
    if m.prev_base < 5 {
        return (format!("was {}", m.prev_base), theme.muted());
    }
    let diff = m.current - prev;
    let text = if is_pp {
        format!("{diff:+.1}pp vs prev")
    } else if !unit.is_empty() {
        format!("{diff:+.1}{unit} vs prev")
    } else if prev > 0.0 {
        let pct = 100.0 * diff / prev;
        format!("{pct:+.1}% vs prev")
    } else {
        "new".to_string()
    };
    let style = if diff.abs() < 0.05 {
        theme.muted()
    } else {
        let good = if lower_better { diff < 0.0 } else { diff > 0.0 };
        if good {
            theme.accent()
        } else {
            theme.warn()
        }
    };
    (text, style)
}

pub fn render_histogram(
    frame: &mut Frame,
    area: Rect,
    title: &str,
    buckets: &[TimeBucket],
    metric: HistMetric,
    theme: &Theme,
) {
    let block = boxed(title, theme);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    if inner.height < 2 || inner.width < 12 {
        return;
    }
    if buckets.is_empty() {
        frame.render_widget(
            Paragraph::new(Span::styled("No activity in window", theme.muted())),
            inner,
        );
        return;
    }

    let values: Vec<usize> = buckets
        .iter()
        .map(|b| match metric {
            HistMetric::Calls => b.calls,
            HistMetric::SavedTokens => b.saved_tokens,
        })
        .collect();
    let peak = values.iter().copied().max().unwrap_or(0);
    let chart_h = (inner.height as usize).saturating_sub(1).clamp(1, 6);
    let y_w = 6usize;
    let plot_w = (inner.width as usize).saturating_sub(y_w + 2);
    if plot_w < buckets.len() {
        frame.render_widget(
            Paragraph::new(Span::styled(
                format!("peak {} ({} buckets)", fmt_compact(peak), buckets.len()),
                theme.muted(),
            )),
            inner,
        );
        return;
    }
    let col_step = (plot_w / buckets.len()).max(1);
    let mut lines: Vec<Line<'_>> = Vec::with_capacity(chart_h + 1);

    for row in 0..chart_h {
        let level_idx = chart_h - row;
        let tick = if row == 0 {
            fmt_compact(peak)
        } else if row + 1 == chart_h {
            "0".to_string()
        } else {
            String::new()
        };
        let mut spans = vec![Span::styled(format!("{tick:>5} |"), theme.muted())];
        for (i, &val) in values.iter().enumerate() {
            let filled_rows = if peak == 0 {
                0
            } else {
                ((val as f64 / peak as f64) * chart_h as f64).ceil() as usize
            };
            let ch = if filled_rows >= level_idx && val > 0 {
                if buckets[i].incomplete {
                    ':'
                } else {
                    '#'
                }
            } else if row + 1 == chart_h {
                '.'
            } else {
                ' '
            };
            let pad = " ".repeat(col_step.saturating_sub(1));
            let style = if ch == '#' {
                theme.accent()
            } else if ch == ':' {
                theme.warn()
            } else {
                theme.muted()
            };
            spans.push(Span::styled(format!(" {ch}{pad}"), style));
        }
        lines.push(Line::from(spans));
    }

    let first = buckets.first().map(|b| b.label.as_str()).unwrap_or("");
    let last = buckets
        .last()
        .map(|b| {
            if b.incomplete {
                format!("{}*", b.label)
            } else {
                b.label.clone()
            }
        })
        .unwrap_or_default();
    let mid = buckets
        .get(buckets.len() / 2)
        .map(|b| b.label.as_str())
        .unwrap_or("");
    let axis = format!(
        "{:>7}{first:<w1$}{mid:^w2$}{last:>w3$}",
        "",
        w1 = plot_w / 3,
        w2 = plot_w / 3,
        w3 = plot_w.saturating_sub(2 * (plot_w / 3)),
    );
    lines.push(Line::from(Span::styled(axis, theme.muted())));

    frame.render_widget(Paragraph::new(lines), inner);
}

pub fn render_outcome_funnel(frame: &mut Frame, area: Rect, funnel: &OutcomeFunnel, theme: &Theme) {
    let block = boxed("Outcome & Surface Funnel", theme);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.height < 2 || inner.width < 20 {
        return;
    }

    let total = funnel.ok + funnel.empty_miss + funnel.usage_ambig + funnel.engine_err;
    let bar_w = (inner.width as usize).saturating_sub(4).clamp(10, 48);
    let mut bar = String::with_capacity(bar_w);
    if let Some(total_nz) = std::num::NonZeroUsize::new(total) {
        let ok_w = (funnel.ok * bar_w) / total_nz;
        let miss_w = (funnel.empty_miss * bar_w) / total_nz;
        let amb_w = (funnel.usage_ambig * bar_w) / total_nz;
        let err_w = bar_w.saturating_sub(ok_w + miss_w + amb_w);
        bar.push_str(&"=".repeat(ok_w));
        bar.push_str(&"-".repeat(miss_w));
        bar.push_str(&":".repeat(amb_w));
        bar.push_str(&"!".repeat(err_w));
    } else {
        bar.push_str(&".".repeat(bar_w));
    }

    let surf_total = funnel.cli_calls + funnel.mcp_calls;
    let cli_pct = if surf_total > 0 {
        100.0 * funnel.cli_calls as f64 / surf_total as f64
    } else {
        0.0
    };
    let mcp_pct = if surf_total > 0 { 100.0 - cli_pct } else { 0.0 };

    let lines = vec![
        Line::from(vec![
            Span::raw(" ["),
            Span::styled(bar, theme.accent()),
            Span::raw("]"),
        ]),
        Line::from(vec![
            Span::styled(format!(" =ok:{} ", fmt_num(funnel.ok)), theme.accent()),
            Span::styled(
                format!("-miss:{} ", fmt_num(funnel.empty_miss)),
                theme.warn(),
            ),
            Span::styled(
                format!(":usage:{} ", fmt_num(funnel.usage_ambig)),
                theme.muted(),
            ),
            Span::styled(format!("!err:{} ", fmt_num(funnel.engine_err)), theme.err()),
            Span::styled(
                format!(
                    "| stale:{} trunc:{} | cli {cli_pct:.0}% mcp {mcp_pct:.0}%",
                    fmt_num(funnel.stale),
                    fmt_num(funnel.truncated)
                ),
                theme.muted(),
            ),
        ]),
    ];
    frame.render_widget(Paragraph::new(lines), inner);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_primitives_emit_only_ascii() {
        let bar = ascii_bar(0.42, 10);
        assert!(bar.is_ascii());
        assert_eq!(bar, "[####......]");
        assert_eq!(ascii_bar(f64::NAN, 4), "[....]");

        let theme = Theme::resolve(false);
        let small = DeltaMetric {
            current: 4.0,
            previous: Some(2.0),
            prev_base: 2,
        };
        assert_eq!(fmt_delta(&small, false, false, "", &theme).0, "was 2");

        let large = DeltaMetric {
            current: 100.0,
            previous: Some(80.0),
            prev_base: 20,
        };
        assert_eq!(
            fmt_delta(&large, false, false, "", &theme).0,
            "+25.0% vs prev"
        );
    }
}
