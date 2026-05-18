pub fn human_bytes(n: u64) -> String {
    const UNITS: &[&str] = &["B", "KiB", "MiB", "GiB", "TiB", "PiB"];
    let mut value = n as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{} {}", value as u64, UNITS[unit])
    } else if value >= 100.0 {
        format!("{:.0} {}", value, UNITS[unit])
    } else if value >= 10.0 {
        format!("{:.1} {}", value, UNITS[unit])
    } else {
        format!("{:.2} {}", value, UNITS[unit])
    }
}

pub fn human_rate(bytes_per_sec: u64) -> String {
    format!("{}/s", human_bytes(bytes_per_sec))
}

pub fn human_duration(mut secs: u64) -> String {
    let days = secs / 86_400;
    secs %= 86_400;
    let hours = secs / 3_600;
    secs %= 3_600;
    let mins = secs / 60;
    secs %= 60;
    if days > 0 {
        format!("{days}d {hours:02}:{mins:02}:{secs:02}")
    } else {
        format!("{hours:02}:{mins:02}:{secs:02}")
    }
}

pub fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else if max <= 1 {
        s.chars().take(max).collect()
    } else {
        let mut out: String = s.chars().take(max - 1).collect();
        out.push('…');
        out
    }
}

/// Severity color for a 0..100 percentage. Calmer gradient than the old
/// LightGreen → Red ramp: muted forest green up to ~30%, soft teal-yellow at
/// midrange, amber starting ~60%, coral above 80%, crimson above 95%.
pub fn pct_color(pct: f32) -> ratatui::style::Color {
    use ratatui::style::Color;
    if pct >= 95.0 {
        Color::Rgb(210, 70, 80)        // crimson
    } else if pct >= 80.0 {
        Color::Rgb(224, 110, 80)       // coral
    } else if pct >= 60.0 {
        Color::Rgb(220, 175, 85)       // amber
    } else if pct >= 30.0 {
        Color::Rgb(170, 185, 110)      // muted yellow-green
    } else {
        Color::Rgb(110, 175, 130)      // muted forest green
    }
}

/// Severity color for a temperature in °C, with bands chosen for Apple
/// Silicon idle/load ranges (idle ~45, sustained 65-75, throttle ~95).
pub fn temp_color(c: f32) -> ratatui::style::Color {
    use ratatui::style::Color;
    if c >= 90.0 {
        Color::Rgb(210, 70, 80)        // crimson
    } else if c >= 75.0 {
        Color::Rgb(224, 110, 80)       // coral
    } else if c >= 60.0 {
        Color::Rgb(220, 175, 85)       // amber
    } else if c >= 45.0 {
        Color::Rgb(135, 200, 145)      // soft green
    } else {
        Color::Rgb(120, 175, 215)      // cool blue (idle)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn human_bytes_scales_units() {
        assert_eq!(human_bytes(0), "0 B");
        assert_eq!(human_bytes(512), "512 B");
        assert_eq!(human_bytes(1024), "1.00 KiB");
        assert_eq!(human_bytes(1536), "1.50 KiB");
        assert_eq!(human_bytes(1024 * 1024), "1.00 MiB");
        assert_eq!(human_bytes(1024u64 * 1024 * 1024), "1.00 GiB");
        assert_eq!(human_bytes(34_359_738_368), "32.0 GiB");
    }

    #[test]
    fn human_bytes_handles_large_values_in_unit() {
        // 100 GiB and up: render with 0 decimals.
        assert_eq!(human_bytes(100u64 * 1024 * 1024 * 1024), "100 GiB");
    }

    #[test]
    fn human_rate_appends_per_second() {
        assert_eq!(human_rate(0), "0 B/s");
        assert_eq!(human_rate(1024), "1.00 KiB/s");
    }

    #[test]
    fn human_duration_breaks_into_dhms() {
        assert_eq!(human_duration(0), "00:00:00");
        assert_eq!(human_duration(59), "00:00:59");
        assert_eq!(human_duration(60), "00:01:00");
        assert_eq!(human_duration(3600), "01:00:00");
        assert_eq!(human_duration(86400), "1d 00:00:00");
        assert_eq!(human_duration(86400 + 3661), "1d 01:01:01");
    }

    #[test]
    fn truncate_short_string_unchanged() {
        assert_eq!(truncate("hi", 10), "hi");
        assert_eq!(truncate("hello", 5), "hello");
    }

    #[test]
    fn truncate_long_string_uses_ellipsis() {
        let result = truncate("hello world", 6);
        assert_eq!(result, "hello…");
    }

    #[test]
    fn truncate_max_zero_or_one() {
        // Edge cases: max=0 returns empty, max=1 returns the first char.
        assert_eq!(truncate("abcdef", 0), "");
        assert_eq!(truncate("abcdef", 1), "a");
    }

    #[test]
    fn pct_color_thresholds_cycle_through_all_bands() {
        // Pin specific samples to specific bands by RGB. If the palette
        // changes, update these — they're a tripwire, not a contract.
        use ratatui::style::Color;
        assert_eq!(pct_color(10.0), Color::Rgb(110, 175, 130)); // forest
        assert_eq!(pct_color(30.0), Color::Rgb(170, 185, 110)); // muted yellow-green
        assert_eq!(pct_color(60.0), Color::Rgb(220, 175, 85));  // amber
        assert_eq!(pct_color(80.0), Color::Rgb(224, 110, 80));  // coral
        assert_eq!(pct_color(95.0), Color::Rgb(210, 70, 80));   // crimson
    }

    #[test]
    fn temp_color_thresholds_cycle_through_all_bands() {
        use ratatui::style::Color;
        assert_eq!(temp_color(20.0), Color::Rgb(120, 175, 215)); // cool blue
        assert_eq!(temp_color(50.0), Color::Rgb(135, 200, 145)); // soft green
        assert_eq!(temp_color(65.0), Color::Rgb(220, 175, 85));  // amber
        assert_eq!(temp_color(80.0), Color::Rgb(224, 110, 80));  // coral
        assert_eq!(temp_color(95.0), Color::Rgb(210, 70, 80));   // crimson
    }

    #[test]
    fn temp_color_band_boundaries_use_inclusive_lower() {
        use ratatui::style::Color;
        // >= comparison: each boundary belongs to the hotter side.
        assert_eq!(temp_color(45.0), Color::Rgb(135, 200, 145));
        assert_eq!(temp_color(44.9), Color::Rgb(120, 175, 215));
        assert_eq!(temp_color(60.0), Color::Rgb(220, 175, 85));
        assert_eq!(temp_color(75.0), Color::Rgb(224, 110, 80));
        assert_eq!(temp_color(90.0), Color::Rgb(210, 70, 80));
    }
}
