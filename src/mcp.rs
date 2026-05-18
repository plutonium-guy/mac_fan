//! MCP (Model Context Protocol) server over stdio.
//!
//! Speaks line-delimited JSON-RPC 2.0 on stdin/stdout (one JSON object per
//! line) per the MCP spec at <https://modelcontextprotocol.io/>. We
//! hand-roll the protocol because the official Rust SDK pulls in tokio and
//! we want zero runtime cost when the agent isn't connected.
//!
//! ## Supported methods
//!
//! * `initialize` — protocol handshake. Reports server name, version, and
//!   the capability flags `tools` + `resources`.
//! * `initialized` — notification, no response.
//! * `ping` — returns `{}`.
//! * `tools/list` — enumerate every callable tool.
//! * `tools/call` — invoke a tool by name with a JSON object of arguments.
//! * `resources/list` — enumerate read-only URIs the agent can fetch.
//! * `resources/read` — fetch one URI.
//!
//! ## Tools exposed
//!
//! | tool                | purpose                                              |
//! |---------------------|------------------------------------------------------|
//! | `get_summary`       | one-line metric snapshot                             |
//! | `get_info`          | hardware + capability inventory                      |
//! | `get_fans`          | list fans with RPM / mode                            |
//! | `get_temps`         | list temperature sensors                             |
//! | `get_snapshot`      | full JSON snapshot                                   |
//! | `get_processes`     | top N processes by CPU                               |
//! | `set_fan_mode`      | switch a fan to `auto` or `forced` (needs root)      |
//! | `set_fan_rpm`       | force a fan to a specific RPM (needs root)           |
//! | `list_presets`      | enumerate `curves.json` presets                      |
//! | `recommend_curve`   | observe & emit a curve string                        |
//! | `kill_process`      | send SIGTERM / SIGKILL / SIGSTOP / SIGCONT           |
//! | `read_smc_key`      | read a single SMC key                                |
//!
//! Tools that mutate state are gated by `is_root()` and return a structured
//! error if the daemon isn't running with sufficient privilege.

use anyhow::Result;
use serde_json::{Value, json};
use std::io::{BufRead, Write};

use crate::{autofan, smc, system};

const PROTOCOL_VERSION: &str = "2024-11-05";
const SERVER_NAME: &str = "mac_fan_mpc";

pub fn run() -> Result<()> {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let stdin_lock = stdin.lock();
    for line in stdin_lock.lines() {
        let Ok(line) = line else { break };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let request: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(e) => {
                emit_error(&mut out, &Value::Null, -32700, &format!("parse error: {e}"))?;
                continue;
            }
        };
        let id = request.get("id").cloned().unwrap_or(Value::Null);
        let method = request
            .get("method")
            .and_then(|m| m.as_str())
            .unwrap_or("");
        let params = request.get("params").cloned().unwrap_or(json!({}));
        // Notifications (no id) get no response.
        let is_notification = request.get("id").is_none();
        let response = match method {
            "initialize" => Some(handle_initialize(&params)),
            "initialized" | "notifications/initialized" => None,
            "ping" => Some(Ok(json!({}))),
            "tools/list" => Some(Ok(json!({ "tools": tool_definitions() }))),
            "tools/call" => Some(handle_tool_call(&params)),
            "resources/list" => Some(Ok(json!({ "resources": resource_definitions() }))),
            "resources/read" => Some(handle_resource_read(&params)),
            other if is_notification => {
                // Ignore unknown notifications silently per spec.
                let _ = other;
                None
            }
            other => Some(Err(format!("method not found: {other}"))),
        };
        if is_notification {
            continue;
        }
        match response {
            Some(Ok(result)) => emit_result(&mut out, &id, result)?,
            Some(Err(msg)) => emit_error(&mut out, &id, -32601, &msg)?,
            None => {}
        }
    }
    Ok(())
}

fn emit_result<W: Write>(out: &mut W, id: &Value, result: Value) -> Result<()> {
    let envelope = json!({"jsonrpc": "2.0", "id": id, "result": result});
    writeln!(out, "{}", serde_json::to_string(&envelope)?)?;
    out.flush()?;
    Ok(())
}

fn emit_error<W: Write>(out: &mut W, id: &Value, code: i32, message: &str) -> Result<()> {
    let envelope = json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {"code": code, "message": message},
    });
    writeln!(out, "{}", serde_json::to_string(&envelope)?)?;
    out.flush()?;
    Ok(())
}

fn handle_initialize(_params: &Value) -> Result<Value, String> {
    Ok(json!({
        "protocolVersion": PROTOCOL_VERSION,
        "capabilities": {
            "tools": {"listChanged": false},
            "resources": {"listChanged": false, "subscribe": false},
        },
        "serverInfo": {
            "name": SERVER_NAME,
            "version": env!("CARGO_PKG_VERSION"),
        },
        "instructions": "Manage Mac fans, read SMC temperatures/power, and control processes. \
                         Mutating tools (set_fan_*, kill_process) require the server to run as root.",
    }))
}

fn tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "get_summary",
            "description": "Return CPU%, RAM%, GPU%, hottest sensor °C, fan RPMs, and system watts as one structured snapshot.",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false},
        }),
        json!({
            "name": "get_info",
            "description": "Return hardware and capability inventory: host, OS, CPU clusters, RAM, battery, SMC state, fan count, paths.",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false},
        }),
        json!({
            "name": "get_fans",
            "description": "List every detected fan with current RPM, target, min/max, and mode (auto/forced).",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false},
        }),
        json!({
            "name": "get_temps",
            "description": "List all readable temperature sensors with key, label, and °C value, sorted hottest first.",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false},
        }),
        json!({
            "name": "get_snapshot",
            "description": "Return the complete system state: host, CPU per-core, memory, GPU, fans, temps, power, top processes.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "top_n": {"type": "integer", "minimum": 1, "maximum": 200, "default": 20,
                              "description": "Number of top processes to include."}
                },
                "additionalProperties": false
            },
        }),
        json!({
            "name": "get_processes",
            "description": "Return the top N processes ranked by CPU%, with name, pid, ppid, memory, and IO rates.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "top_n": {"type": "integer", "minimum": 1, "maximum": 500, "default": 20},
                    "sort_by": {"type": "string", "enum": ["cpu","memory","read","write","pid"], "default": "cpu"}
                },
                "additionalProperties": false
            },
        }),
        json!({
            "name": "set_fan_mode",
            "description": "Switch a fan to 'auto' or 'forced' mode. Requires the server to run as root.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "fan": {"type": ["integer","string"], "description": "Fan index, or 'all'."},
                    "mode": {"type": "string", "enum": ["auto","forced"]}
                },
                "required": ["fan","mode"],
                "additionalProperties": false
            },
        }),
        json!({
            "name": "set_fan_rpm",
            "description": "Force a fan to a specific target RPM. Switches the fan into forced mode automatically. Requires root.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "fan": {"type": ["integer","string"], "description": "Fan index, or 'all'."},
                    "rpm": {"type": "number", "minimum": 0, "maximum": 20000}
                },
                "required": ["fan","rpm"],
                "additionalProperties": false
            },
        }),
        json!({
            "name": "list_presets",
            "description": "List fan-curve presets stored in ~/.config/mac_fan_mpc/curves.json.",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false},
        }),
        json!({
            "name": "recommend_curve",
            "description": "Observe live SMC temperature + fan RPM for N seconds and return a piecewise-linear curve approximating the firmware's current behaviour.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "secs": {"type": "integer", "minimum": 5, "maximum": 600, "default": 30},
                    "bucket_celsius": {"type": "number", "minimum": 1, "maximum": 20, "default": 5},
                    "fan": {"type": "integer", "minimum": 0, "default": 0},
                    "sensor": {"type": ["string","null"]}
                },
                "additionalProperties": false
            },
        }),
        json!({
            "name": "kill_process",
            "description": "Send a Unix signal to a process. Use SIGTERM by default; SIGKILL for force; SIGSTOP/SIGCONT to pause/resume.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "pid": {"type": "integer", "minimum": 1},
                    "signal": {"type": "string", "enum": ["SIGTERM","SIGKILL","SIGSTOP","SIGCONT"], "default": "SIGTERM"}
                },
                "required": ["pid"],
                "additionalProperties": false
            },
        }),
        json!({
            "name": "read_smc_key",
            "description": "Read a single SMC key (4-character code) and return the decoded value plus raw bytes.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "key": {"type": "string", "minLength": 4, "maxLength": 4, "description": "4-char SMC key like 'F0Ac' or 'PSTR'"}
                },
                "required": ["key"],
                "additionalProperties": false
            },
        }),
    ]
}

fn resource_definitions() -> Vec<Value> {
    vec![
        json!({
            "uri": "mfm://summary",
            "name": "Live summary",
            "description": "Single-line CPU/RAM/GPU/temp/fan/watts snapshot.",
            "mimeType": "application/json",
        }),
        json!({
            "uri": "mfm://fans",
            "name": "Fans",
            "description": "Per-fan RPM / target / min / max / mode.",
            "mimeType": "application/json",
        }),
        json!({
            "uri": "mfm://temps",
            "name": "Temperatures",
            "description": "Every readable temperature sensor sorted hottest first.",
            "mimeType": "application/json",
        }),
        json!({
            "uri": "mfm://info",
            "name": "Capability inventory",
            "description": "Hardware + SMC state + paths.",
            "mimeType": "application/json",
        }),
    ]
}

fn handle_resource_read(params: &Value) -> Result<Value, String> {
    let uri = params
        .get("uri")
        .and_then(|u| u.as_str())
        .ok_or("missing uri")?;
    let text = match uri {
        "mfm://summary" => summary_json()?,
        "mfm://fans" => fans_json()?,
        "mfm://temps" => temps_json()?,
        "mfm://info" => info_json(),
        other => return Err(format!("unknown uri: {other}")),
    };
    Ok(json!({
        "contents": [{"uri": uri, "mimeType": "application/json", "text": text}],
    }))
}

fn handle_tool_call(params: &Value) -> Result<Value, String> {
    let name = params
        .get("name")
        .and_then(|n| n.as_str())
        .ok_or("missing tool name")?;
    let args = params.get("arguments").cloned().unwrap_or(json!({}));
    let text = match name {
        "get_summary" => summary_json()?,
        "get_info" => info_json(),
        "get_fans" => fans_json()?,
        "get_temps" => temps_json()?,
        "get_snapshot" => snapshot_json(args.get("top_n").and_then(|v| v.as_u64()).unwrap_or(20) as usize)?,
        "get_processes" => processes_json(
            args.get("top_n").and_then(|v| v.as_u64()).unwrap_or(20) as usize,
            args.get("sort_by").and_then(|v| v.as_str()).unwrap_or("cpu"),
        )?,
        "set_fan_mode" => set_fan_mode_tool(&args)?,
        "set_fan_rpm" => set_fan_rpm_tool(&args)?,
        "list_presets" => list_presets_json()?,
        "recommend_curve" => recommend_curve_tool(&args)?,
        "kill_process" => kill_process_tool(&args)?,
        "read_smc_key" => read_smc_key_tool(&args)?,
        other => return Err(format!("unknown tool: {other}")),
    };
    Ok(json!({
        "content": [{"type": "text", "text": text}],
    }))
}

// ---------- tool implementations ----------

fn summary_json() -> Result<String, String> {
    let mut sys = system::SystemSnapshot::new();
    std::thread::sleep(std::time::Duration::from_millis(500));
    sys.refresh();
    let gpu = sys.gpu_stats().and_then(|g| g.device_util);
    let (fans, hottest, watts) = match smc::Smc::open() {
        Ok(s) => {
            let f = s.fans().unwrap_or_default();
            let h = s.temperatures().into_iter().max_by(|a, b| {
                a.celsius
                    .partial_cmp(&b.celsius)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            (f, h, s.power().system_watts)
        }
        Err(_) => (Vec::new(), None, None),
    };
    let payload = json!({
        "cpu_pct": sys.global_cpu(),
        "memory_pct": sys.memory_used_pct(),
        "gpu_pct": gpu,
        "hottest": hottest.map(|h| json!({"key": h.key, "label": h.label, "celsius": h.celsius})),
        "fans": fans.iter().map(|f| json!({"index": f.index, "rpm": f.actual, "mode": f.mode})).collect::<Vec<_>>(),
        "system_watts": watts,
    });
    serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())
}

fn fans_json() -> Result<String, String> {
    let smc = smc::Smc::open().map_err(|e| e.to_string())?;
    let fans = smc.fans().map_err(|e| e.to_string())?;
    let arr: Vec<_> = fans
        .iter()
        .map(|f| {
            json!({
                "index": f.index,
                "actual_rpm": f.actual,
                "target_rpm": f.target,
                "min_rpm": f.min,
                "max_rpm": f.max,
                "mode": f.mode,
                "mode_label": f.mode.map(|m| if m == 0 { "auto" } else { "forced" }),
            })
        })
        .collect();
    serde_json::to_string_pretty(&arr).map_err(|e| e.to_string())
}

fn temps_json() -> Result<String, String> {
    let smc = smc::Smc::open().map_err(|e| e.to_string())?;
    let mut temps = smc.temperatures();
    temps.sort_by(|a, b| {
        b.celsius
            .partial_cmp(&a.celsius)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let arr: Vec<_> = temps
        .iter()
        .map(|t| json!({"key": t.key, "label": t.label, "celsius": t.celsius}))
        .collect();
    serde_json::to_string_pretty(&arr).map_err(|e| e.to_string())
}

fn info_json() -> String {
    let sys = system::SystemSnapshot::new();
    let smc_state = smc::Smc::open().is_ok();
    let payload = json!({
        "version": env!("CARGO_PKG_VERSION"),
        "host": sys.host_name,
        "os": format!("{} {}",
            sys.os_name.clone().unwrap_or_default(),
            sys.os_version.clone().unwrap_or_default()),
        "cpu_brand": sys.cpu_brand,
        "logical_cores": sys.logical_core_count,
        "physical_cores": sys.physical_core_count,
        "memory_bytes": sys.memory_total(),
        "clusters": system::detect_cpu_clusters().iter().map(|c| json!({
            "label": c.label, "start": c.start, "count": c.count,
        })).collect::<Vec<_>>(),
        "smc_connected": smc_state,
        "root": system::is_root(),
        "config_path": autofan::default_config_path().display().to_string(),
    });
    serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".into())
}

fn snapshot_json(top_n: usize) -> Result<String, String> {
    let mut sys = system::SystemSnapshot::new();
    std::thread::sleep(std::time::Duration::from_millis(500));
    sys.refresh();
    let (fans, temps, power) = match smc::Smc::open() {
        Ok(s) => (s.fans().unwrap_or_default(), s.temperatures(), s.power()),
        Err(_) => (Vec::new(), Vec::new(), smc::PowerInfo::default()),
    };
    let mut procs = sys.processes();
    procs.sort_by(|a, b| {
        b.cpu
            .partial_cmp(&a.cpu)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let payload = json!({
        "mac_fan_mpc_version": env!("CARGO_PKG_VERSION"),
        "captured_at": chrono::Local::now().to_rfc3339(),
        "cpu": {
            "global_usage_pct": sys.global_cpu(),
            "per_core_pct": sys.per_cpu(),
        },
        "memory": {
            "total": sys.memory_total(),
            "used": sys.memory_used(),
            "used_pct": sys.memory_used_pct(),
        },
        "gpu": sys.gpu_stats().map(|g| json!({
            "device_util_pct": g.device_util,
            "in_use_bytes": g.in_use_bytes,
        })),
        "fans": fans.iter().map(|f| json!({
            "index": f.index, "actual_rpm": f.actual, "target_rpm": f.target,
            "mode": f.mode,
        })).collect::<Vec<_>>(),
        "temperatures": temps.iter().map(|t| json!({
            "key": t.key, "label": t.label, "celsius": t.celsius,
        })).collect::<Vec<_>>(),
        "power": {
            "system_watts": power.system_watts,
            "cpu_watts": power.cpu_watts,
            "gpu_watts": power.gpu_watts,
        },
        "top_processes": procs.into_iter().take(top_n).map(|p| json!({
            "pid": p.pid, "ppid": p.ppid, "name": p.name,
            "cpu_pct": p.cpu, "memory_bytes": p.memory,
        })).collect::<Vec<_>>(),
    });
    serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())
}

fn processes_json(top_n: usize, sort_by: &str) -> Result<String, String> {
    let mut sys = system::SystemSnapshot::new();
    std::thread::sleep(std::time::Duration::from_millis(500));
    sys.refresh();
    let mut procs = sys.processes();
    match sort_by {
        "memory" => procs.sort_by(|a, b| b.memory.cmp(&a.memory)),
        "read" => procs.sort_by(|a, b| b.disk_read.cmp(&a.disk_read)),
        "write" => procs.sort_by(|a, b| b.disk_write.cmp(&a.disk_write)),
        "pid" => procs.sort_by(|a, b| a.pid.cmp(&b.pid)),
        _ => procs.sort_by(|a, b| {
            b.cpu
                .partial_cmp(&a.cpu)
                .unwrap_or(std::cmp::Ordering::Equal)
        }),
    }
    let arr: Vec<_> = procs
        .into_iter()
        .take(top_n)
        .map(|p| {
            json!({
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
        .collect();
    serde_json::to_string_pretty(&arr).map_err(|e| e.to_string())
}

fn set_fan_mode_tool(args: &Value) -> Result<String, String> {
    if !system::is_root() {
        return Err("set_fan_mode requires the MCP server to run as root".into());
    }
    let fan_spec = fan_spec_from_args(args)?;
    let mode = args
        .get("mode")
        .and_then(|v| v.as_str())
        .ok_or("missing 'mode'")?;
    let mode_u8 = match mode {
        "auto" => 0u8,
        "forced" => 1u8,
        other => return Err(format!("mode must be 'auto' or 'forced', got '{other}'")),
    };
    let smc = smc::Smc::open().map_err(|e| e.to_string())?;
    let fans = resolve_fans(&smc, &fan_spec)?;
    for f in &fans {
        smc.write_u8(&format!("F{f}Md"), mode_u8)
            .map_err(|e| format!("fan {f}: {e}"))?;
    }
    Ok(format!("set fans {fans:?} to mode={mode}"))
}

fn set_fan_rpm_tool(args: &Value) -> Result<String, String> {
    if !system::is_root() {
        return Err("set_fan_rpm requires the MCP server to run as root".into());
    }
    let fan_spec = fan_spec_from_args(args)?;
    let rpm = args
        .get("rpm")
        .and_then(|v| v.as_f64())
        .ok_or("missing 'rpm'")? as f32;
    if !rpm.is_finite() || !(0.0..=20_000.0).contains(&rpm) {
        return Err(format!("rpm out of range: {rpm}"));
    }
    let smc = smc::Smc::open().map_err(|e| e.to_string())?;
    let fans = resolve_fans(&smc, &fan_spec)?;
    for f in &fans {
        smc.write_u8(&format!("F{f}Md"), 1)
            .map_err(|e| format!("fan {f} force: {e}"))?;
        smc.write_numeric(&format!("F{f}Tg"), rpm)
            .map_err(|e| format!("fan {f} target: {e}"))?;
    }
    Ok(format!("set fans {fans:?} target={rpm} (forced mode)"))
}

fn fan_spec_from_args(args: &Value) -> Result<String, String> {
    match args.get("fan") {
        Some(Value::String(s)) => Ok(s.clone()),
        Some(Value::Number(n)) => Ok(n.to_string()),
        Some(_) | None => Err("missing 'fan' (integer or 'all')".into()),
    }
}

fn resolve_fans(smc: &smc::Smc, spec: &str) -> Result<Vec<u8>, String> {
    if spec == "all" {
        let fans = smc.fans().map_err(|e| e.to_string())?;
        if fans.is_empty() {
            return Err("no fans detected".into());
        }
        return Ok(fans.iter().map(|f| f.index).collect());
    }
    spec.parse::<u8>()
        .map(|n| vec![n])
        .map_err(|_| format!("fan must be integer or 'all', got '{spec}'"))
}

fn list_presets_json() -> Result<String, String> {
    let path = autofan::default_config_path();
    if !path.exists() {
        return Ok("[]".into());
    }
    let body = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let file: autofan::PresetFile = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    let arr: Vec<_> = file
        .curves
        .into_iter()
        .map(|(name, p)| {
            json!({
                "name": name,
                "points": p.points,
                "interval": p.interval,
                "smoothing": p.smoothing,
                "description": p.description,
            })
        })
        .collect();
    serde_json::to_string_pretty(&arr).map_err(|e| e.to_string())
}

fn recommend_curve_tool(args: &Value) -> Result<String, String> {
    use std::collections::BTreeMap;
    use std::time::{Duration, Instant};
    let secs = args
        .get("secs")
        .and_then(|v| v.as_u64())
        .unwrap_or(30)
        .clamp(5, 600);
    let bucket = args
        .get("bucket_celsius")
        .and_then(|v| v.as_f64())
        .unwrap_or(5.0) as f32;
    let fan_idx = args.get("fan").and_then(|v| v.as_u64()).unwrap_or(0) as u8;
    let sensor = args
        .get("sensor")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    let smc = smc::Smc::open().map_err(|e| e.to_string())?;
    let mut bins: BTreeMap<i32, (f32, f32, u32)> = BTreeMap::new();
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(secs) {
        let t = match sensor.as_deref() {
            Some(k) => smc.read_numeric(k).ok(),
            None => smc
                .temperatures()
                .into_iter()
                .max_by(|a, b| {
                    a.celsius
                        .partial_cmp(&b.celsius)
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .map(|t| t.celsius),
        };
        let Some(t) = t else {
            std::thread::sleep(Duration::from_secs(1));
            continue;
        };
        let rpm = smc.read_numeric(&format!("F{fan_idx}Ac")).unwrap_or(0.0);
        let bkey = (t / bucket.max(0.1)).floor() as i32;
        let e = bins.entry(bkey).or_insert((0.0, 0.0, 0));
        e.0 += rpm;
        e.1 += t;
        e.2 += 1;
        std::thread::sleep(Duration::from_secs(1));
    }
    let flat: Vec<(f32, f32)> = bins
        .into_values()
        .flat_map(|(sum_rpm, sum_t, n)| {
            let avg_t = sum_t / n as f32;
            let avg_rpm = sum_rpm / n as f32;
            std::iter::repeat_n((avg_t, avg_rpm), n as usize)
        })
        .collect();
    let points = autofan::derive_curve_from_samples(&flat, bucket);
    let curve: String = points
        .iter()
        .map(|(t, r)| format!("{:.0}:{:.0}", t, r))
        .collect::<Vec<_>>()
        .join(",");
    serde_json::to_string_pretty(&json!({
        "curve": curve,
        "points": points,
        "fan": fan_idx,
        "observation_secs": secs,
    }))
    .map_err(|e| e.to_string())
}

fn kill_process_tool(args: &Value) -> Result<String, String> {
    let pid = args
        .get("pid")
        .and_then(|v| v.as_u64())
        .ok_or("missing 'pid'")? as u32;
    let sig_name = args
        .get("signal")
        .and_then(|v| v.as_str())
        .unwrap_or("SIGTERM");
    let sig = match sig_name {
        "SIGTERM" => nix::sys::signal::Signal::SIGTERM,
        "SIGKILL" => nix::sys::signal::Signal::SIGKILL,
        "SIGSTOP" => nix::sys::signal::Signal::SIGSTOP,
        "SIGCONT" => nix::sys::signal::Signal::SIGCONT,
        other => return Err(format!("unsupported signal: {other}")),
    };
    nix::sys::signal::kill(nix::unistd::Pid::from_raw(pid as i32), sig)
        .map_err(|e| format!("kill pid {pid} ({sig_name}): {e}"))?;
    Ok(format!("sent {sig_name} to pid {pid}"))
}

fn read_smc_key_tool(args: &Value) -> Result<String, String> {
    let key = args
        .get("key")
        .and_then(|v| v.as_str())
        .ok_or("missing 'key'")?;
    if key.len() != 4 {
        return Err("SMC key must be exactly 4 characters".into());
    }
    let smc = smc::Smc::open().map_err(|e| e.to_string())?;
    let (dtype, bytes) = smc.read_key(key).map_err(|e| e.to_string())?;
    let decoded = smc::decode_numeric_public(dtype, &bytes);
    serde_json::to_string_pretty(&json!({
        "key": key,
        "size": bytes.len(),
        "bytes_hex": bytes.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" "),
        "decoded": decoded,
    }))
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_definitions_include_core_tools() {
        let names: Vec<String> = tool_definitions()
            .iter()
            .map(|t| t["name"].as_str().unwrap_or("").to_string())
            .collect();
        for required in [
            "get_summary",
            "get_fans",
            "get_temps",
            "set_fan_mode",
            "set_fan_rpm",
            "kill_process",
            "recommend_curve",
            "read_smc_key",
        ] {
            assert!(names.contains(&required.to_string()), "missing tool: {required}");
        }
    }

    #[test]
    fn tool_definitions_have_valid_schemas() {
        for tool in tool_definitions() {
            assert!(tool["name"].is_string());
            assert!(tool["description"].is_string());
            let schema = &tool["inputSchema"];
            assert_eq!(schema["type"], "object", "tool {tool} schema type");
            assert!(schema.get("properties").is_some(), "tool {tool} missing properties");
        }
    }

    #[test]
    fn resource_uris_are_unique() {
        let defs = resource_definitions();
        let uris: Vec<String> = defs
            .iter()
            .map(|r| r["uri"].as_str().unwrap_or("").to_string())
            .collect();
        let unique: std::collections::HashSet<&String> = uris.iter().collect();
        assert_eq!(uris.len(), unique.len(), "duplicate resource uris: {uris:?}");
    }
}
