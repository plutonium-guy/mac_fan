//! # mac_fan_mpc — Mac fan control & system monitor TUI
//!
//! A single-binary tool that pairs an interactive ratatui dashboard with a
//! comprehensive CLI surface. It talks to the AppleSMC IOKit user-client
//! directly (no shell-outs to `smc`), so it can both *read* fans /
//! temperatures / power and *write* fan mode + target RPM (writes need root).
//!
//! ## Subcommand families
//!
//! * **Read-only CLI dumps** — `fans`, `temps`, `read`, `dump-keys`,
//!   `snapshot`, `info`, `summary`, `keys`, `decode`.
//! * **Fan management** — `set-mode`, `set-rpm`, `auto-fan` (curve daemon
//!   with hot-reload), `presets`, `recommend-curve` (observe → save).
//! * **Streaming / logging** — `log` (CSV / JSON-lines), `stress` (synthetic
//!   load), `snapshot-diff`.
//! * **launchd integration** — `install-daemon`, `uninstall-daemon`,
//!   `daemon-status`, `logs`.
//! * **Distribution helpers** — `completions`, `manpage`.
//! * **TUI** — `mac_fan_mpc` with no subcommand opens the dashboard.
//!
//! See `mac_fan_mpc --help` or `mac_fan_mpc keys` for the full reference.

mod app;
mod autofan;
mod daemon;
mod logger;
mod mcp;
mod notify;
mod serve;
mod smc;
mod state;
mod system;
mod theme;
mod ui;
mod util;

use anyhow::{Context, Result};
use clap::{CommandFactory, Parser, Subcommand};
use clap_complete::Shell;

#[derive(Parser, Debug)]
#[command(name = "mac_fan_mpc", version, about = "Mac fan control and system monitor TUI")]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,

    /// Refresh interval in milliseconds for the TUI
    #[arg(long, default_value_t = 1000)]
    refresh_ms: u64,

    /// Highlight temperatures above this value (°C) in the TUI
    #[arg(long, default_value_t = 85.0)]
    alert_temp: f32,

    /// Highlight CPU usage above this value (%) in the TUI
    #[arg(long, default_value_t = 90.0)]
    alert_cpu: f32,

    /// Prevent the Mac from sleeping while the TUI is open (spawns `caffeinate -di -w PID`).
    #[arg(long)]
    keep_awake: bool,

    /// Suppress native macOS notifications when alert thresholds are crossed.
    #[arg(long)]
    no_notify: bool,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Print every SMC key with its type and size, then exit
    DumpKeys {
        /// Only show keys that begin with this prefix (e.g. `T`, `F`, `P`).
        #[arg(long)]
        prefix: Option<String>,
        /// Only show keys whose SMC type matches (e.g. `flt`, `ui8`, `fpe2`).
        #[arg(long)]
        r#type: Option<String>,
    },
    /// Print fan information as JSON and exit
    Fans {
        /// Emit a column-aligned text table instead of JSON.
        #[arg(long)]
        raw: bool,
    },
    /// Print temperature readings as JSON and exit
    Temps {
        /// Emit a column-aligned text table instead of JSON.
        #[arg(long)]
        raw: bool,
    },
    /// Set fan mode (auto/0 or forced/1). Requires root.
    /// FAN may be a numeric index, comma-list, or "all".
    SetMode { fan: String, mode: String },
    /// Set fan target RPM. Requires root.
    /// FAN may be a numeric index or "all" to target every detected fan.
    SetRpm { fan: String, rpm: f32 },
    /// Read a single SMC key as raw bytes
    Read {
        key: String,
        /// Emit machine-readable JSON instead of the text breakdown.
        #[arg(long)]
        json: bool,
    },
    /// Decode hex bytes as a named SMC numeric type (offline, no SMC).
    /// Example: `decode flt "1f ab 7a 44"` → 1002.673
    Decode {
        /// SMC type code (flt, fpe2, sp78, ui8, ui16, fp88, ...).
        smc_type: String,
        /// Hex bytes, with or without spaces ("1fab7a44" or "1f ab 7a 44").
        hex: String,
    },
    /// One-shot JSON snapshot: fans + temps + power + cpu + memory + disks + networks
    Snapshot {
        /// Write to this file instead of stdout.
        #[arg(long)]
        out: Option<std::path::PathBuf>,
    },
    /// Run a temperature-driven fan curve (foreground daemon, requires root).
    AutoFan {
        /// Curve points as "temp:rpm,temp:rpm,..." (piecewise-linear, sorted by temp)
        #[arg(long, conflicts_with = "preset")]
        curve: Option<String>,
        /// Named preset from ~/.config/mac_fan_mpc/curves.json
        #[arg(long)]
        preset: Option<String>,
        /// Override config file path (default: ~/.config/mac_fan_mpc/curves.json)
        #[arg(long)]
        config: Option<std::path::PathBuf>,
        /// SMC temperature key to drive the curve (e.g. "Tp01", "Tg0f").
        /// Omit to use the hottest sensor on each tick.
        #[arg(long, conflicts_with = "sensors")]
        sensor: Option<String>,
        /// Comma-separated list of SMC keys; the maximum value of these
        /// drives the curve (e.g. "Tp01,Tg0f").
        #[arg(long)]
        sensors: Option<String>,
        /// Fan index to control (defaults to all detected fans).
        #[arg(long)]
        fan: Option<u8>,
        /// Loop interval in seconds.
        #[arg(long, default_value_t = 2)]
        interval: u64,
        /// Smoothing factor (0..1); higher = faster response, lower = damped.
        #[arg(long, default_value_t = 0.5)]
        smoothing: f32,
        /// Dry run — print decisions without writing to SMC.
        #[arg(long)]
        dry_run: bool,
        /// Suppress per-tick log lines. Banner, reloads, and errors still print.
        #[arg(long)]
        quiet: bool,
    },
    /// List named fan-curve presets from the config file.
    Presets {
        /// Override config file path (default: ~/.config/mac_fan_mpc/curves.json)
        #[arg(long)]
        config: Option<std::path::PathBuf>,
        /// Emit JSON instead of the human-readable text listing.
        #[arg(long)]
        json: bool,
    },
    /// Stream metrics to stdout (CSV by default, or JSON-lines with --json).
    Log {
        /// Sample interval in seconds.
        #[arg(long, default_value_t = 1)]
        interval: u64,
        /// Number of samples to emit (0 = forever).
        #[arg(long, default_value_t = 0)]
        count: u64,
        /// Emit JSON-lines instead of CSV.
        #[arg(long)]
        json: bool,
        /// Append to FILE instead of writing to stdout.
        #[arg(long)]
        out: Option<std::path::PathBuf>,
    },
    /// Drive every CPU core with a synthetic workload for N seconds.
    /// Useful for validating a fan curve under sustained load.
    Stress {
        /// Duration in seconds.
        #[arg(long, default_value_t = 30)]
        secs: u64,
        /// Threads to spawn (default: number of logical cores).
        #[arg(long)]
        threads: Option<usize>,
    },
    /// Print a shell completion script (bash, zsh, fish, powershell, elvish).
    Completions {
        /// Target shell.
        #[arg(value_enum)]
        shell: Shell,
        /// Install to the conventional location for this shell instead of
        /// printing to stdout.
        #[arg(long)]
        install: bool,
    },
    /// Write a launchd plist that runs `auto-fan` at boot.
    InstallDaemon {
        /// Preset name from the curves.json config (required).
        #[arg(long)]
        preset: String,
        /// Install as a system LaunchDaemon (writes /Library/LaunchDaemons,
        /// requires sudo and runs at boot for all users). Default installs as
        /// a user LaunchAgent under ~/Library/LaunchAgents.
        #[arg(long)]
        system: bool,
        /// Custom label (default: com.user.mac_fan_mpc.autofan).
        #[arg(long)]
        label: Option<String>,
        /// Print the plist to stdout instead of writing it to disk.
        #[arg(long)]
        print: bool,
    },
    /// Remove the launchd plist installed by `install-daemon` and unload it.
    UninstallDaemon {
        #[arg(long)]
        system: bool,
        #[arg(long)]
        label: Option<String>,
    },
    /// Show whether the launchd job installed by `install-daemon` is loaded
    /// and print its current state (wraps `launchctl print …`).
    DaemonStatus {
        #[arg(long)]
        system: bool,
        #[arg(long)]
        label: Option<String>,
    },
    /// Observe this Mac's current thermal/fan behavior and print a curve string
    /// that approximates what the firmware is doing today. Useful as a starting
    /// point you can hand-tune.
    RecommendCurve {
        /// Total observation time in seconds.
        #[arg(long, default_value_t = 60)]
        secs: u64,
        /// Bucket width in °C for grouping samples.
        #[arg(long, default_value_t = 5.0)]
        bucket_celsius: f32,
        /// Fan index to observe (default: 0).
        #[arg(long, default_value_t = 0)]
        fan: u8,
        /// Temperature SMC key to observe (default: hottest sensor each tick).
        #[arg(long)]
        sensor: Option<String>,
        /// Save the resulting curve as a named preset in ~/.config/mac_fan_mpc/curves.json
        /// (preserves any existing presets in the file).
        #[arg(long)]
        save_as: Option<String>,
        /// Allow `--save-as` to overwrite a preset that already exists.
        /// Without this flag, the save aborts with an error if NAME is taken.
        #[arg(long)]
        force: bool,
    },
    /// Diff two `snapshot` JSON files and print the deltas.
    SnapshotDiff {
        before: std::path::PathBuf,
        after: std::path::PathBuf,
    },
    /// Print every TUI keyboard shortcut grouped by tab.
    Keys,
    /// Print a one-screen capability + configuration inventory.
    Info {
        /// Emit machine-readable JSON instead of the text inventory.
        #[arg(long)]
        json: bool,
        /// Refresh every N seconds (Ctrl-C to stop). 0 = print once and exit.
        #[arg(long, default_value_t = 0)]
        watch: u64,
    },
    /// Print a single-line metrics summary suitable for shell prompts /
    /// tmux status bars / i3 blocks. CPU%, RAM%, GPU%, hottest sensor, each
    /// fan's RPM, and system watts (when SMC exposes them).
    Summary {
        /// Output as `cpu=12 ram=55 …` instead of the human-readable form.
        #[arg(long)]
        kv: bool,
        /// Refresh every N seconds (Ctrl-C to stop). 0 = print once and exit.
        #[arg(long, default_value_t = 0)]
        watch: u64,
    },
    /// Start a tiny HTTP server exposing /metrics (Prometheus text format),
    /// /snapshot (the full JSON), and /health. Binds to localhost by default.
    Serve {
        /// Address:port to bind (e.g. 127.0.0.1:9876, 0.0.0.0:9876).
        #[arg(long, default_value = "127.0.0.1:9876")]
        bind: String,
    },
    /// Run as an MCP (Model Context Protocol) server over stdio so Claude
    /// Code / Claude Desktop / other agents can manage fans, read
    /// temperatures, kill processes, etc. Speaks JSON-RPC 2.0 line-delimited.
    Mcp,
    /// Show SMART self-test status / health of a disk (requires smartmontools).
    /// Run `brew install smartmontools` if `smartctl` isn't on PATH.
    Smart {
        /// Device path or identifier (e.g. /dev/disk0, disk0). Default: disk0.
        #[arg(long, default_value = "disk0")]
        device: String,
        /// Pass extra args to smartctl (e.g. `-x` for full report). Repeatable.
        #[arg(long)]
        all: bool,
    },
    /// Tail the launchd-daemon log files written by `install-daemon`.
    Logs {
        /// Tail the system-daemon logs in /var/log instead of the user-agent
        /// logs in /tmp.
        #[arg(long)]
        system: bool,
        /// Initial number of lines to print before following.
        #[arg(long, default_value_t = 200)]
        lines: u32,
        /// Print the last N lines and exit instead of following.
        #[arg(long)]
        no_follow: bool,
    },
    /// Generate a roff manpage (defaults to stdout; --install writes to ~/share/man/man1).
    Manpage {
        /// Install to ~/share/man/man1/ instead of writing to stdout.
        #[arg(long)]
        install: bool,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Some(Command::DumpKeys { prefix, r#type }) => smc::dump_keys_filtered(prefix.as_deref(), r#type.as_deref()),
        Some(Command::Fans { raw }) => {
            if raw {
                smc::dump_fans_table()
            } else {
                smc::dump_fans_json()
            }
        }
        Some(Command::Temps { raw }) => {
            if raw {
                smc::dump_temps_table()
            } else {
                smc::dump_temps_json()
            }
        }
        Some(Command::SetMode { fan, mode }) => {
            let m = match mode.as_str() {
                "auto" | "0" => 0u8,
                "forced" | "1" => 1u8,
                other => anyhow::bail!("mode must be 'auto'/'0' or 'forced'/'1', got '{other}'"),
            };
            smc::cli_set_mode_multi(&fan, m)
        }
        Some(Command::SetRpm { fan, rpm }) => smc::cli_set_rpm_multi(&fan, rpm),
        Some(Command::Decode { smc_type, hex }) => decode_cli(&smc_type, &hex),
        Some(Command::Read { key, json }) => {
            if json {
                smc::cli_read_json(&key)
            } else {
                smc::cli_read(&key)
            }
        }
        Some(Command::Snapshot { out }) => snapshot(out),
        Some(Command::AutoFan {
            curve,
            preset,
            config,
            sensor,
            sensors,
            fan,
            interval,
            smoothing,
            dry_run,
            quiet,
        }) => {
            let (resolved_curve, resolved_interval, resolved_smoothing) =
                autofan::resolve_curve(curve.as_deref(), preset.as_deref(), config.as_deref())?;
            let sensor_set = match (sensor, sensors) {
                (None, None) => autofan::SensorSet::Hottest,
                (Some(s), None) => autofan::SensorSet::Single(s),
                (None, Some(list)) => autofan::SensorSet::MaxOf(
                    list.split(',')
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect(),
                ),
                _ => unreachable!("clap prevents both --sensor and --sensors"),
            };
            autofan::run(autofan::Config {
                curve: resolved_curve,
                sensors: sensor_set,
                fan,
                interval_secs: resolved_interval.unwrap_or(interval),
                smoothing: resolved_smoothing.unwrap_or(smoothing),
                dry_run,
                quiet,
                reload: preset.as_ref().map(|name| autofan::ReloadSource {
                    config_path: autofan::default_config_path_for(config.as_deref()),
                    preset_name: name.clone(),
                }),
            })
        }
        Some(Command::Presets { config, json }) => {
            if json {
                autofan::list_presets_json(config.as_deref())
            } else {
                autofan::list_presets(config.as_deref())
            }
        }
        Some(Command::Stress { secs, threads }) => stress(secs, threads),
        Some(Command::Completions { shell, install }) => {
            let mut cmd = Cli::command();
            let bin = cmd.get_name().to_string();
            if install {
                install_completion(shell, &mut cmd, &bin)
            } else {
                clap_complete::generate(shell, &mut cmd, bin, &mut std::io::stdout());
                Ok(())
            }
        }
        Some(Command::InstallDaemon {
            preset,
            system,
            label,
            print,
        }) => daemon::install(daemon::InstallOpts {
            preset,
            system,
            label,
            print,
        }),
        Some(Command::UninstallDaemon { system, label }) => daemon::uninstall(system, label),
        Some(Command::DaemonStatus { system, label }) => daemon::status(system, label),
        Some(Command::RecommendCurve {
            secs,
            bucket_celsius,
            fan,
            sensor,
            save_as,
            force,
        }) => recommend_curve(secs, bucket_celsius, fan, sensor, save_as, force),
        Some(Command::SnapshotDiff { before, after }) => snapshot_diff(&before, &after),
        Some(Command::Manpage { install }) => generate_manpage(install),
        Some(Command::Keys) => print_keys(),
        Some(Command::Info { json, watch }) => watch_loop(watch, json, true),
        Some(Command::Summary { kv, watch }) => watch_loop(watch, kv, false),
        Some(Command::Logs {
            system,
            lines,
            no_follow,
        }) => tail_logs(system, lines, no_follow),
        Some(Command::Smart { device, all }) => run_smart(&device, all),
        Some(Command::Serve { bind }) => serve::run(&bind),
        Some(Command::Mcp) => mcp::run(),
        Some(Command::Log {
            interval,
            count,
            json,
            out,
        }) => logger::run(logger::Config {
            interval_secs: interval,
            count,
            json,
            out_path: out,
        }),
        None => app::run(app::AppOptions {
            refresh_ms: cli.refresh_ms,
            alert_temp: cli.alert_temp,
            alert_cpu: cli.alert_cpu,
            keep_awake: cli.keep_awake,
            notifications: !cli.no_notify,
        }),
    }
}

fn recommend_curve(
    secs: u64,
    bucket: f32,
    fan_idx: u8,
    sensor: Option<String>,
    save_as: Option<String>,
    force: bool,
) -> Result<()> {
    use std::collections::BTreeMap;
    use std::time::{Duration, Instant};
    let bucket = bucket.max(1.0);
    let smc = smc::Smc::open()?;
    let fans = smc.fans()?;
    let fan = fans
        .iter()
        .find(|f| f.index == fan_idx)
        .ok_or_else(|| anyhow::anyhow!("fan {fan_idx} not present"))?
        .clone();
    eprintln!(
        "observing fan F{} (max {:.0} rpm) for {}s, bucketed by {}°C…",
        fan.index,
        fan.max.unwrap_or(0.0),
        secs,
        bucket
    );
    // bucket key: integer multiple of `bucket` floor
    let mut samples: BTreeMap<i32, (f32, f32, u32)> = BTreeMap::new(); // bucket → (sum_rpm, sum_temp, n)
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(secs) {
        let temp = match sensor.as_deref() {
            Some(k) => smc.read_numeric(k).ok().map(|c| (k.to_string(), c)),
            None => smc.temperatures().into_iter().max_by(|a, b| {
                a.celsius
                    .partial_cmp(&b.celsius)
                    .unwrap_or(std::cmp::Ordering::Equal)
            }).map(|t| (t.key, t.celsius)),
        };
        let Some((_, t)) = temp else {
            std::thread::sleep(Duration::from_secs(1));
            continue;
        };
        let rpm = smc
            .read_numeric(&format!("F{}Ac", fan.index))
            .unwrap_or(0.0);
        let bkey = (t / bucket).floor() as i32;
        let e = samples.entry(bkey).or_insert((0.0, 0.0, 0));
        e.0 += rpm;
        e.1 += t;
        e.2 += 1;
        std::thread::sleep(Duration::from_secs(1));
    }
    if samples.is_empty() {
        anyhow::bail!("no samples collected — check SMC connection");
    }
    // Flatten the per-bucket accumulators into raw (temp, rpm) tuples and let
    // the shared helper bucket and monotonize them — keeps the derivation
    // logic unit-tested in autofan.rs.
    let flat: Vec<(f32, f32)> = samples
        .iter()
        .flat_map(|(_, (sum_rpm, sum_t, n))| {
            let avg_t = sum_t / *n as f32;
            let avg_rpm = sum_rpm / *n as f32;
            std::iter::repeat_n((avg_t, avg_rpm), *n as usize)
        })
        .collect();
    let points = autofan::derive_curve_from_samples(&flat, bucket);
    eprintln!("samples per bucket:");
    for v in samples.values() {
        eprintln!(
            "  {:>5.1}°C → {:>5.0} rpm  (n={})",
            v.1 / v.2 as f32,
            v.0 / v.2 as f32,
            v.2
        );
    }
    let curve: String = points
        .iter()
        .map(|(t, r)| format!("{:.0}:{:.0}", t, r))
        .collect::<Vec<_>>()
        .join(",");
    println!("{curve}");
    eprintln!();
    if points.len() < 2 {
        eprintln!(
            "only {} bucket(s) observed — re-run with --secs higher and put the Mac under varied load to capture more of the curve.",
            points.len()
        );
    } else {
        eprintln!("try it with:");
        eprintln!(
            "  mac_fan_mpc auto-fan --curve \"{curve}\" --fan {} --dry-run",
            fan.index
        );
    }
    if let Some(name) = save_as {
        save_curve_as_preset(&name, &points, &sensor, force)?;
    }
    Ok(())
}

fn save_curve_as_preset(
    name: &str,
    points: &[(f32, f32)],
    sensor: &Option<String>,
    force: bool,
) -> Result<()> {
    if points.len() < 2 {
        anyhow::bail!(
            "refusing to save a preset with fewer than 2 points; rerun with --secs higher"
        );
    }
    let path = autofan::default_config_path();
    let mut file = if path.exists() {
        let body = std::fs::read_to_string(&path)?;
        serde_json::from_str::<autofan::PresetFile>(&body).unwrap_or_else(|_| {
            autofan::PresetFile {
                curves: std::collections::BTreeMap::new(),
            }
        })
    } else {
        autofan::PresetFile {
            curves: std::collections::BTreeMap::new(),
        }
    };
    if file.curves.contains_key(name) && !force {
        anyhow::bail!(
            "preset '{name}' already exists in {} — pass --force to overwrite",
            path.display()
        );
    }
    let description = match sensor {
        Some(k) => Some(format!("recommend-curve observation on {k}")),
        None => Some("recommend-curve observation (hottest sensor)".into()),
    };
    file.curves.insert(
        name.to_string(),
        autofan::Preset {
            points: points.to_vec(),
            interval: Some(2),
            smoothing: Some(0.4),
            description,
        },
    );
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&path, serde_json::to_string_pretty(&file)?)?;
    eprintln!();
    eprintln!("saved preset '{name}' → {}", path.display());
    eprintln!("run it with:");
    eprintln!("  mac_fan_mpc auto-fan --preset {name}");
    Ok(())
}

fn snapshot_diff(before: &std::path::Path, after: &std::path::Path) -> Result<()> {
    let a: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(before)?)?;
    let b: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(after)?)?;
    println!("snapshot diff:");
    println!("  before: {}", before.display());
    println!("  after:  {}", after.display());
    println!();
    let pairs: &[(&str, &[&str])] = &[
        ("uptime_s",       &["host", "uptime_secs"]),
        ("cpu_pct",        &["cpu", "global_usage_pct"]),
        ("mem_used_pct",   &["memory", "used_pct"]),
        ("mem_used",       &["memory", "used"]),
        ("swap_used",      &["memory", "swap_used"]),
        ("gpu_util_pct",   &["gpu", "device_util_pct"]),
        ("gpu_mem_in_use", &["gpu", "in_use_bytes"]),
        ("sys_watts",      &["power", "system_watts"]),
        ("cpu_watts",      &["power", "cpu_watts"]),
        ("gpu_watts",      &["power", "gpu_watts"]),
    ];
    for (label, path) in pairs {
        let av = walk(&a, path);
        let bv = walk(&b, path);
        match (av, bv) {
            (Some(av), Some(bv)) => {
                let af = av.as_f64();
                let bf = bv.as_f64();
                match (af, bf) {
                    (Some(a), Some(b)) => println!(
                        "  {label:<14}  {a:>14.3}  →  {b:>14.3}   Δ {:+.3}",
                        b - a
                    ),
                    _ => println!("  {label:<14}  {av}  →  {bv}"),
                }
            }
            (Some(av), None) => println!("  {label:<14}  {av}  →  (missing)"),
            (None, Some(bv)) => println!("  {label:<14}  (missing)  →  {bv}"),
            _ => {}
        }
    }
    // Hottest sensor
    let hot_a = a["temperatures"].as_array().and_then(|arr| {
        arr.iter().max_by(|a, b| {
            a["celsius"].as_f64().unwrap_or(0.0)
                .partial_cmp(&b["celsius"].as_f64().unwrap_or(0.0))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
    });
    let hot_b = b["temperatures"].as_array().and_then(|arr| {
        arr.iter().max_by(|a, b| {
            a["celsius"].as_f64().unwrap_or(0.0)
                .partial_cmp(&b["celsius"].as_f64().unwrap_or(0.0))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
    });
    if let (Some(a), Some(b)) = (hot_a, hot_b) {
        println!(
            "  {:<14}  {} {:.2}°C  →  {} {:.2}°C   Δ {:+.2}",
            "hottest",
            a["label"].as_str().unwrap_or(""),
            a["celsius"].as_f64().unwrap_or(0.0),
            b["label"].as_str().unwrap_or(""),
            b["celsius"].as_f64().unwrap_or(0.0),
            b["celsius"].as_f64().unwrap_or(0.0) - a["celsius"].as_f64().unwrap_or(0.0)
        );
    }
    // Fans
    if let (Some(fa), Some(fb)) = (a["fans"].as_array(), b["fans"].as_array()) {
        for (af, bf) in fa.iter().zip(fb.iter()) {
            let idx = af["index"].as_i64().unwrap_or(0);
            let arpm = af["actual_rpm"].as_f64().unwrap_or(0.0);
            let brpm = bf["actual_rpm"].as_f64().unwrap_or(0.0);
            println!(
                "  fan{idx}_rpm       {arpm:>14.0}  →  {brpm:>14.0}   Δ {:+.0}",
                brpm - arpm
            );
        }
    }
    Ok(())
}

fn walk<'a>(v: &'a serde_json::Value, path: &[&str]) -> Option<&'a serde_json::Value> {
    let mut cur = v;
    for p in path {
        cur = cur.get(*p)?;
    }
    Some(cur)
}

fn decode_cli(smc_type: &str, hex: &str) -> Result<()> {
    let bytes = smc::parse_hex(hex)?;
    let dtype = smc::fourcc_padded(smc_type)?;
    match smc::decode_numeric_public(dtype, &bytes) {
        Some(v) => {
            println!("type:    {}", smc_type);
            println!("bytes:   {} ({} bytes)", hex, bytes.len());
            println!("decoded: {v}");
            Ok(())
        }
        None => anyhow::bail!(
            "cannot decode {} bytes as type '{}'",
            bytes.len(),
            smc_type
        ),
    }
}

/// Generic watch wrapper: runs `info` or `summary` once if `watch == 0`,
/// otherwise clears the screen and reprints every `watch` seconds until SIGINT.
fn watch_loop(watch: u64, fmt_flag: bool, is_info: bool) -> Result<()> {
    if watch == 0 {
        return if is_info {
            print_info(fmt_flag)
        } else {
            print_summary(fmt_flag)
        };
    }
    loop {
        // ANSI clear + cursor home. Cheaper than spawning `clear`.
        print!("\x1b[2J\x1b[H");
        if is_info {
            print_info(fmt_flag)?;
        } else {
            print_summary(fmt_flag)?;
        }
        std::thread::sleep(std::time::Duration::from_secs(watch));
    }
}

fn print_summary(kv: bool) -> Result<()> {
    // Need two refreshes to get a real CPU% delta.
    let mut sys = system::SystemSnapshot::new();
    std::thread::sleep(std::time::Duration::from_millis(500));
    sys.refresh();
    let gpu = sys.gpu_stats().and_then(|g| g.device_util).unwrap_or(0.0);
    let (fans, hottest, watts) = match smc::Smc::open() {
        Ok(s) => {
            let f = s.fans().unwrap_or_default();
            let h = s.temperatures().into_iter().max_by(|a, b| {
                a.celsius
                    .partial_cmp(&b.celsius)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            let w = s.power().system_watts;
            (f, h, w)
        }
        Err(_) => (Vec::new(), None, None),
    };
    let cpu = sys.global_cpu();
    let ram = sys.memory_used_pct();

    // Per-cluster averages so consumers can see how work is distributed.
    let per_core = sys.per_cpu();
    let clusters = system::detect_cpu_clusters();
    let cluster_avg: Vec<(String, f32)> = clusters
        .iter()
        .filter_map(|c| {
            let end = (c.start + c.count).min(per_core.len());
            let slice = &per_core[c.start..end];
            if slice.is_empty() {
                return None;
            }
            let avg = slice.iter().sum::<f32>() / slice.len() as f32;
            let short = c
                .label
                .split_whitespace()
                .next()
                .unwrap_or(&c.label)
                .to_lowercase();
            Some((short, avg))
        })
        .collect();

    if kv {
        let mut parts = vec![
            format!("cpu={cpu:.1}"),
            format!("ram={ram:.1}"),
            format!("gpu={gpu:.0}"),
        ];
        for (name, v) in &cluster_avg {
            parts.push(format!("cpu_{name}={v:.1}"));
        }
        if let Some(h) = &hottest {
            parts.push(format!("hot={:.1}", h.celsius));
        }
        for f in &fans {
            if let Some(a) = f.actual {
                parts.push(format!("fan{}={:.0}", f.index, a));
            }
        }
        if let Some(w) = watts {
            parts.push(format!("watts={w:.1}"));
        }
        println!("{}", parts.join(" "));
    } else {
        let mut parts = vec![
            format!("CPU {cpu:.0}%"),
            format!("RAM {ram:.0}%"),
            format!("GPU {gpu:.0}%"),
        ];
        for (name, v) in &cluster_avg {
            let upper = name
                .chars()
                .next()
                .map(|c| c.to_ascii_uppercase())
                .unwrap_or('?');
            parts.push(format!("{upper} {v:.0}%"));
        }
        if let Some(h) = &hottest {
            parts.push(format!("{:.1}°C", h.celsius));
        }
        for f in &fans {
            if let Some(a) = f.actual {
                parts.push(format!("F{} {:.0}rpm", f.index, a));
            }
        }
        if let Some(w) = watts {
            parts.push(format!("{w:.1}W"));
        }
        println!("{}", parts.join("  "));
    }
    Ok(())
}

fn print_info(json: bool) -> Result<()> {
    let sys = system::SystemSnapshot::new();
    let (smc_state, smc_key_count, fans, temp_count) = match smc::Smc::open() {
        Ok(s) => {
            let f = s.fans().unwrap_or_default();
            let t = s.temperatures().len();
            let n = s.list_keys().map(|v| v.len()).unwrap_or(0);
            (
                format!("connected ({} keys)", n),
                n,
                f,
                t,
            )
        }
        Err(e) => (format!("unavailable: {e}"), 0, Vec::new(), 0),
    };
    let clusters = system::detect_cpu_clusters();
    let pressure = system::VmStats::pressure_level()
        .map(|(_n, l)| l.to_string())
        .unwrap_or_else(|| "n/a".into());
    let battery_info = system::battery_info();
    let battery_state = battery_info
        .as_ref()
        .map(|b| {
            b.charge_pct
                .map(|p| format!("{p:.0}% {}", b.state.clone().unwrap_or_default()))
                .unwrap_or_else(|| b.source.clone().unwrap_or_else(|| "present".into()))
        })
        .unwrap_or_else(|| "absent".into());
    let snapshots_dir = dirs::home_dir()
        .map(|h| h.join(".config/mac_fan_mpc/snapshots"))
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    let config_path = autofan::default_config_path().display().to_string();
    let state_path = state::state_path().display().to_string();

    if json {
        let payload = serde_json::json!({
            "version": env!("CARGO_PKG_VERSION"),
            "build_profile": if cfg!(debug_assertions) { "debug" } else { "release" },
            "hardware": {
                "host": sys.host_name,
                "os": format!("{} {}",
                    sys.os_name.clone().unwrap_or_default(),
                    sys.os_version.clone().unwrap_or_default()),
                "kernel": sys.kernel_version,
                "cpu_brand": sys.cpu_brand,
                "logical_cores": sys.logical_core_count,
                "physical_cores": sys.physical_core_count,
                "clusters": clusters.iter().map(|c| serde_json::json!({
                    "label": c.label,
                    "start": c.start,
                    "count": c.count,
                })).collect::<Vec<_>>(),
                "memory_bytes": sys.memory_total(),
                "battery": battery_state,
            },
            "smc": {
                "state": smc_state,
                "key_count": smc_key_count,
                "fans": fans.iter().map(|f| serde_json::json!({
                    "index": f.index,
                    "max_rpm": f.max,
                    "mode": f.mode,
                })).collect::<Vec<_>>(),
                "temp_sensor_count": temp_count,
                "root": system::is_root(),
            },
            "memory": {
                "pressure_level": pressure,
            },
            "paths": {
                "config": config_path,
                "state": state_path,
                "snapshots": snapshots_dir,
            },
        });
        println!("{}", serde_json::to_string_pretty(&payload)?);
        return Ok(());
    }

    println!("mac_fan_mpc {} ({} build)",
        env!("CARGO_PKG_VERSION"),
        if cfg!(debug_assertions) { "debug" } else { "release" });
    println!();
    println!("hardware");
    println!("  host       : {}", sys.host_name.clone().unwrap_or_default());
    println!("  os         : {} {}", sys.os_name.clone().unwrap_or_default(), sys.os_version.clone().unwrap_or_default());
    println!("  kernel     : {}", sys.kernel_version.clone().unwrap_or_default());
    println!("  cpu        : {} ({} logical / {} physical)", sys.cpu_brand, sys.logical_core_count, sys.physical_core_count);
    if !clusters.is_empty() {
        for c in &clusters {
            println!("    cluster  : {} (cores {}..{})", c.label, c.start, c.start + c.count - 1);
        }
    }
    println!("  memory     : {}", crate::util::human_bytes(sys.memory_total()));
    println!("  battery    : {battery_state}");
    println!();
    println!("smc");
    println!("  state      : {smc_state}");
    println!("  fans       : {}", fans.len());
    for f in &fans {
        let max = f.max.map(|v| format!("{v:.0} rpm")).unwrap_or("?".into());
        let mode = f.mode.map(|m| if m == 0 { "auto" } else { "forced" }).unwrap_or("?");
        println!("    F{}        : max {max}, mode {mode}", f.index);
    }
    println!("  temp keys  : {temp_count}");
    println!("  root       : {}", if system::is_root() { "yes" } else { "no (fan writes will fail)" });
    println!();
    println!("memory");
    println!("  pressure   : {pressure}");
    println!();
    println!("paths");
    println!("  config     : {config_path}");
    println!("  state      : {state_path}");
    println!("  snapshots  : {snapshots_dir}");
    Ok(())
}

fn run_smart(device: &str, all: bool) -> Result<()> {
    let dev = if device.starts_with("/dev/") {
        device.to_string()
    } else {
        format!("/dev/{device}")
    };
    // Resolve the smartctl binary up front so we can produce a useful error.
    let which = std::process::Command::new("which")
        .arg("smartctl")
        .output()
        .ok();
    let smartctl = match which {
        Some(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).trim().to_string(),
        _ => anyhow::bail!(
            "smartctl not found on PATH.\n\
             install with: brew install smartmontools\n\
             then re-run: mac_fan_mpc smart --device {dev}"
        ),
    };
    let mut cmd = std::process::Command::new(&smartctl);
    if all {
        cmd.args(["-x", "-A", &dev]);
    } else {
        cmd.args(["-H", "-i", "-A", &dev]);
    }
    let status = cmd
        .spawn()
        .with_context(|| format!("spawn {smartctl}"))?
        .wait()
        .with_context(|| "wait smartctl")?;
    if !status.success() {
        // smartctl exits with bitmasked codes; most failure modes (need-sudo,
        // unknown disk, no SMART support) print useful diagnostics already.
        anyhow::bail!("smartctl exited with {status:?}");
    }
    Ok(())
}

fn tail_logs(system: bool, lines: u32, no_follow: bool) -> Result<()> {
    let dir = if system { "/var/log" } else { "/tmp" };
    let out = format!("{dir}/mac_fan_mpc.out.log");
    let err = format!("{dir}/mac_fan_mpc.err.log");
    let exists = |p: &str| std::path::Path::new(p).exists();
    if !exists(&out) && !exists(&err) {
        anyhow::bail!(
            "no daemon logs at {out} or {err}\n\
             did you `install-daemon` and then `launchctl bootstrap …`?"
        );
    }
    let mut targets: Vec<String> = Vec::new();
    if exists(&out) {
        targets.push(out);
    }
    if exists(&err) {
        targets.push(err);
    }
    let mut cmd = std::process::Command::new("tail");
    cmd.args(["-n", &lines.to_string()]);
    if !no_follow {
        // -F follows by name and survives log rotation.
        cmd.arg("-F");
    }
    for t in &targets {
        cmd.arg(t);
    }
    let status = cmd
        .spawn()
        .with_context(|| "spawn tail")?
        .wait()
        .with_context(|| "wait tail")?;
    if !status.success() {
        anyhow::bail!("tail exited with {status:?}");
    }
    Ok(())
}

fn print_keys() -> Result<()> {
    print!(
        "mac_fan_mpc TUI keyboard reference
==================================

Global
  q, Ctrl-C        quit
  Tab / Shift-Tab  next / previous tab
  1..8             jump to tab (1=Overview, 8=Power)
  p                pause / resume polling
  r                force refresh
  e                export snapshot JSON to ~/.config/mac_fan_mpc/snapshots/
  ?, F1            help overlay
  mouse click      switch tab (tab bar) / select row (process or fan)
  mouse scroll     scroll the Processes list

Processes
  Up/Down, PgUp/PgDn  move selection
  s                cycle sort column
  t                toggle tree / flat view
  /                filter by name/cmd/pid (Enter commits, Esc cancels)
  k / K            SIGTERM / SIGKILL (asks for confirmation)
  z / c            SIGSTOP (pause) / SIGCONT (resume)
  n                renice -20..=20
  i                info overlay (cmdline + lsof -p PID, scrollable)
  Space            pin / unpin (★ marker, stays at top)
  E                export current list to CSV

Fans
  Up/Down          select fan
  a / f            mode auto / forced
  + / -            target ±100 RPM     ([ / ] = ±500)
  m / n            target = max / min
  s                prompt for exact target RPM
  C                capture current (hottest temp, fan rpm) into 'live' preset

Disk/Net
  N                open network-connections overlay (lsof -iTCP -iUDP)

Power
  R                reset GPU memory session peak

Confirmation modals
  y / Enter        confirm
  n / Esc          cancel
"
    );
    Ok(())
}

fn generate_manpage(install: bool) -> Result<()> {
    let cmd = Cli::command();
    let man = clap_mangen::Man::new(cmd);
    let mut buf: Vec<u8> = Vec::new();
    man.render(&mut buf)?;
    if install {
        let dir = dirs::home_dir()
            .ok_or_else(|| anyhow::anyhow!("HOME not set"))?
            .join("share")
            .join("man")
            .join("man1");
        std::fs::create_dir_all(&dir)
            .with_context(|| format!("create {}", dir.display()))?;
        let path = dir.join("mac_fan_mpc.1");
        std::fs::write(&path, &buf).with_context(|| format!("write {}", path.display()))?;
        println!("wrote manpage to {}", path.display());
        println!();
        println!("ensure ~/share/man is in your MANPATH, e.g. add to ~/.zshrc:");
        println!("  export MANPATH=\"$HOME/share/man:$MANPATH\"");
        println!("then: man mac_fan_mpc");
    } else {
        use std::io::Write;
        std::io::stdout().write_all(&buf)?;
    }
    Ok(())
}

fn install_completion(shell: Shell, cmd: &mut clap::Command, bin: &str) -> Result<()> {
    let home = dirs::home_dir().ok_or_else(|| anyhow::anyhow!("HOME not set"))?;
    let (dir, filename) = match shell {
        Shell::Zsh => (
            home.join(".zsh").join("completions"),
            format!("_{bin}"),
        ),
        Shell::Bash => (
            home.join(".local")
                .join("share")
                .join("bash-completion")
                .join("completions"),
            bin.to_string(),
        ),
        Shell::Fish => (
            home.join(".config").join("fish").join("completions"),
            format!("{bin}.fish"),
        ),
        Shell::Elvish => (
            home.join(".config").join("elvish").join("lib"),
            format!("{bin}.elv"),
        ),
        Shell::PowerShell => (
            home.join(".config").join("powershell"),
            format!("{bin}.ps1"),
        ),
        other => anyhow::bail!("unsupported shell for --install: {other:?}"),
    };
    std::fs::create_dir_all(&dir)
        .with_context(|| format!("create {}", dir.display()))?;
    let path = dir.join(&filename);
    let mut file = std::fs::File::create(&path)
        .with_context(|| format!("create {}", path.display()))?;
    clap_complete::generate(shell, cmd, bin.to_string(), &mut file);
    println!("wrote completion to {}", path.display());
    match shell {
        Shell::Zsh => {
            println!();
            println!("add to ~/.zshrc if not already present:");
            println!("  fpath=({} $fpath)", dir.display());
            println!("  autoload -Uz compinit && compinit");
        }
        Shell::Bash => {
            println!();
            println!("make sure your shell sources bash-completion (most distros do by default).");
        }
        Shell::Fish => {
            println!();
            println!("fish picks this up on the next prompt.");
        }
        _ => {}
    }
    Ok(())
}

fn stress(secs: u64, threads: Option<usize>) -> Result<()> {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Instant;

    let n = threads.unwrap_or_else(|| {
        std::thread::available_parallelism()
            .map(|p| p.get())
            .unwrap_or(8)
    });
    let stop = Arc::new(AtomicBool::new(false));
    eprintln!("stress: {n} threads for {secs}s");

    let start = Instant::now();
    let mut handles = Vec::with_capacity(n);
    for i in 0..n {
        let stop = stop.clone();
        handles.push(std::thread::spawn(move || {
            // Burn cycles with a non-trivial loop the compiler can't elide.
            let mut x: f64 = i as f64 * 1.234567;
            let mut k: u64 = 1;
            loop {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                for _ in 0..200_000 {
                    x = (x * 1.0000001 + 0.0000023).sin().cos().sqrt().abs();
                    k = k.wrapping_add(x.to_bits());
                }
            }
            std::hint::black_box(k);
        }));
    }
    while start.elapsed().as_secs() < secs {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    stop.store(true, Ordering::Relaxed);
    for h in handles {
        let _ = h.join();
    }
    eprintln!("stress: done in {:.1}s", start.elapsed().as_secs_f64());
    Ok(())
}

fn snapshot(out_path: Option<std::path::PathBuf>) -> Result<()> {
    let smc = smc::Smc::open().ok();
    let (fans, temps, power) = if let Some(s) = &smc {
        (
            s.fans().unwrap_or_default(),
            s.temperatures(),
            s.power(),
        )
    } else {
        (Vec::new(), Vec::new(), smc::PowerInfo::default())
    };

    let mut sys = system::SystemSnapshot::new();
    // Sleep one second so CPU usage deltas are populated before sampling.
    std::thread::sleep(std::time::Duration::from_millis(1000));
    sys.refresh();

    let (l1, l5, l15) = sys.load_average();
    let top_processes = {
        let mut ps = sys.processes();
        ps.sort_by(|a, b| {
            b.cpu
                .partial_cmp(&a.cpu)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        ps.into_iter()
            .take(20)
            .map(|p| {
                serde_json::json!({
                    "pid": p.pid,
                    "ppid": p.ppid,
                    "name": p.name,
                    "cpu_pct": p.cpu,
                    "memory_bytes": p.memory,
                    "read_bytes_per_sec": p.disk_read,
                    "write_bytes_per_sec": p.disk_write,
                    "status": p.status,
                    "user": p.user,
                })
            })
            .collect::<Vec<_>>()
    };
    let out = serde_json::json!({
        "mac_fan_mpc_version": env!("CARGO_PKG_VERSION"),
        "captured_at": chrono::Local::now().to_rfc3339(),
        "host": {
            "name": sys.host_name,
            "os": format!("{} {}", sys.os_name.clone().unwrap_or_default(), sys.os_version.clone().unwrap_or_default()),
            "kernel": sys.kernel_version,
            "uptime_secs": sys.uptime_secs(),
            "load_average": [l1, l5, l15],
            "process_count": sys.process_count(),
        },
        "cpu": {
            "brand": sys.cpu_brand,
            "logical_cores": sys.logical_core_count,
            "physical_cores": sys.physical_core_count,
            "global_usage_pct": sys.global_cpu(),
            "per_core_pct": sys.per_cpu(),
            "per_core_mhz": sys.cpu_freqs_mhz(),
        },
        "memory": {
            "total": sys.memory_total(),
            "used": sys.memory_used(),
            "free": sys.memory_free(),
            "available": sys.memory_available(),
            "used_pct": sys.memory_used_pct(),
            "swap_total": sys.swap_total(),
            "swap_used": sys.swap_used(),
            "swap_used_pct": sys.swap_used_pct(),
            "vm_stats": system::VmStats::read().map(|v| serde_json::json!({
                "page_size_bytes": v.page_size_bytes,
                "free_pages": v.free_pages,
                "active_pages": v.active_pages,
                "inactive_pages": v.inactive_pages,
                "wired_pages": v.wired_pages,
                "compressed_pages": v.compressed_pages,
                "wired_bytes": v.wired_bytes(),
                "compressed_bytes": v.compressed_bytes(),
                "pageins_total": v.pageins_total,
                "pageouts_total": v.pageouts_total,
                "swapins_total": v.swapins_total,
                "swapouts_total": v.swapouts_total,
            })),
            "pressure_level": system::VmStats::pressure_level()
                .map(|(n, label)| serde_json::json!({"raw": n, "label": label})),
        },
        "cpu_clusters": system::detect_cpu_clusters().into_iter().map(|c| {
            serde_json::json!({
                "label": c.label,
                "start": c.start,
                "count": c.count,
            })
        }).collect::<Vec<_>>(),
        "gpu": sys.gpu_stats().map(|g| serde_json::json!({
            "device_util_pct": g.device_util,
            "renderer_util_pct": g.renderer_util,
            "tiler_util_pct": g.tiler_util,
            "in_use_bytes": g.in_use_bytes,
            "allocated_bytes": g.allocated_bytes,
        })),
        "fans": fans.iter().map(|f| serde_json::json!({
            "index": f.index,
            "name": f.name,
            "actual_rpm": f.actual,
            "target_rpm": f.target,
            "min_rpm": f.min,
            "max_rpm": f.max,
            "mode": f.mode,
            "mode_label": f.mode.map(|m| if m == 0 { "auto" } else { "forced" }),
        })).collect::<Vec<_>>(),
        "temperatures": temps.iter().map(|t| serde_json::json!({
            "key": t.key,
            "label": t.label,
            "celsius": t.celsius,
        })).collect::<Vec<_>>(),
        "power": {
            "system_watts": power.system_watts,
            "cpu_watts": power.cpu_watts,
            "gpu_watts": power.gpu_watts,
            "battery_amperes": power.battery_amperes,
        },
        "disks": sys.disks().iter().map(|d| serde_json::json!({
            "mount": d.mount,
            "fs": d.fs,
            "total": d.total,
            "available": d.available,
            "read_bytes_per_sec": d.read_bytes_per_sec,
            "write_bytes_per_sec": d.write_bytes_per_sec,
        })).collect::<Vec<_>>(),
        "networks": sys.networks().iter().map(|n| serde_json::json!({
            "name": n.name,
            "rx_per_sec": n.rx_per_sec,
            "tx_per_sec": n.tx_per_sec,
            "rx_total": n.rx_total,
            "tx_total": n.tx_total,
        })).collect::<Vec<_>>(),
        "top_processes": top_processes,
    });
    let body = serde_json::to_string_pretty(&out)?;
    match out_path {
        Some(path) => {
            if let Some(dir) = path.parent() {
                if !dir.as_os_str().is_empty() {
                    std::fs::create_dir_all(dir)?;
                }
            }
            std::fs::write(&path, &body)?;
            eprintln!("wrote snapshot to {}", path.display());
        }
        None => println!("{body}"),
    }
    Ok(())
}
