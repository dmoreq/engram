//! Native ANSI theme tokens and ASCII-safe formatters for the TUI.

use ratatui::style::{Color, Modifier, Style};
use ratatui::symbols::border;

pub(crate) use crate::journal::format_number_with_commas as fmt_num;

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
}

impl Theme {
    pub fn resolve(no_color: bool) -> Self {
        Self { no_color }
    }

    pub fn base(&self) -> Style {
        Style::default()
    }

    pub fn surface(&self) -> Style {
        Style::default()
    }

    pub fn border(&self) -> Style {
        if self.no_color {
            Style::default()
        } else {
            Style::default().fg(Color::DarkGray)
        }
    }

    pub fn muted(&self) -> Style {
        if self.no_color {
            Style::default()
        } else {
            Style::default().fg(Color::Gray)
        }
    }

    pub fn accent(&self) -> Style {
        if self.no_color {
            Style::default().add_modifier(Modifier::BOLD)
        } else {
            Style::default()
                .fg(Color::Green)
                .add_modifier(Modifier::BOLD)
        }
    }

    pub fn warn(&self) -> Style {
        if self.no_color {
            Style::default().add_modifier(Modifier::BOLD)
        } else {
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD)
        }
    }

    pub fn err(&self) -> Style {
        if self.no_color {
            Style::default().add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD)
        }
    }

    pub fn selected_row(&self) -> Style {
        Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD)
    }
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
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max.saturating_sub(3)).collect();
    if max >= 3 {
        out.push_str("...");
    }
    out
}
