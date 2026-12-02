//! Shibumi Utilitarian theme tokens and ASCII-safe formatters for the TUI.

use ratatui::style::{Color, Modifier, Style};
use ratatui::symbols::border;

pub const ASCII_BORDERS: border::Set<'static> = border::Set {
    top_left: "+",
    top_right: "+",
    bottom_left: "+",
    bottom_right: "+",
    vertical_left: "|",
    vertical_right: "|",
    horizontal_top: "-",
    horizontal_bottom: "-",
};

#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub no_color: bool,
    pub bg: Color,
    pub surface: Color,
    pub border: Color,
    pub text: Color,
    pub muted: Color,
    pub accent: Color,
    pub warn: Color,
    pub err: Color,
    pub highlight_bg: Color,
}

impl Theme {
    pub fn resolve(dark: bool, no_color: bool) -> Self {
        if no_color {
            return Self {
                no_color: true,
                bg: Color::Reset,
                surface: Color::Reset,
                border: Color::Reset,
                text: Color::Reset,
                muted: Color::Reset,
                accent: Color::Reset,
                warn: Color::Reset,
                err: Color::Reset,
                highlight_bg: Color::Reset,
            };
        }
        if dark {
            Self {
                no_color: false,
                bg: Color::Rgb(23, 22, 20),
                surface: Color::Rgb(32, 31, 28),
                border: Color::Rgb(92, 87, 78),
                text: Color::Rgb(234, 230, 221),
                muted: Color::Rgb(166, 159, 146),
                accent: Color::Rgb(104, 163, 137),
                warn: Color::Rgb(217, 147, 76),
                err: Color::Rgb(224, 114, 104),
                highlight_bg: Color::Rgb(46, 44, 39),
            }
        } else {
            Self {
                no_color: false,
                bg: Color::Rgb(246, 244, 239),
                surface: Color::Rgb(253, 252, 249),
                border: Color::Rgb(122, 116, 104),
                text: Color::Rgb(36, 33, 28),
                muted: Color::Rgb(92, 87, 78),
                accent: Color::Rgb(47, 93, 75),
                warn: Color::Rgb(148, 84, 20),
                err: Color::Rgb(156, 47, 40),
                highlight_bg: Color::Rgb(232, 228, 218),
            }
        }
    }

    pub fn base(&self) -> Style {
        Style::default().fg(self.text).bg(self.bg)
    }

    pub fn surface(&self) -> Style {
        Style::default().fg(self.text).bg(self.surface)
    }

    pub fn border(&self) -> Style {
        Style::default().fg(self.border).bg(self.surface)
    }

    pub fn muted(&self) -> Style {
        Style::default().fg(self.muted)
    }

    pub fn accent(&self) -> Style {
        Style::default()
            .fg(self.accent)
            .add_modifier(Modifier::BOLD)
    }

    pub fn warn(&self) -> Style {
        Style::default().fg(self.warn).add_modifier(Modifier::BOLD)
    }

    pub fn err(&self) -> Style {
        Style::default().fg(self.err).add_modifier(Modifier::BOLD)
    }

    pub fn selected_row(&self) -> Style {
        if self.no_color {
            Style::default().add_modifier(Modifier::REVERSED)
        } else {
            Style::default()
                .bg(self.highlight_bg)
                .fg(self.text)
                .add_modifier(Modifier::BOLD)
        }
    }
}

pub fn fmt_num(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

pub fn fmt_pct(v: Option<f64>) -> String {
    match v {
        Some(n) => format!("{n:.1}%"),
        None => "-".to_string(),
    }
}

pub fn fmt_ms(v: Option<f64>) -> String {
    match v {
        Some(n) => format!("{n:.1}"),
        None => "-".to_string(),
    }
}

pub fn truncate(s: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    let count = s.chars().count();
    if count <= max {
        return s.to_string();
    }
    let take = max.saturating_sub(3);
    let mut out: String = s.chars().take(take).collect();
    if max >= 3 {
        out.push_str("...");
    }
    out
}
