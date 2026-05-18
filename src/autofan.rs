use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::smc::{Smc, TempReading};

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PresetFile {
    pub curves: BTreeMap<String, Preset>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Preset {
    pub points: Vec<(f32, f32)>,
    #[serde(default)]
    pub interval: Option<u64>,
    #[serde(default)]
    pub smoothing: Option<f32>,
    #[serde(default)]
    pub description: Option<String>,
}

pub fn default_config_path() -> PathBuf {
    // Use the XDG-style ~/.config path on all platforms for predictability.
    if let Some(home) = dirs::home_dir() {
        home.join(".config").join("mac_fan_mpc").join("curves.json")
    } else {
        PathBuf::from(".mac_fan_mpc/curves.json")
    }
}

pub fn load_presets(path: Option<&Path>) -> Result<PresetFile> {
    let p = path
        .map(|p| p.to_path_buf())
        .unwrap_or_else(default_config_path);
    if !p.exists() {
        bail!(
            "preset file not found: {}\n\
             Create it with a JSON document like:\n\
             {{\n  \"curves\": {{\n    \"silent\": {{ \"points\": [[40,1000],[60,1500],[80,2500]] }},\n    \"aggressive\": {{ \"points\": [[40,1500],[55,2500],[70,3500]], \"interval\": 1, \"smoothing\": 0.8 }}\n  }}\n}}",
            p.display()
        );
    }
    let body = std::fs::read_to_string(&p)
        .with_context(|| format!("read preset file {}", p.display()))?;
    let file: PresetFile = serde_json::from_str(&body)
        .with_context(|| format!("parse preset file {}", p.display()))?;
    Ok(file)
}

/// Resolve the curve to use given either an inline spec or a preset name.
/// Returns (curve, optional interval override, optional smoothing override).
pub fn resolve_curve(
    inline: Option<&str>,
    preset: Option<&str>,
    config_path: Option<&Path>,
) -> Result<(Curve, Option<u64>, Option<f32>)> {
    match (inline, preset) {
        (Some(spec), None) => Ok((Curve::parse(spec)?, None, None)),
        (None, Some(name)) => {
            let file = load_presets(config_path)?;
            let preset = file
                .curves
                .get(name)
                .ok_or_else(|| {
                    let names: Vec<&String> = file.curves.keys().collect();
                    anyhow!("preset '{name}' not found. Available: {:?}", names)
                })?;
            if preset.points.len() < 2 {
                bail!("preset '{name}' needs at least 2 points");
            }
            let mut points = preset.points.clone();
            points.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
            Ok((Curve { points }, preset.interval, preset.smoothing))
        }
        (Some(_), Some(_)) => bail!("pass only one of --curve / --preset"),
        (None, None) => bail!(
            "specify --curve \"40:1000,60:2000,80:3500\" or --preset NAME (see `presets`)"
        ),
    }
}

/// Given a list of `(temperature, rpm)` samples, bucket them by `bucket_celsius`
/// (floor-based bucketing), average the rpm/temp inside each bucket, then
/// enforce a monotonic non-decreasing RPM as temperature rises (so a noisy
/// sample at a higher bucket can't propose a lower RPM than a cooler one).
/// Pure function, used by `recommend-curve` so it's covered by unit tests.
pub fn derive_curve_from_samples(samples: &[(f32, f32)], bucket_celsius: f32) -> Vec<(f32, f32)> {
    let bucket = bucket_celsius.max(0.1);
    let mut bins: std::collections::BTreeMap<i32, (f32, f32, u32)> =
        std::collections::BTreeMap::new();
    for (t, rpm) in samples {
        let bkey = (t / bucket).floor() as i32;
        let e = bins.entry(bkey).or_insert((0.0, 0.0, 0));
        e.0 += rpm; // sum_rpm
        e.1 += t; // sum_temp
        e.2 += 1;
    }
    let mut points: Vec<(f32, f32)> = bins
        .into_iter()
        .map(|(_, (sum_rpm, sum_t, n))| (sum_t / n as f32, sum_rpm / n as f32))
        .collect();
    for i in 1..points.len() {
        if points[i].1 < points[i - 1].1 {
            points[i].1 = points[i - 1].1;
        }
    }
    points
}

pub fn list_presets_json(config_path: Option<&Path>) -> Result<()> {
    let p = config_path
        .map(|p| p.to_path_buf())
        .unwrap_or_else(default_config_path);
    let file = if p.exists() {
        load_presets(Some(&p))?
    } else {
        PresetFile {
            curves: BTreeMap::new(),
        }
    };
    let arr: Vec<_> = file
        .curves
        .into_iter()
        .map(|(name, preset)| {
            serde_json::json!({
                "name": name,
                "points": preset.points,
                "interval": preset.interval,
                "smoothing": preset.smoothing,
                "description": preset.description,
            })
        })
        .collect();
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "path": p.to_string_lossy(),
            "presets": arr,
        }))?
    );
    Ok(())
}

pub fn list_presets(config_path: Option<&Path>) -> Result<()> {
    let p = config_path
        .map(|p| p.to_path_buf())
        .unwrap_or_else(default_config_path);
    if !p.exists() {
        println!("no preset file at {} (create one to use --preset)", p.display());
        return Ok(());
    }
    let file = load_presets(Some(&p))?;
    println!("presets in {}:", p.display());
    for (name, preset) in &file.curves {
        let desc = preset.description.clone().unwrap_or_default();
        let interval = preset
            .interval
            .map(|v| format!("{v}s"))
            .unwrap_or_else(|| "default".into());
        let smoothing = preset
            .smoothing
            .map(|v| format!("{v}"))
            .unwrap_or_else(|| "default".into());
        println!(
            "  {name}  ({} points, interval={interval}, smoothing={smoothing})  {desc}",
            preset.points.len()
        );
        for (t, r) in &preset.points {
            println!("    {t}°C -> {r:.0} rpm");
        }
    }
    Ok(())
}

/// A piecewise-linear curve of (temperature °C → target RPM).
#[derive(Debug, Clone)]
pub struct Curve {
    pub points: Vec<(f32, f32)>, // (temp_celsius, target_rpm), sorted by temp
}

impl Curve {
    /// Parse "40:1000,55:2000,80:3500" into a sorted curve. At least 2 points required.
    pub fn parse(spec: &str) -> Result<Self> {
        let mut points: Vec<(f32, f32)> = spec
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|seg| {
                let (a, b) = seg
                    .split_once(':')
                    .ok_or_else(|| anyhow!("curve point '{seg}' missing ':'"))?;
                let t: f32 = a
                    .trim()
                    .parse()
                    .map_err(|e| anyhow!("invalid temperature in '{seg}': {e}"))?;
                let r: f32 = b
                    .trim()
                    .parse()
                    .map_err(|e| anyhow!("invalid rpm in '{seg}': {e}"))?;
                Ok::<_, anyhow::Error>((t, r))
            })
            .collect::<Result<Vec<_>>>()?;
        if points.len() < 2 {
            bail!("curve needs at least 2 points, got {}", points.len());
        }
        points.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        Ok(Curve { points })
    }

    /// Map a temperature to a target RPM via piecewise-linear interpolation.
    pub fn rpm_at(&self, temp: f32) -> f32 {
        let p = &self.points;
        if temp <= p[0].0 {
            return p[0].1;
        }
        if temp >= p[p.len() - 1].0 {
            return p[p.len() - 1].1;
        }
        for w in p.windows(2) {
            let (t0, r0) = w[0];
            let (t1, r1) = w[1];
            if temp >= t0 && temp <= t1 {
                let span = (t1 - t0).max(0.0001);
                let alpha = (temp - t0) / span;
                return r0 + (r1 - r0) * alpha;
            }
        }
        p[p.len() - 1].1
    }
}

#[derive(Debug, Clone)]
pub enum SensorSet {
    /// Use the hottest sensor on every tick (auto-discovered).
    Hottest,
    /// Always read this specific SMC key.
    Single(String),
    /// Read each of these keys and use the maximum value.
    MaxOf(Vec<String>),
}

pub struct Config {
    pub curve: Curve,
    pub sensors: SensorSet,
    pub fan: Option<u8>,
    pub interval_secs: u64,
    pub smoothing: f32,
    pub dry_run: bool,
    pub quiet: bool,
    /// When Some, watch this file's mtime and reload the named preset whenever it changes.
    pub reload: Option<ReloadSource>,
}

#[derive(Debug, Clone)]
pub struct ReloadSource {
    pub config_path: PathBuf,
    pub preset_name: String,
}

pub fn default_config_path_for(override_path: Option<&Path>) -> PathBuf {
    match override_path {
        Some(p) => p.to_path_buf(),
        None => default_config_path(),
    }
}

pub fn run(mut cfg: Config) -> Result<()> {
    let smc = Smc::open()?;
    let fans = smc.fans()?;
    if fans.is_empty() {
        bail!("no fans detected on this Mac; nothing to control");
    }
    let fans_to_control: Vec<u8> = if let Some(idx) = cfg.fan {
        if !fans.iter().any(|f| f.index == idx) {
            bail!(
                "fan index {idx} not present; detected indices: {:?}",
                fans.iter().map(|f| f.index).collect::<Vec<_>>()
            );
        }
        vec![idx]
    } else {
        fans.iter().map(|f| f.index).collect()
    };

    // Set up a Ctrl-C handler so we always restore auto mode on exit.
    let stop = Arc::new(AtomicBool::new(false));
    let stop2 = stop.clone();
    ctrlc_setup(move || stop2.store(true, Ordering::Relaxed));

    cfg.smoothing = cfg.smoothing.clamp(0.05, 1.0);
    let mut last_targets: std::collections::HashMap<u8, f32> =
        std::collections::HashMap::new();

    let sensor_label = match &cfg.sensors {
        SensorSet::Hottest => "hottest".to_string(),
        SensorSet::Single(k) => k.clone(),
        SensorSet::MaxOf(list) => format!("max({})", list.join(",")),
    };
    eprintln!(
        "auto-fan: controlling fans {:?} from sensor {} (curve: {:?}, interval {}s, smoothing {:.2}, dry-run {})",
        fans_to_control,
        sensor_label,
        cfg.curve.points,
        cfg.interval_secs,
        cfg.smoothing,
        cfg.dry_run,
    );
    eprintln!("press Ctrl-C to stop and restore auto mode");

    // Pre-switch into forced mode so writes take effect immediately.
    if !cfg.dry_run {
        for &f in &fans_to_control {
            if let Err(e) = smc.write_u8(&format!("F{f}Md"), 1) {
                bail!("could not switch fan {f} to forced mode: {e}");
            }
        }
    }

    let mut last_mtime: Option<std::time::SystemTime> = cfg
        .reload
        .as_ref()
        .and_then(|r| std::fs::metadata(&r.config_path).ok())
        .and_then(|m| m.modified().ok());

    while !stop.load(Ordering::Relaxed) {
        let started = Instant::now();
        // Check whether the preset config was edited and reload if so.
        if let Some(reload) = cfg.reload.clone() {
            if let Ok(mtime) = std::fs::metadata(&reload.config_path)
                .and_then(|m| m.modified())
            {
                if last_mtime.map(|prev| prev != mtime).unwrap_or(false) {
                    match load_presets(Some(&reload.config_path)) {
                        Ok(file) => match file.curves.get(&reload.preset_name) {
                            Some(preset) if preset.points.len() >= 2 => {
                                let mut points = preset.points.clone();
                                points.sort_by(|a, b| {
                                    a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal)
                                });
                                cfg.curve = Curve { points };
                                if let Some(i) = preset.interval {
                                    cfg.interval_secs = i;
                                }
                                if let Some(s) = preset.smoothing {
                                    cfg.smoothing = s.clamp(0.05, 1.0);
                                }
                                eprintln!(
                                    "auto-fan: reloaded preset '{}' (curve {:?}, interval {}s, smoothing {:.2})",
                                    reload.preset_name, cfg.curve.points, cfg.interval_secs, cfg.smoothing
                                );
                            }
                            _ => eprintln!(
                                "auto-fan: reload skipped — preset '{}' missing or too few points",
                                reload.preset_name
                            ),
                        },
                        Err(e) => eprintln!("auto-fan: reload failed: {e}"),
                    }
                }
                last_mtime = Some(mtime);
            }
        }
        let temp = match measure_temp(&smc, &cfg.sensors) {
            Some(t) => t,
            None => {
                eprintln!("auto-fan: no temperature reading available; skipping tick");
                std::thread::sleep(Duration::from_secs(cfg.interval_secs.max(1)));
                continue;
            }
        };
        let desired = cfg.curve.rpm_at(temp.celsius);
        for &f in &fans_to_control {
            let last = *last_targets.get(&f).unwrap_or(&desired);
            let smoothed = last + (desired - last) * cfg.smoothing;
            let clamped = clamp_to_fan(&fans, f, smoothed);
            if !cfg.quiet {
                let now = chrono::Local::now().format("%H:%M:%S");
                eprintln!(
                    "[{now}] {sensor:>5} {tc:5.1}°C  →  fan F{f} target {target:.0} rpm (raw {desired:.0}, smoothed {smoothed:.0})",
                    sensor = temp.key,
                    tc = temp.celsius,
                    target = clamped,
                );
            }
            if !cfg.dry_run
                && let Err(e) = smc.write_numeric(&format!("F{f}Tg"), clamped) {
                    eprintln!("auto-fan: write fan {f} target failed: {e}");
                }
            last_targets.insert(f, clamped);
        }
        // Wait the remainder of the interval, but check stop frequently.
        let target_wake = started + Duration::from_secs(cfg.interval_secs.max(1));
        while Instant::now() < target_wake {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    if !cfg.dry_run {
        for &f in &fans_to_control {
            if let Err(e) = smc.write_u8(&format!("F{f}Md"), 0) {
                eprintln!("auto-fan: restore fan {f} to auto failed: {e}");
            } else {
                eprintln!("auto-fan: fan {f} returned to auto");
            }
        }
    }
    Ok(())
}

fn clamp_to_fan(fans: &[crate::smc::FanInfo], idx: u8, rpm: f32) -> f32 {
    let fan = match fans.iter().find(|f| f.index == idx) {
        Some(f) => f,
        None => return rpm.max(0.0),
    };
    let min = fan.min.unwrap_or(0.0);
    let max = fan.max.unwrap_or(20_000.0);
    rpm.clamp(min, max)
}

fn measure_temp(smc: &Smc, set: &SensorSet) -> Option<TempReading> {
    match set {
        SensorSet::Single(key) => {
            let v = smc.read_numeric(key).ok()?;
            if !v.is_finite() || !(1.0..130.0).contains(&v) {
                return None;
            }
            Some(TempReading {
                key: key.clone(),
                label: key.clone(),
                celsius: v,
            })
        }
        SensorSet::MaxOf(keys) => {
            let mut best: Option<TempReading> = None;
            for key in keys {
                let Ok(v) = smc.read_numeric(key) else {
                    continue;
                };
                if !v.is_finite() || !(1.0..130.0).contains(&v) {
                    continue;
                }
                if best.as_ref().map(|b| v > b.celsius).unwrap_or(true) {
                    best = Some(TempReading {
                        key: key.clone(),
                        label: key.clone(),
                        celsius: v,
                    });
                }
            }
            best
        }
        SensorSet::Hottest => smc.temperatures().into_iter().max_by(|a, b| {
            a.celsius
                .partial_cmp(&b.celsius)
                .unwrap_or(std::cmp::Ordering::Equal)
        }),
    }
}

fn ctrlc_setup<F: Fn() + Send + 'static>(f: F) {
    use nix::sys::signal::{SaFlags, SigAction, SigHandler, SigSet, Signal, sigaction};
    // SigHandler::Handler requires extern "C" fn, so install a global flag instead.
    static mut HANDLER: Option<Box<dyn Fn() + Send + 'static>> = None;
    extern "C" fn trampoline(_sig: i32) {
        unsafe {
            if let Some(h) = &*std::ptr::addr_of!(HANDLER) {
                h();
            }
        }
    }
    unsafe {
        HANDLER = Some(Box::new(f));
    }
    let action = SigAction::new(
        SigHandler::Handler(trampoline),
        SaFlags::empty(),
        SigSet::empty(),
    );
    unsafe {
        let _ = sigaction(Signal::SIGINT, &action);
        let _ = sigaction(Signal::SIGTERM, &action);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_simple_curve() {
        let c = Curve::parse("40:1000,60:2000,80:3500").unwrap();
        assert_eq!(c.points, vec![(40.0, 1000.0), (60.0, 2000.0), (80.0, 3500.0)]);
    }

    #[test]
    fn parse_unsorted_curve_gets_sorted() {
        let c = Curve::parse("80:3500,40:1000,60:2000").unwrap();
        assert_eq!(c.points[0], (40.0, 1000.0));
        assert_eq!(c.points[2], (80.0, 3500.0));
    }

    #[test]
    fn parse_rejects_single_point() {
        assert!(Curve::parse("40:1000").is_err());
    }

    #[test]
    fn parse_rejects_bad_segment() {
        assert!(Curve::parse("40-1000,60:2000").is_err());
        assert!(Curve::parse("foo:bar,60:2000").is_err());
    }

    #[test]
    fn derive_curve_empty_samples_returns_empty() {
        assert_eq!(derive_curve_from_samples(&[], 5.0), vec![]);
    }

    #[test]
    fn derive_curve_buckets_temperatures() {
        // Three samples in the 40-44.9 bucket, two in 45-49.9, two in 50-54.9.
        let s = vec![
            (40.0, 1000.0),
            (42.0, 1100.0),
            (44.0, 1050.0),
            (45.5, 1500.0),
            (49.5, 1600.0),
            (50.0, 2400.0),
            (54.0, 2500.0),
        ];
        let c = derive_curve_from_samples(&s, 5.0);
        assert_eq!(c.len(), 3, "expected 3 buckets, got {c:?}");
        // Averages within each bucket
        assert!((c[0].0 - 42.0).abs() < 0.1);
        assert!((c[0].1 - 1050.0).abs() < 1.0);
        assert!((c[1].0 - 47.5).abs() < 0.1);
        assert!((c[1].1 - 1550.0).abs() < 1.0);
        assert!((c[2].0 - 52.0).abs() < 0.1);
        assert!((c[2].1 - 2450.0).abs() < 1.0);
    }

    #[test]
    fn derive_curve_enforces_monotonic_non_decreasing_rpm() {
        // A noisy sample at the higher bucket has a lower RPM than the cooler
        // bucket; monotonization should raise it.
        let s = vec![(40.0, 1500.0), (50.0, 1000.0)];
        let c = derive_curve_from_samples(&s, 5.0);
        assert_eq!(c.len(), 2);
        assert_eq!(c[0], (40.0, 1500.0));
        // Bucket-2 raw RPM is 1000, but monotonization clamps it to 1500.
        assert_eq!(c[1], (50.0, 1500.0));
    }

    #[test]
    fn curve_parse_accepts_whitespace() {
        let c = Curve::parse("40 : 1000 , 60: 2000 , 80 :3500").unwrap();
        assert_eq!(c.points, vec![(40.0, 1000.0), (60.0, 2000.0), (80.0, 3500.0)]);
    }

    #[test]
    fn curve_parse_accepts_floats() {
        let c = Curve::parse("40.5:1000.0,60.0:2500.5").unwrap();
        assert_eq!(c.points[0], (40.5, 1000.0));
        assert_eq!(c.points[1], (60.0, 2500.5));
    }

    #[test]
    fn curve_parse_trailing_comma_is_ok() {
        let c = Curve::parse("40:1000,60:2000,").unwrap();
        assert_eq!(c.points.len(), 2);
    }

    #[test]
    fn curve_interpolation_between_arbitrary_points() {
        // Curve: 40°C → 1000 rpm, 80°C → 3000 rpm (linear)
        let c = Curve::parse("40:1000,80:3000").unwrap();
        // At 60°C (midpoint), RPM should be 2000.
        assert!((c.rpm_at(60.0) - 2000.0).abs() < 0.1);
        // At 50°C (25%), RPM should be 1500.
        assert!((c.rpm_at(50.0) - 1500.0).abs() < 0.1);
        // At 70°C (75%), RPM should be 2500.
        assert!((c.rpm_at(70.0) - 2500.0).abs() < 0.1);
    }

    #[test]
    fn curve_rpm_at_exact_point_returns_that_rpm() {
        let c = Curve::parse("40:1000,55:1500,80:3500").unwrap();
        assert_eq!(c.rpm_at(40.0), 1000.0);
        assert_eq!(c.rpm_at(55.0), 1500.0);
        assert_eq!(c.rpm_at(80.0), 3500.0);
    }

    #[test]
    fn curve_rpm_at_clamps_to_endpoints() {
        let c = Curve::parse("40:1000,80:3500").unwrap();
        // Below the lowest point → first rpm.
        assert_eq!(c.rpm_at(-50.0), 1000.0);
        assert_eq!(c.rpm_at(0.0), 1000.0);
        // Above the highest point → last rpm.
        assert_eq!(c.rpm_at(120.0), 3500.0);
        assert_eq!(c.rpm_at(1000.0), 3500.0);
    }

    #[test]
    fn derive_curve_single_bucket() {
        let s = vec![(40.0, 1000.0), (41.0, 1100.0)];
        let c = derive_curve_from_samples(&s, 5.0);
        assert_eq!(c.len(), 1);
        assert!((c[0].0 - 40.5).abs() < 0.1);
        assert!((c[0].1 - 1050.0).abs() < 1.0);
    }

    #[test]
    fn interpolation_at_endpoints_and_inside() {
        let c = Curve::parse("40:1000,60:2000,80:3500").unwrap();
        assert_eq!(c.rpm_at(20.0), 1000.0); // clamp low
        assert_eq!(c.rpm_at(40.0), 1000.0);
        assert_eq!(c.rpm_at(50.0), 1500.0); // midpoint
        assert_eq!(c.rpm_at(60.0), 2000.0);
        assert_eq!(c.rpm_at(70.0), 2750.0); // midpoint of 2000..3500
        assert_eq!(c.rpm_at(80.0), 3500.0);
        assert_eq!(c.rpm_at(95.0), 3500.0); // clamp high
    }
}
