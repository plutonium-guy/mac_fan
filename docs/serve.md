# HTTP Server

`mac_fan_mpc serve` starts a tiny single-threaded HTTP server exposing live
metrics. Hand-rolled on top of `std::net::TcpListener` — no web framework,
no async runtime.

```sh
mac_fan_mpc serve                       # bind to 127.0.0.1:9876
mac_fan_mpc serve --bind 0.0.0.0:9876   # listen on all interfaces
```

Each request blocks the next. Designed for modest scrape intervals (≥ 5 s),
not for load.

## Routes

### `GET /health`

```
HTTP/1.1 200 OK
Content-Type: text/plain

ok
```

Liveness probe. Always returns 200 if the server is up.

### `GET /metrics`

Prometheus exposition format (text/plain version 0.0.4). Series:

| Series | Type | Notes |
|--------|------|-------|
| `mac_fan_smc_connected` | gauge | 1 if AppleSMC user-client opened, else 0 |
| `mac_fan_cpu_pct` | gauge | Global CPU usage % |
| `mac_fan_memory_used_pct` | gauge | Memory used % |
| `mac_fan_swap_used_pct` | gauge | Swap used % |
| `mac_fan_gpu_pct` | gauge | GPU device utilization % (only when IOAccelerator reports it) |
| `mac_fan_gpu_memory_bytes` | gauge | GPU memory in use, bytes |
| `mac_fan_hottest_celsius{key,label}` | gauge | Hottest temperature sensor; labels = SMC key + human label |
| `mac_fan_rpm{index}` | gauge | Per-fan actual RPM |
| `mac_fan_mode{index}` | gauge | 0 = auto, 1 = forced |
| `mac_fan_system_watts` | gauge | Total system power draw |
| `mac_fan_memory_wired_bytes` | gauge | from `vm_stat` |
| `mac_fan_memory_compressed_bytes` | gauge | from `vm_stat` |

Sample:

```sh
$ curl -s http://127.0.0.1:9876/metrics | head -15
# HELP mac_fan_smc_connected SMC connection state (1 = up)
# TYPE mac_fan_smc_connected gauge
mac_fan_smc_connected 1
# HELP mac_fan_cpu_pct Global CPU utilization (percent)
# TYPE mac_fan_cpu_pct gauge
mac_fan_cpu_pct 13.246
# HELP mac_fan_memory_used_pct Memory used (percent)
# TYPE mac_fan_memory_used_pct gauge
mac_fan_memory_used_pct 73.349
mac_fan_hottest_celsius{key="Tg0f",label="GPU cluster"} 65.258
mac_fan_rpm{index="0"} 1604
mac_fan_rpm{index="1"} 1620
mac_fan_system_watts 76.241
```

### `GET /snapshot`

Pretty-printed JSON snapshot (cpu / memory / gpu / fans / temps / power) with
top-level `mac_fan_mpc_version` and `captured_at` for traceability.

### Unknown path

```
HTTP/1.1 404 Not Found
Content-Type: text/plain

unknown path. try /metrics, /snapshot, or /health
```

## Prometheus scrape config

Add to `prometheus.yml`:

```yaml
scrape_configs:
  - job_name: 'mac_fan_mpc'
    scrape_interval: 15s
    static_configs:
      - targets: ['127.0.0.1:9876']
```

If you want a hosted Mac to expose metrics on the LAN, bind to `0.0.0.0` and
firewall the port:

```sh
mac_fan_mpc serve --bind 0.0.0.0:9876
```

> :warning: There is no authentication on the HTTP endpoints. Treat the
> server as a localhost-only debug tool unless you fence the port yourself.

## Grafana dashboard

Useful panels:

* `mac_fan_cpu_pct` — line, 0..100, y-axis %
* `mac_fan_memory_used_pct` — line, 0..100
* `mac_fan_hottest_celsius` — line, y-axis °C, threshold at 85
* `mac_fan_rpm` (with `{{index}}` legend) — line per fan
* `mac_fan_system_watts` — line, y-axis W
* `mac_fan_smc_connected` — singlestat green/red

## Running as a daemon

Wrap the server in a launchd plist (one-off):

```xml
<plist version="1.0">
<dict>
  <key>Label</key><string>com.user.mac_fan_mpc.serve</string>
  <key>ProgramArguments</key>
  <array>
    <string>/usr/local/bin/mac_fan_mpc</string>
    <string>serve</string>
    <string>--bind</string><string>127.0.0.1:9876</string>
  </array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
</dict>
</plist>
```

Save as `~/Library/LaunchAgents/com.user.mac_fan_mpc.serve.plist`, then:

```sh
launchctl bootstrap gui/$UID ~/Library/LaunchAgents/com.user.mac_fan_mpc.serve.plist
```

Reading fan/temp/cpu metrics does **not** require root, so a user-level
LaunchAgent is fine for the HTTP server.

## See also

* [cli.md](cli.md) — equivalent one-shot subcommands (`fans`, `temps`, `snapshot`)
* [mcp.md](mcp.md) — same data over MCP for AI agents
