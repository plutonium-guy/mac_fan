# CLI Reference

Every `mac_fan_mpc` subcommand. Global flags (`--refresh-ms`, `--alert-temp`,
`--alert-cpu`, `--keep-awake`, `--no-notify`) apply when launching the TUI
without a subcommand; see [tui.md](tui.md) for those.

Exit codes: `0` success, non-zero on parse error, missing dependency
(`smartctl`, `lsof`), SMC failure, or root-required write without sudo.

## Read-only inspection

### `info [--json] [--watch N]`
One-screen capability + configuration inventory: host, OS, CPU brand and
cluster split, RAM total, battery health %, SMC connection state + key count,
fan list with max RPM + mode, temperature sensor count, root state,
config/state/snapshots paths.

`--watch N` reprints every N seconds with ANSI clear; Ctrl-C exits.

```sh
mac_fan_mpc info
mac_fan_mpc info --json | jq '.smc.fans | length'
```

### `summary [--kv] [--watch N]`
Single-line metrics for tmux status / i3-blocks / shell prompts.

```
CPU 14%  RAM 72%  GPU 98%  P 22% E 4%  65.9°C  F0 1752rpm  F1 1763rpm  76.2W
cpu=13.8 ram=63.8 gpu=9 cpu_performance=18.1 cpu_efficiency=5.1 hot=45.2 fan0=996 fan1=987 watts=13.6
```

### `snapshot [--out PATH]`
Full structured JSON: host, per-core CPU%, memory + vm_stat + pressure level,
GPU, fans, temperatures, power, cpu_clusters, battery (incl. health), top-50
processes. Top-level `mac_fan_mpc_version` and `captured_at` for traceability.

```sh
mac_fan_mpc snapshot | jq '.power.system_watts'
mac_fan_mpc snapshot --out /var/log/mfm/$(date +%FT%H%M).json
```

### `snapshot-diff BEFORE AFTER`
Print per-metric `before → after, Δ` lines between two snapshot JSON files.
Covers uptime, CPU%, memory, swap, GPU util/memory, system/CPU/GPU watts,
hottest sensor, per-fan RPM.

```sh
mac_fan_mpc snapshot --out a.json
sleep 300
mac_fan_mpc snapshot --out b.json
mac_fan_mpc snapshot-diff a.json b.json
```

### `fans [--raw]`
Fan info as JSON (default) or column-aligned text table.

### `temps [--raw]`
Temperature sensors as JSON or text, sorted hottest first.

### `dump-keys [--prefix STR] [--type STR]`
Every SMC key with type and size. Filter narrows the dump.

```sh
mac_fan_mpc dump-keys --prefix T --type flt | wc -l   # how many float-typed temperature keys
mac_fan_mpc dump-keys --prefix F                       # all fan keys
```

### `read KEY [--json]`
Single SMC key: raw bytes + type-aware decode.

```sh
mac_fan_mpc read PSTR        # text: type=flt, size=4, as flt=13.4
mac_fan_mpc read F0Ac --json # {"key":"F0Ac","type":"flt","decoded":{...}}
```

### `decode TYPE HEX`
Offline byte-string decoder. No SMC contact. Type may omit trailing space
(`flt` or `flt `). Hex may include spaces.

```sh
mac_fan_mpc decode flt "1f ab 7a 44"   # 1002.673
mac_fan_mpc decode fpe2 "07d0"          # 500
```

### `keys`
Print every TUI keyboard shortcut grouped by tab. Pipe-friendly.

```sh
mac_fan_mpc keys | grep renice
```

## Fan management (writes need root)

### `set-mode FAN MODE`
`FAN` = integer (`0`), comma list (`0,1`), or `all`.
`MODE` = `auto`/`0` or `forced`/`1`.

```sh
sudo mac_fan_mpc set-mode all auto       # release to firmware
sudo mac_fan_mpc set-mode 0,1 forced     # take manual control
```

### `set-rpm FAN RPM`
Switch fan(s) into forced mode and set target RPM. Clamped 0..20000.

```sh
sudo mac_fan_mpc set-rpm 0 2500
sudo mac_fan_mpc set-rpm all 3500
```

### `auto-fan ...`
Foreground daemon driving fans from a temperature curve. Restores auto mode
on Ctrl-C / SIGTERM. Hot-reloads `curves.json` when `--preset` is used.

| Flag | Purpose |
|------|---------|
| `--curve "40:1000,60:2000,80:3500"` | Inline piecewise-linear curve |
| `--preset NAME` | Load curve from `~/.config/mac_fan_mpc/curves.json` |
| `--config PATH` | Override default config file path |
| `--sensor KEY` | Drive curve from a specific SMC key (e.g. `Tp01`) |
| `--sensors K1,K2,...` | Drive from `max(...)` of these keys |
| `--fan N` | Restrict to one fan (default: all detected) |
| `--interval N` | Loop interval seconds (default 2) |
| `--smoothing F` | 0.05–1.0, higher = faster response |
| `--dry-run` | Print decisions, don't write SMC |
| `--quiet` | Suppress per-tick log lines (banner + reloads still print) |

```sh
sudo mac_fan_mpc auto-fan --preset aggressive
sudo mac_fan_mpc auto-fan --sensors Tp01,Tg0f --curve "45:1100,60:1800,75:2800,85:3500"
mac_fan_mpc auto-fan --preset silent --dry-run        # safe to experiment
```

See [fan-curves.md](fan-curves.md) for the preset workflow.

### `presets [--config PATH] [--json]`
List saved presets with their points / interval / smoothing.

### `recommend-curve [--secs N] [--bucket-celsius N] [--fan N] [--sensor KEY] [--save-as NAME] [--force]`
Observe SMC for N seconds, bucket fan RPM by temperature, print a monotonic
curve string approximating firmware behaviour. With `--save-as`, writes to
`curves.json` as a named preset; refuses to overwrite without `--force`.

```sh
mac_fan_mpc recommend-curve --secs 300 --save-as observed
sudo mac_fan_mpc auto-fan --preset observed
```

### `stress [--secs N] [--threads N]`
Burn every CPU core with trig + sqrt loops. Useful for validating a curve
under sustained load.

```sh
mac_fan_mpc stress --secs 60
```

## Streaming / logging

### `log [--interval N] [--count N] [--json] [--out PATH]`
Stream samples to stdout (CSV by default) or to a file.

```sh
mac_fan_mpc log --interval 5 --out thermals.csv
mac_fan_mpc log --interval 1 --count 60 --json
```

CSV columns: `timestamp,cpu_pct,mem_pct,swap_pct,gpu_pct,sys_watts,
max_temp_c,max_temp_key,fan0_rpm,fan1_rpm,fan2_rpm,fan3_rpm`.

## launchd integration

| Subcommand | Purpose |
|------------|---------|
| `install-daemon --preset NAME [--system] [--label L] [--print]` | Write `~/Library/LaunchAgents/` (user) or `/Library/LaunchDaemons/` (system) plist. `--print` emits to stdout instead of writing. |
| `uninstall-daemon [--system] [--label L]` | Remove the plist |
| `daemon-status [--system] [--label L]` | Wrap `launchctl print`; show plist install state, target name, load state, and bootstrap command if not loaded |
| `logs [--system] [--lines N] [--no-follow]` | `tail -F` the daemon's stdout/stderr log files |

Workflow:

```sh
sudo mac_fan_mpc install-daemon --preset aggressive --system
# prints the launchctl bootstrap command — copy/paste it
sudo launchctl bootstrap system /Library/LaunchDaemons/com.user.mac_fan_mpc.autofan.plist
mac_fan_mpc daemon-status --system
mac_fan_mpc logs --system
```

## HTTP server

### `serve [--bind ADDR]`
Tiny single-threaded HTTP server. Default `127.0.0.1:9876`. Routes:
`/health`, `/metrics` (Prometheus text format), `/snapshot` (JSON).

See [serve.md](serve.md) for details + scrape config.

## MCP server

### `mcp`
Speaks JSON-RPC 2.0 line-delimited over stdio. 12 tools, 4 resources. See
[mcp.md](mcp.md) for full setup with Claude Desktop / Claude Code.

## Disk health

### `smart [--device DEV] [--all]`
Wrap `smartctl -H -i -A` (or `-x -A` with `--all`). Needs
`brew install smartmontools`.

```sh
mac_fan_mpc smart                       # /dev/disk0 health summary
mac_fan_mpc smart --device disk2 --all  # full SMART report
```

## Distribution helpers

| Subcommand | Purpose |
|------------|---------|
| `completions <shell> [--install]` | Print or install shell completion script. Supports bash, zsh, fish, elvish, powershell. |
| `manpage [--install]` | Generate roff man page; `--install` writes to `~/share/man/man1/` |

```sh
mac_fan_mpc completions zsh --install
mac_fan_mpc manpage --install
man mac_fan_mpc
```
