//! End-to-end CLI smoke tests. These run the compiled binary as a subprocess
//! and check the user-visible behavior rather than internal API.

use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_mac_fan_mpc")
}

#[test]
fn help_exits_zero_and_lists_core_subcommands() {
    let out = Command::new(bin())
        .arg("--help")
        .output()
        .expect("spawn --help");
    assert!(
        out.status.success(),
        "--help should exit 0, got {:?}\n{}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    let s = String::from_utf8_lossy(&out.stdout);
    for expected in [
        "auto-fan",
        "snapshot",
        "snapshot-diff",
        "presets",
        "log",
        "stress",
        "completions",
        "install-daemon",
        "uninstall-daemon",
        "daemon-status",
        "logs",
        "recommend-curve",
        "manpage",
        "keys",
        "info",
        "summary",
        "decode",
        "dump-keys",
        "fans",
        "temps",
        "set-mode",
        "set-rpm",
        "read",
    ] {
        assert!(s.contains(expected), "--help should list `{expected}`:\n{s}");
    }
}

#[test]
fn version_exits_zero() {
    let out = Command::new(bin())
        .arg("--version")
        .output()
        .expect("spawn --version");
    assert!(out.status.success());
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(s.contains("mac_fan_mpc"));
}

#[test]
fn completions_zsh_emits_compdef_header() {
    let out = Command::new(bin())
        .args(["completions", "zsh"])
        .output()
        .expect("spawn completions zsh");
    assert!(out.status.success());
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(s.contains("#compdef mac_fan_mpc"));
    assert!(s.contains("_mac_fan_mpc()"));
}

#[test]
fn completions_bash_includes_function() {
    let out = Command::new(bin())
        .args(["completions", "bash"])
        .output()
        .expect("spawn completions bash");
    assert!(out.status.success());
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(s.contains("_mac_fan_mpc()"));
}

#[test]
fn invalid_curve_string_returns_nonzero_with_message() {
    let out = Command::new(bin())
        .args(["auto-fan", "--curve", "garbage", "--dry-run"])
        .output()
        .expect("spawn auto-fan");
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("curve") || stderr.contains("invalid") || stderr.contains("missing"),
        "expected curve-parse error mention, got: {stderr}"
    );
}

#[test]
fn install_daemon_print_emits_valid_looking_plist() {
    // This test only runs when a real curves.json with `silent` exists, otherwise it skips.
    let home = match std::env::var("HOME") {
        Ok(h) => h,
        Err(_) => return,
    };
    let curves = std::path::Path::new(&home).join(".config/mac_fan_mpc/curves.json");
    if !curves.exists() {
        eprintln!("skipping: no preset config at {}", curves.display());
        return;
    }
    let out = Command::new(bin())
        .args(["install-daemon", "--preset", "silent", "--print"])
        .output()
        .expect("spawn install-daemon");
    if !out.status.success() {
        eprintln!(
            "skipping: preset 'silent' missing or other config issue.\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        return;
    }
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(s.contains("<?xml"));
    assert!(s.contains("<key>Label</key>"));
    assert!(s.contains("auto-fan"));
    assert!(s.contains("<string>silent</string>"));
}

#[test]
fn manpage_outputs_roff() {
    let out = Command::new(bin())
        .arg("manpage")
        .output()
        .expect("spawn manpage");
    assert!(out.status.success());
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(s.starts_with(".ie") || s.contains(".TH mac_fan_mpc"));
    assert!(s.contains(".SH NAME"));
    assert!(s.contains("mac_fan_mpc"));
}

#[test]
fn keys_subcommand_lists_modes() {
    let out = Command::new(bin())
        .arg("keys")
        .output()
        .expect("spawn keys");
    assert!(out.status.success());
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(s.contains("Global"));
    assert!(s.contains("Processes"));
    assert!(s.contains("Fans"));
    assert!(s.contains("Power"));
    assert!(s.contains("Disk/Net"));
}

#[test]
fn info_text_contains_version_and_paths() {
    let out = Command::new(bin())
        .arg("info")
        .output()
        .expect("spawn info");
    assert!(out.status.success());
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(s.contains(&format!("mac_fan_mpc {}", env!("CARGO_PKG_VERSION"))));
    assert!(s.contains("hardware"));
    assert!(s.contains("paths"));
    assert!(s.contains("config"));
}

#[test]
fn info_json_parses_and_has_expected_sections() {
    let out = Command::new(bin())
        .args(["info", "--json"])
        .output()
        .expect("spawn info --json");
    assert!(out.status.success());
    let s = String::from_utf8(out.stdout).expect("utf8");
    let v: serde_json::Value = serde_json::from_str(&s).expect("info --json must be valid JSON");
    assert!(v.get("version").is_some(), "missing version");
    assert!(v.get("hardware").is_some(), "missing hardware");
    assert!(v.get("smc").is_some(), "missing smc");
    assert!(v.get("paths").is_some(), "missing paths");
    assert!(v["paths"]["config"].is_string());
}

#[test]
fn fans_raw_table_starts_with_header() {
    // Skip when SMC isn't usable (e.g. on a non-Mac CI runner).
    let out = Command::new(bin())
        .args(["fans", "--raw"])
        .output()
        .expect("spawn fans --raw");
    if !out.status.success() {
        eprintln!("skipping: fans subcommand failed (no SMC?)");
        return;
    }
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(s.contains("INDEX"));
    assert!(s.contains("RPM"));
    assert!(s.contains("MODE"));
}

#[test]
fn temps_raw_table_starts_with_header() {
    let out = Command::new(bin())
        .args(["temps", "--raw"])
        .output()
        .expect("spawn temps --raw");
    if !out.status.success() {
        eprintln!("skipping: temps subcommand failed (no SMC?)");
        return;
    }
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(s.contains("KEY"));
    assert!(s.contains("LABEL"));
    assert!(s.contains("C"));
}

#[test]
fn set_mode_rejects_garbage_fan_arg() {
    let out = Command::new(bin())
        .args(["set-mode", "garbage", "0"])
        .output()
        .expect("spawn set-mode");
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("fan must be a number") || stderr.contains("invalid fan index"),
        "expected parse-error message, got: {stderr}"
    );
}

#[test]
fn snapshot_diff_computes_known_deltas() {
    // Build two minimal snapshot JSON files and diff them.
    let dir = std::env::temp_dir().join(format!("mfm_diff_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let a_path = dir.join("a.json");
    let b_path = dir.join("b.json");
    let a = serde_json::json!({
        "host": {"uptime_secs": 1000},
        "cpu":  {"global_usage_pct": 10.0},
        "memory": {"used_pct": 50.0, "used": 1000, "swap_used": 0},
        "gpu":  {"device_util_pct": 5, "in_use_bytes": 100},
        "power": {"system_watts": 10.0, "cpu_watts": null, "gpu_watts": null},
        "temperatures": [{"key": "Tp01", "label": "CPU P-core 1", "celsius": 50.0}],
        "fans": [{"index": 0, "actual_rpm": 1000.0}],
    });
    let b = serde_json::json!({
        "host": {"uptime_secs": 1005},
        "cpu":  {"global_usage_pct": 70.0},
        "memory": {"used_pct": 55.0, "used": 2000, "swap_used": 500},
        "gpu":  {"device_util_pct": 60, "in_use_bytes": 800},
        "power": {"system_watts": 30.0, "cpu_watts": null, "gpu_watts": null},
        "temperatures": [{"key": "Tp01", "label": "CPU P-core 1", "celsius": 85.0}],
        "fans": [{"index": 0, "actual_rpm": 3500.0}],
    });
    std::fs::write(&a_path, serde_json::to_string(&a).unwrap()).unwrap();
    std::fs::write(&b_path, serde_json::to_string(&b).unwrap()).unwrap();
    let out = Command::new(bin())
        .args([
            "snapshot-diff",
            a_path.to_str().unwrap(),
            b_path.to_str().unwrap(),
        ])
        .output()
        .expect("spawn snapshot-diff");
    assert!(out.status.success(), "should exit 0");
    let s = String::from_utf8_lossy(&out.stdout);
    // Known deltas: uptime +5, cpu +60, mem_used +1000, swap +500, gpu +55,
    // gpu_mem_in_use +700, sys_watts +20, hottest +35, fan0_rpm +2500.
    assert!(s.contains("Δ +5.000"), "uptime delta missing in:\n{s}");
    assert!(s.contains("+60.000"), "cpu delta missing in:\n{s}");
    assert!(s.contains("+20.000"), "watts delta missing in:\n{s}");
    assert!(s.contains("+35.00"), "hottest delta missing in:\n{s}");
    assert!(s.contains("+2500"), "fan delta missing in:\n{s}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn decode_subcommand_works_offline_for_common_types() {
    // flt: 1f ab 7a 44 → 1002.6738
    let out = Command::new(bin())
        .args(["decode", "flt", "1f ab 7a 44"])
        .output()
        .expect("spawn decode flt");
    assert!(out.status.success());
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(s.contains("decoded:"), "missing decoded line in:\n{s}");
    assert!(s.contains("1002.67"), "wrong flt value in:\n{s}");

    // fpe2: 07 d0 → 500.0
    let out = Command::new(bin())
        .args(["decode", "fpe2", "07d0"])
        .output()
        .expect("spawn decode fpe2");
    assert!(out.status.success());
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(s.contains("500"), "wrong fpe2 value in:\n{s}");

    // ui8: 2a → 42
    let out = Command::new(bin())
        .args(["decode", "ui8", "2a"])
        .output()
        .expect("spawn decode ui8");
    assert!(out.status.success());
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(s.contains("42"), "wrong ui8 value in:\n{s}");
}

#[test]
fn decode_subcommand_errors_on_bad_input() {
    let out = Command::new(bin())
        .args(["decode", "flt", "odd"])
        .output()
        .expect("spawn decode bad-hex");
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("even number") || stderr.contains("invalid hex"),
        "expected hex parse error, got: {stderr}"
    );

    let out = Command::new(bin())
        .args(["decode", "flt", "1f ab"])
        .output()
        .expect("spawn decode wrong-length");
    assert!(!out.status.success(), "flt needs 4 bytes; 2 should fail");
}

#[test]
fn summary_kv_emits_expected_fields() {
    let out = Command::new(bin())
        .args(["summary", "--kv"])
        .output()
        .expect("spawn summary --kv");
    assert!(out.status.success(), "summary --kv should exit 0");
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(s.contains("cpu="), "missing cpu= in:\n{s}");
    assert!(s.contains("ram="), "missing ram= in:\n{s}");
    // Each k=v pair should be parseable as a number on its own.
    for token in s.split_whitespace() {
        let (k, v) = token
            .split_once('=')
            .unwrap_or_else(|| panic!("malformed kv token '{token}' in:\n{s}"));
        assert!(!k.is_empty());
        // Some values (e.g. "n/a") aren't numeric — accept those.
        if v != "n/a" {
            assert!(
                v.parse::<f64>().is_ok(),
                "value of '{k}' should be a number, got '{v}'"
            );
        }
    }
}

#[test]
fn presets_json_parses_and_has_path_field() {
    // Use a sandboxed config so we don't depend on the user's real presets.
    let dir = std::env::temp_dir().join(format!("mfm_presets_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let cfg = dir.join("curves.json");
    let body = serde_json::json!({
        "curves": {
            "quiet": {
                "points": [[40.0, 1000.0], [70.0, 2500.0]],
                "interval": 2,
                "smoothing": 0.5,
                "description": "test preset"
            }
        }
    });
    std::fs::write(&cfg, serde_json::to_string(&body).unwrap()).unwrap();
    let out = Command::new(bin())
        .args(["presets", "--json", "--config", cfg.to_str().unwrap()])
        .output()
        .expect("spawn presets --json");
    assert!(out.status.success());
    let s = String::from_utf8(out.stdout).expect("utf8");
    let v: serde_json::Value = serde_json::from_str(&s).expect("must be valid JSON");
    assert!(v["path"].as_str().unwrap().contains("curves.json"));
    let presets = v["presets"].as_array().expect("presets is array");
    assert_eq!(presets.len(), 1);
    assert_eq!(presets[0]["name"], "quiet");
    assert_eq!(presets[0]["interval"], 2);
    assert_eq!(presets[0]["description"], "test preset");
    let points = presets[0]["points"].as_array().unwrap();
    assert_eq!(points.len(), 2);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn snapshot_includes_version_and_timestamp() {
    let out = Command::new(bin())
        .args(["snapshot"])
        .output()
        .expect("spawn snapshot");
    assert!(out.status.success(), "snapshot should exit 0");
    let s = String::from_utf8(out.stdout).expect("utf8");
    let v: serde_json::Value = serde_json::from_str(&s).expect("snapshot must be valid JSON");
    assert_eq!(
        v["mac_fan_mpc_version"].as_str(),
        Some(env!("CARGO_PKG_VERSION"))
    );
    let ts = v["captured_at"].as_str().expect("captured_at missing");
    // RFC3339-ish: must include a digit, a 'T', and a colon.
    assert!(ts.contains('T') && ts.contains(':'), "bad timestamp '{ts}'");
}

#[test]
fn info_text_and_json_agree_on_version() {
    let text = Command::new(bin())
        .arg("info")
        .output()
        .expect("spawn info");
    let json = Command::new(bin())
        .args(["info", "--json"])
        .output()
        .expect("spawn info --json");
    assert!(text.status.success() && json.status.success());
    let t = String::from_utf8_lossy(&text.stdout);
    let j: serde_json::Value =
        serde_json::from_slice(&json.stdout).expect("info --json must be valid JSON");
    let json_version = j["version"].as_str().expect("missing version field");
    assert!(
        t.contains(&format!("mac_fan_mpc {json_version}")),
        "text output should contain `mac_fan_mpc {json_version}`, got:\n{t}"
    );
}

#[test]
fn serve_responds_on_health_metrics_and_snapshot() {
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::time::Duration;

    // Pick an ephemeral port to avoid conflicting with anything else.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener); // free the port for the binary to bind
    let bind = format!("127.0.0.1:{port}");

    let mut child = Command::new(bin())
        .args(["serve", "--bind", &bind])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("spawn serve");

    // Wait up to 5s for the server to become reachable.
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let mut up = false;
    while std::time::Instant::now() < deadline {
        if TcpStream::connect(&bind).is_ok() {
            up = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(up, "serve subprocess never started listening on {bind}");

    // Helper: open a fresh TCP connection, send a GET, read until EOF.
    fn fetch(addr: &str, path: &str) -> String {
        let mut s = TcpStream::connect(addr).expect("connect");
        s.set_read_timeout(Some(Duration::from_secs(2))).ok();
        s.write_all(format!("GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").as_bytes())
            .expect("write");
        let mut buf = String::new();
        s.read_to_string(&mut buf).ok();
        buf
    }

    let health = fetch(&bind, "/health");
    assert!(health.contains("200 OK"), "health response: {health}");
    assert!(health.ends_with("ok\n"), "health body should end in ok\\n: {health}");

    let metrics = fetch(&bind, "/metrics");
    assert!(metrics.contains("200 OK"));
    assert!(metrics.contains("mac_fan_cpu_pct"));
    assert!(metrics.contains("mac_fan_memory_used_pct"));

    let snapshot = fetch(&bind, "/snapshot");
    assert!(snapshot.contains("200 OK"));
    assert!(snapshot.contains("captured_at"));

    let missing = fetch(&bind, "/nope");
    assert!(missing.contains("404 Not Found"));

    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn mcp_initialize_and_tools_list() {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let mut child = Command::new(bin())
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn mcp");

    // Send three requests: initialize, initialized notification, tools/list.
    let stdin = child.stdin.as_mut().expect("stdin");
    writeln!(
        stdin,
        r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"protocolVersion":"2024-11-05","clientInfo":{{"name":"test"}}}}}}"#
    ).unwrap();
    writeln!(stdin, r#"{{"jsonrpc":"2.0","method":"notifications/initialized"}}"#).unwrap();
    writeln!(stdin, r#"{{"jsonrpc":"2.0","id":2,"method":"tools/list"}}"#).unwrap();
    drop(child.stdin.take()); // close stdin so server exits

    let out = child.wait_with_output().expect("wait");
    assert!(out.status.success());
    let body = String::from_utf8_lossy(&out.stdout);
    let mut lines = body.lines();

    // initialize response
    let init_line = lines.next().expect("initialize response");
    let init: serde_json::Value = serde_json::from_str(init_line).expect("init JSON");
    assert_eq!(init["id"], 1);
    assert_eq!(init["result"]["protocolVersion"], "2024-11-05");
    assert_eq!(init["result"]["serverInfo"]["name"], "mac_fan_mpc");
    assert!(init["result"]["capabilities"]["tools"].is_object());

    // tools/list response — initialized notification gets no reply.
    let tools_line = lines.next().expect("tools/list response");
    let tools: serde_json::Value = serde_json::from_str(tools_line).expect("tools JSON");
    assert_eq!(tools["id"], 2);
    let arr = tools["result"]["tools"].as_array().expect("tools array");
    let names: Vec<&str> = arr
        .iter()
        .map(|t| t["name"].as_str().unwrap_or(""))
        .collect();
    for required in [
        "get_summary",
        "get_fans",
        "get_temps",
        "set_fan_mode",
        "kill_process",
    ] {
        assert!(names.contains(&required), "tool '{required}' missing");
    }
}

#[test]
fn mcp_unknown_method_returns_error() {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let mut child = Command::new(bin())
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn mcp");
    let stdin = child.stdin.as_mut().unwrap();
    writeln!(stdin, r#"{{"jsonrpc":"2.0","id":1,"method":"does/not/exist"}}"#).unwrap();
    drop(child.stdin.take());

    let out = child.wait_with_output().expect("wait");
    let body = String::from_utf8_lossy(&out.stdout);
    let v: serde_json::Value = serde_json::from_str(body.lines().next().unwrap()).unwrap();
    assert_eq!(v["id"], 1);
    assert!(v["error"].is_object(), "expected error envelope: {body}");
    assert_eq!(v["error"]["code"], -32601);
}

#[test]
fn snapshot_diff_handles_missing_file_gracefully() {
    let out = Command::new(bin())
        .args(["snapshot-diff", "/nonexistent_a.json", "/nonexistent_b.json"])
        .output()
        .expect("spawn snapshot-diff");
    assert!(!out.status.success(), "should fail on missing files");
}
