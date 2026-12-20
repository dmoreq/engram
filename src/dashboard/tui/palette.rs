//! Soft One / One Dark Pro & One Light color palette with Truecolor, ANSI-16, and no-color modes.

use ratatui::style::{Color, Modifier, Style};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeMode {
    #[default]
    Auto,
    Dark,
    Light,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorMode {
    TrueColor,
    Ansi16,
    NoColor,
}

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub color_mode: ColorMode,
    pub light: bool,
}

impl Palette {
    pub fn resolve(no_color: bool, theme_mode: ThemeMode) -> Self {
        let env_no_color = std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty());
        let color_mode = if no_color || env_no_color {
            ColorMode::NoColor
        } else if has_truecolor() {
            ColorMode::TrueColor
        } else {
            ColorMode::Ansi16
        };
        let light = match theme_mode {
            ThemeMode::Light => true,
            ThemeMode::Dark => false,
            ThemeMode::Auto => detect_light_terminal(),
        };
        Self { color_mode, light }
    }

    pub fn text(&self) -> Style {
        match self.color_mode {
            ColorMode::NoColor | ColorMode::Ansi16 => Style::default(),
            ColorMode::TrueColor => Style::default().fg(if self.light {
                Color::Rgb(0x38, 0x3A, 0x42)
            } else {
                Color::Rgb(0xD7, 0xDA, 0xE0)
            }),
        }
    }

    pub fn strong(&self) -> Style {
        let base = match self.color_mode {
            ColorMode::NoColor | ColorMode::Ansi16 => Style::default(),
            ColorMode::TrueColor => Style::default().fg(if self.light {
                Color::Rgb(0x23, 0x25, 0x2B)
            } else {
                Color::Rgb(0xEE, 0xF0, 0xF3)
            }),
        };
        base.add_modifier(Modifier::BOLD)
    }

    pub fn muted(&self) -> Style {
        match self.color_mode {
            ColorMode::NoColor => Style::default(),
            ColorMode::Ansi16 => Style::default().fg(Color::Gray),
            ColorMode::TrueColor => Style::default().fg(if self.light {
                Color::Rgb(0x69, 0x6C, 0x77)
            } else {
                Color::Rgb(0x8B, 0x92, 0x9E)
            }),
        }
    }

    pub fn subtle(&self) -> Style {
        match self.color_mode {
            ColorMode::NoColor => Style::default(),
            ColorMode::Ansi16 => Style::default().fg(Color::DarkGray),
            ColorMode::TrueColor => Style::default().fg(if self.light {
                Color::Rgb(0x67, 0x6A, 0x74)
            } else {
                Color::Rgb(0x7F, 0x84, 0x8E)
            }),
        }
    }

    pub fn rule(&self) -> Style {
        match self.color_mode {
            ColorMode::NoColor => Style::default(),
            ColorMode::Ansi16 => Style::default().fg(Color::DarkGray),
            ColorMode::TrueColor => Style::default().fg(if self.light {
                Color::Rgb(0xDB, 0xDB, 0xDC)
            } else {
                Color::Rgb(0x33, 0x38, 0x42)
            }),
        }
    }

    pub fn ok(&self) -> Style {
        match self.color_mode {
            ColorMode::NoColor => Style::default().add_modifier(Modifier::BOLD),
            ColorMode::Ansi16 => Style::default().fg(Color::Green),
            ColorMode::TrueColor => Style::default().fg(if self.light {
                Color::Rgb(0x50, 0xA1, 0x4F)
            } else {
                Color::Rgb(0x98, 0xC3, 0x79)
            }),
        }
    }

    pub fn warn(&self) -> Style {
        match self.color_mode {
            ColorMode::NoColor => Style::default().add_modifier(Modifier::BOLD),
            ColorMode::Ansi16 => Style::default().fg(Color::Yellow),
            ColorMode::TrueColor => Style::default().fg(if self.light {
                Color::Rgb(0xC1, 0x84, 0x01)
            } else {
                Color::Rgb(0xE5, 0xC0, 0x7B)
            }),
        }
    }

    pub fn danger(&self) -> Style {
        match self.color_mode {
            ColorMode::NoColor => Style::default().add_modifier(Modifier::BOLD),
            ColorMode::Ansi16 => Style::default().fg(Color::Red),
            ColorMode::TrueColor => Style::default().fg(if self.light {
                Color::Rgb(0xE4, 0x56, 0x49)
            } else {
                Color::Rgb(0xE0, 0x6C, 0x75)
            }),
        }
    }

    pub fn chapter(&self) -> Style {
        match self.color_mode {
            ColorMode::NoColor => Style::default().add_modifier(Modifier::BOLD),
            ColorMode::Ansi16 => Style::default().fg(Color::Magenta),
            ColorMode::TrueColor => Style::default().fg(if self.light {
                Color::Rgb(0xA6, 0x26, 0xA4)
            } else {
                Color::Rgb(0xC6, 0x78, 0xDD)
            }),
        }
    }

    pub fn logo(&self) -> Style {
        match self.color_mode {
            ColorMode::NoColor => Style::default().add_modifier(Modifier::BOLD),
            ColorMode::Ansi16 => Style::default()
                .fg(Color::Blue)
                .add_modifier(Modifier::BOLD),
            ColorMode::TrueColor => Style::default()
                .fg(if self.light {
                    Color::Rgb(0x40, 0x78, 0xF2)
                } else {
                    Color::Rgb(0x61, 0xAF, 0xEF)
                })
                .add_modifier(Modifier::BOLD),
        }
    }

    pub fn tab_on(&self) -> Style {
        match self.color_mode {
            ColorMode::NoColor => {
                Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD)
            }
            ColorMode::Ansi16 => Style::default()
                .fg(Color::Green)
                .add_modifier(Modifier::REVERSED | Modifier::BOLD),
            ColorMode::TrueColor => Style::default()
                .bg(if self.light {
                    Color::Rgb(0x50, 0xA1, 0x4F)
                } else {
                    Color::Rgb(0x98, 0xC3, 0x79)
                })
                .fg(if self.light {
                    Color::Rgb(0xFF, 0xFF, 0xFF)
                } else {
                    Color::Rgb(0x28, 0x2C, 0x34)
                })
                .add_modifier(Modifier::BOLD),
        }
    }

    pub fn key(&self) -> Style {
        match self.color_mode {
            ColorMode::NoColor | ColorMode::Ansi16 => {
                Style::default().add_modifier(Modifier::REVERSED)
            }
            ColorMode::TrueColor => Style::default()
                .bg(if self.light {
                    Color::Rgb(0xE5, 0xE5, 0xE6)
                } else {
                    Color::Rgb(0x3A, 0x40, 0x4B)
                })
                .fg(if self.light {
                    Color::Rgb(0x38, 0x3A, 0x42)
                } else {
                    Color::Rgb(0xD7, 0xDA, 0xE0)
                }),
        }
    }

    pub fn row_sel(&self) -> Style {
        match self.color_mode {
            ColorMode::NoColor | ColorMode::Ansi16 => {
                Style::default().add_modifier(Modifier::REVERSED)
            }
            ColorMode::TrueColor => Style::default().bg(if self.light {
                Color::Rgb(0xE5, 0xE5, 0xE6)
            } else {
                Color::Rgb(0x32, 0x38, 0x42)
            }),
        }
    }
}

fn has_truecolor() -> bool {
    let ct = std::env::var("COLORTERM")
        .unwrap_or_default()
        .to_ascii_lowercase();
    ct == "truecolor" || ct == "24bit"
}

fn detect_light_terminal() -> bool {
    let fgbg = std::env::var("COLORFGBG").unwrap_or_default();
    fgbg.ends_with(";15") || fgbg.ends_with(";7")
}
