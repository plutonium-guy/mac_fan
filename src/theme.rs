use ratatui::style::Color;

/// Curated TUI palette. Default is a calm "ocean" scheme tuned for long
/// sessions on dark terminals — the previous palette mixed bright Cyan +
/// Magenta + Yellow + LightRed, which clashed.
///
/// All values are RGB so they look the same on iTerm2 / Alacritty / kitty /
/// wezterm regardless of the terminal's 16-color theme. Terminals that
/// fall back to 256-color (older Terminal.app) approximate gracefully.
///
/// Drive the variant with `MAC_FAN_MPC_ACCENT`. Default = `ocean`.
#[derive(Debug, Clone, Copy)]
pub struct Theme {
    /// Tab-bar highlight background + per-tab section borders (active).
    pub accent: Color,
    /// Dimmer variant of accent, used for inactive borders.
    pub accent_dim: Color,
    /// Foreground for text drawn on `accent` background (tab highlight).
    pub highlight_fg: Color,
    /// Background for the currently selected list row (processes / fans).
    pub selected_bg: Color,
    /// Foreground for the selected row.
    pub selected_fg: Color,
    /// Primary CPU% line color in line charts.
    pub chart_cpu: Color,
    /// GPU% line color.
    pub chart_gpu: Color,
    /// Memory% line color.
    pub chart_mem: Color,
    /// Hottest-sensor / temperature line color.
    pub chart_temp: Color,
    /// System watts / power line color.
    pub chart_power: Color,
    /// Per-fan history line color.
    pub chart_fan: Color,
    /// Subtle text — labels, captions, hints. Currently reserved for the
    /// next pass of replacing hardcoded `DarkGray` label spans.
    #[allow(dead_code)]
    pub muted: Color,
}

impl Theme {
    pub fn from_env() -> Self {
        let name = std::env::var("MAC_FAN_MPC_ACCENT")
            .unwrap_or_default()
            .to_lowercase();
        match name.as_str() {
            "ocean" | "" => Self::ocean(),
            "cyan" => Self::cyan_legacy(),
            "green" | "forest" => Self::forest(),
            "amber" | "yellow" => Self::amber(),
            "magenta" | "pink" => Self::magenta(),
            "blue" => Self::ocean(),
            "red" | "crimson" => Self::crimson(),
            "mono" | "white" | "gray" => Self::mono(),
            _ => Self::ocean(),
        }
    }

    /// Default. Soft ocean blue accent, harmonious chart colors.
    fn ocean() -> Self {
        Self {
            accent: Color::Rgb(84, 160, 220),
            accent_dim: Color::Rgb(70, 88, 108),
            highlight_fg: Color::Rgb(20, 28, 38),
            selected_bg: Color::Rgb(38, 60, 90),
            selected_fg: Color::Rgb(225, 235, 248),
            chart_cpu: Color::Rgb(120, 190, 230),
            chart_gpu: Color::Rgb(200, 150, 220),
            chart_mem: Color::Rgb(170, 165, 230),
            chart_temp: Color::Rgb(225, 145, 105),
            chart_power: Color::Rgb(220, 180, 95),
            chart_fan: Color::Rgb(115, 200, 195),
            muted: Color::Rgb(130, 145, 165),
        }
    }

    /// Forest green accent, calmer chart colors.
    fn forest() -> Self {
        Self {
            accent: Color::Rgb(110, 180, 130),
            accent_dim: Color::Rgb(70, 90, 75),
            highlight_fg: Color::Rgb(18, 28, 20),
            selected_bg: Color::Rgb(45, 70, 50),
            selected_fg: Color::Rgb(225, 240, 225),
            chart_cpu: Color::Rgb(130, 200, 150),
            chart_gpu: Color::Rgb(200, 165, 130),
            chart_mem: Color::Rgb(160, 195, 215),
            chart_temp: Color::Rgb(225, 145, 105),
            chart_power: Color::Rgb(220, 195, 105),
            chart_fan: Color::Rgb(140, 215, 170),
            muted: Color::Rgb(135, 150, 140),
        }
    }

    /// Amber accent for dim-light environments.
    fn amber() -> Self {
        Self {
            accent: Color::Rgb(225, 175, 75),
            accent_dim: Color::Rgb(100, 85, 55),
            highlight_fg: Color::Rgb(30, 22, 12),
            selected_bg: Color::Rgb(75, 60, 35),
            selected_fg: Color::Rgb(245, 235, 215),
            chart_cpu: Color::Rgb(230, 190, 105),
            chart_gpu: Color::Rgb(200, 150, 230),
            chart_mem: Color::Rgb(170, 195, 215),
            chart_temp: Color::Rgb(225, 130, 90),
            chart_power: Color::Rgb(235, 200, 120),
            chart_fan: Color::Rgb(165, 220, 195),
            muted: Color::Rgb(150, 140, 120),
        }
    }

    fn magenta() -> Self {
        Self {
            accent: Color::Rgb(205, 130, 195),
            accent_dim: Color::Rgb(95, 70, 90),
            highlight_fg: Color::Rgb(30, 18, 28),
            selected_bg: Color::Rgb(75, 45, 70),
            selected_fg: Color::Rgb(245, 230, 245),
            chart_cpu: Color::Rgb(180, 145, 220),
            chart_gpu: Color::Rgb(225, 145, 200),
            chart_mem: Color::Rgb(180, 175, 230),
            chart_temp: Color::Rgb(225, 145, 105),
            chart_power: Color::Rgb(220, 195, 105),
            chart_fan: Color::Rgb(160, 210, 220),
            muted: Color::Rgb(155, 135, 150),
        }
    }

    fn crimson() -> Self {
        Self {
            accent: Color::Rgb(225, 105, 105),
            accent_dim: Color::Rgb(100, 65, 65),
            highlight_fg: Color::Rgb(30, 18, 18),
            selected_bg: Color::Rgb(75, 40, 40),
            selected_fg: Color::Rgb(245, 230, 230),
            chart_cpu: Color::Rgb(230, 155, 130),
            chart_gpu: Color::Rgb(200, 150, 230),
            chart_mem: Color::Rgb(170, 195, 215),
            chart_temp: Color::Rgb(225, 130, 90),
            chart_power: Color::Rgb(235, 195, 95),
            chart_fan: Color::Rgb(160, 215, 200),
            muted: Color::Rgb(155, 135, 135),
        }
    }

    fn mono() -> Self {
        Self {
            accent: Color::Rgb(220, 225, 235),
            accent_dim: Color::Rgb(90, 95, 105),
            highlight_fg: Color::Rgb(15, 18, 25),
            selected_bg: Color::Rgb(55, 60, 70),
            selected_fg: Color::Rgb(240, 242, 248),
            chart_cpu: Color::Rgb(210, 220, 230),
            chart_gpu: Color::Rgb(180, 185, 200),
            chart_mem: Color::Rgb(155, 165, 185),
            chart_temp: Color::Rgb(220, 140, 110),
            chart_power: Color::Rgb(220, 195, 110),
            chart_fan: Color::Rgb(170, 195, 205),
            muted: Color::Rgb(140, 145, 155),
        }
    }

    /// Old cyan-on-DarkGray look, preserved for users who liked it.
    fn cyan_legacy() -> Self {
        Self {
            accent: Color::Cyan,
            accent_dim: Color::DarkGray,
            highlight_fg: Color::Black,
            selected_bg: Color::DarkGray,
            selected_fg: Color::White,
            chart_cpu: Color::Cyan,
            chart_gpu: Color::Magenta,
            chart_mem: Color::Magenta,
            chart_temp: Color::Red,
            chart_power: Color::Yellow,
            chart_fan: Color::Cyan,
            muted: Color::DarkGray,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    static ENV_LOCK: Mutex<()> = Mutex::new(());

    fn with_env<F: FnOnce()>(key: &str, val: Option<&str>, f: F) {
        let _g = ENV_LOCK.lock().unwrap();
        let prev = std::env::var(key).ok();
        match val {
            Some(v) => unsafe { std::env::set_var(key, v) },
            None => unsafe { std::env::remove_var(key) },
        }
        f();
        match prev {
            Some(v) => unsafe { std::env::set_var(key, v) },
            None => unsafe { std::env::remove_var(key) },
        }
    }

    #[test]
    fn default_is_ocean() {
        with_env("MAC_FAN_MPC_ACCENT", None, || {
            let t = Theme::from_env();
            // ocean accent = a recognisable blue
            assert_eq!(t.accent, Color::Rgb(84, 160, 220));
        });
    }

    #[test]
    fn parses_known_names() {
        for (name, expected) in [
            ("ocean", Color::Rgb(84, 160, 220)),
            ("forest", Color::Rgb(110, 180, 130)),
            ("AMBER", Color::Rgb(225, 175, 75)),
            ("magenta", Color::Rgb(205, 130, 195)),
            ("crimson", Color::Rgb(225, 105, 105)),
            ("mono", Color::Rgb(220, 225, 235)),
            ("cyan", Color::Cyan), // legacy
        ] {
            with_env("MAC_FAN_MPC_ACCENT", Some(name), || {
                assert_eq!(Theme::from_env().accent, expected, "name {name}");
            });
        }
    }

    #[test]
    fn unknown_falls_back_to_default() {
        with_env("MAC_FAN_MPC_ACCENT", Some("nonsense"), || {
            assert_eq!(Theme::from_env().accent, Color::Rgb(84, 160, 220));
        });
    }
}
