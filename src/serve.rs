//! Minimal HTTP server exposing live metrics. Hand-rolled on top of
//! `std::net::TcpListener` so we don't pull in a web framework just to serve
//! three endpoints.
//!
//! Routes:
//!
//! * `GET /health`    → `200 OK\n`
//! * `GET /snapshot`  → the full snapshot JSON (same shape as the `snapshot`
//!   subcommand output, plus `mac_fan_mpc_version` and `captured_at`).
//! * `GET /metrics`   → Prometheus text format.
//!
//! Single-threaded by design — each request blocks the next. Useful for
//! scraping at modest intervals (≥ 5s); not a load-bearing server.

use anyhow::{Context, Result};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::thread::sleep;
use std::time::{Duration, Instant};

use crate::smc;
use crate::system::{self, SystemSnapshot};

pub fn run(bind: &str) -> Result<()> {
    let listener = TcpListener::bind(bind)
        .with_context(|| format!("bind {bind}"))?;
    eprintln!("mac_fan_mpc serve: listening on http://{bind}/");
    eprintln!("  GET /metrics    Prometheus text format");
    eprintln!("  GET /snapshot   full JSON snapshot");
    eprintln!("  GET /health     liveness probe");

    // Keep one SystemSnapshot across requests so CPU% has a real delta.
    let mut sys = SystemSnapshot::new();
    sys.refresh();
    sleep(Duration::from_millis(800));

    for stream in listener.incoming() {
        let Ok(mut stream) = stream else { continue };
        let started = Instant::now();
        let mut reader = BufReader::new(&mut stream);
        let mut request_line = String::new();
        if reader.read_line(&mut request_line).is_err() {
            continue;
        }
        // Drain the rest of the headers so the client doesn't deadlock.
        let mut header = String::new();
        loop {
            header.clear();
            if reader.read_line(&mut header).is_err() || header == "\r\n" || header == "\n"
                || header.is_empty()
            {
                break;
            }
        }
        let path = request_line.split_whitespace().nth(1).unwrap_or("/");
        let (status, content_type, body) = match path {
            "/health" => ("200 OK", "text/plain; charset=utf-8", "ok\n".to_string()),
            "/metrics" => {
                sys.refresh();
                ("200 OK", "text/plain; version=0.0.4", build_metrics(&sys))
            }
            "/snapshot" => {
                sys.refresh();
                (
                    "200 OK",
                    "application/json; charset=utf-8",
                    build_snapshot_json(&sys),
                )
            }
            _ => (
                "404 Not Found",
                "text/plain; charset=utf-8",
                "unknown path. try /metrics, /snapshot, or /health\n".to_string(),
            ),
        };
        let response = format!(
            "HTTP/1.1 {status}\r\nContent-Type: {ct}\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n{body}",
            ct = content_type,
            len = body.len(),
        );
        if let Err(e) = stream.write_all(response.as_bytes()) {
            eprintln!("write failed: {e}");
        }
        let _ = stream.flush();
        eprintln!(
            "{} {} {} {:.1}ms",
            chrono::Local::now().format("%H:%M:%S"),
            path,
            status.split_whitespace().next().unwrap_or("?"),
            started.elapsed().as_secs_f64() * 1000.0,
        );
    }
    Ok(())
}

fn build_metrics(sys: &SystemSnapshot) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    let (smc_state, fans, hottest, watts) = match smc::Smc::open() {
        Ok(s) => {
            let f = s.fans().unwrap_or_default();
            let h = s.temperatures().into_iter().max_by(|a, b| {
                a.celsius
                    .partial_cmp(&b.celsius)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            let w = s.power().system_watts;
            (1u8, f, h, w)
        }
        Err(_) => (0, Vec::new(), None, None),
    };
    let gpu = sys.gpu_stats();

    let _ = writeln!(out, "# HELP mac_fan_smc_connected SMC connection state (1 = up)");
    let _ = writeln!(out, "# TYPE mac_fan_smc_connected gauge");
    let _ = writeln!(out, "mac_fan_smc_connected {smc_state}");
    let _ = writeln!(out, "# HELP mac_fan_cpu_pct Global CPU utilization (percent)");
    let _ = writeln!(out, "# TYPE mac_fan_cpu_pct gauge");
    let _ = writeln!(out, "mac_fan_cpu_pct {:.3}", sys.global_cpu());
    let _ = writeln!(out, "# HELP mac_fan_memory_used_pct Memory used (percent)");
    let _ = writeln!(out, "# TYPE mac_fan_memory_used_pct gauge");
    let _ = writeln!(out, "mac_fan_memory_used_pct {:.3}", sys.memory_used_pct());
    let _ = writeln!(out, "# HELP mac_fan_swap_used_pct Swap used (percent)");
    let _ = writeln!(out, "# TYPE mac_fan_swap_used_pct gauge");
    let _ = writeln!(out, "mac_fan_swap_used_pct {:.3}", sys.swap_used_pct());
    if let Some(g) = &gpu {
        if let Some(d) = g.device_util {
            let _ = writeln!(out, "# HELP mac_fan_gpu_pct GPU device utilization (percent)");
            let _ = writeln!(out, "# TYPE mac_fan_gpu_pct gauge");
            let _ = writeln!(out, "mac_fan_gpu_pct {d:.3}");
        }
        if let Some(b) = g.in_use_bytes {
            let _ = writeln!(out, "# TYPE mac_fan_gpu_memory_bytes gauge");
            let _ = writeln!(out, "mac_fan_gpu_memory_bytes {b}");
        }
    }
    if let Some(h) = &hottest {
        let _ = writeln!(out, "# HELP mac_fan_hottest_celsius Temperature of the hottest sensor");
        let _ = writeln!(out, "# TYPE mac_fan_hottest_celsius gauge");
        let _ = writeln!(
            out,
            "mac_fan_hottest_celsius{{key=\"{}\",label=\"{}\"}} {:.3}",
            escape_label(&h.key),
            escape_label(&h.label),
            h.celsius
        );
    }
    if !fans.is_empty() {
        let _ = writeln!(out, "# HELP mac_fan_rpm Fan actual RPM by index");
        let _ = writeln!(out, "# TYPE mac_fan_rpm gauge");
        for f in &fans {
            if let Some(rpm) = f.actual {
                let _ = writeln!(out, "mac_fan_rpm{{index=\"{}\"}} {rpm:.0}", f.index);
            }
        }
        let _ = writeln!(out, "# HELP mac_fan_mode 0=auto, 1=forced");
        let _ = writeln!(out, "# TYPE mac_fan_mode gauge");
        for f in &fans {
            if let Some(m) = f.mode {
                let _ = writeln!(out, "mac_fan_mode{{index=\"{}\"}} {m}", f.index);
            }
        }
    }
    if let Some(w) = watts {
        let _ = writeln!(out, "# HELP mac_fan_system_watts Total system power draw");
        let _ = writeln!(out, "# TYPE mac_fan_system_watts gauge");
        let _ = writeln!(out, "mac_fan_system_watts {w:.3}");
    }
    if let Some(vm) = system::VmStats::read() {
        let _ = writeln!(out, "# TYPE mac_fan_memory_wired_bytes gauge");
        let _ = writeln!(out, "mac_fan_memory_wired_bytes {}", vm.wired_bytes());
        let _ = writeln!(out, "# TYPE mac_fan_memory_compressed_bytes gauge");
        let _ = writeln!(out, "mac_fan_memory_compressed_bytes {}", vm.compressed_bytes());
    }
    out
}

fn build_snapshot_json(sys: &SystemSnapshot) -> String {
    let (fans, temps, power) = match smc::Smc::open() {
        Ok(s) => (
            s.fans().unwrap_or_default(),
            s.temperatures(),
            s.power(),
        ),
        Err(_) => (Vec::new(), Vec::new(), smc::PowerInfo::default()),
    };
    let payload = serde_json::json!({
        "mac_fan_mpc_version": env!("CARGO_PKG_VERSION"),
        "captured_at": chrono::Local::now().to_rfc3339(),
        "cpu": {
            "global_usage_pct": sys.global_cpu(),
            "per_core_pct": sys.per_cpu(),
            "per_core_mhz": sys.cpu_freqs_mhz(),
        },
        "memory": {
            "total": sys.memory_total(),
            "used": sys.memory_used(),
            "used_pct": sys.memory_used_pct(),
            "swap_total": sys.swap_total(),
            "swap_used": sys.swap_used(),
        },
        "gpu": sys.gpu_stats().map(|g| serde_json::json!({
            "device_util_pct": g.device_util,
            "in_use_bytes": g.in_use_bytes,
        })),
        "fans": fans.iter().map(|f| serde_json::json!({
            "index": f.index,
            "actual_rpm": f.actual,
            "target_rpm": f.target,
            "mode": f.mode,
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
        },
    });
    serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".into())
}

/// Escape a label value for Prometheus exposition format.
fn escape_label(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_label_handles_quotes_and_backslashes() {
        assert_eq!(escape_label(r#"a"b\c"#), r#"a\"b\\c"#);
        assert_eq!(escape_label("plain"), "plain");
        assert_eq!(escape_label("with\nnewline"), "with\\nnewline");
    }
}
