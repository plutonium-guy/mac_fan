# TUI Reference

Launch with `mac_fan_mpc` (read-only) or `sudo mac_fan_mpc` (fan writes
enabled). Eight tabs, all live.

## Launch flags

| Flag | Effect |
|------|--------|
| `--refresh-ms N` | Polling interval (default 1000) |
| `--alert-temp C` | Hottest-sensor threshold for red banner + notification (default 85) |
| `--alert-cpu PCT` | Global CPU% threshold for red banner + notification (default 90) |
| `--keep-awake` | Spawn `caffeinate -di -w PID` so the Mac stays awake while the TUI is open |
| `--no-notify` | Suppress native macOS notifications (banner still appears) |

Notifications cooldown 60 s between fires.

## Tabs

| # | Tab | Highlights |
|---|-----|-----------|
| 1 | Overview | Host summary, alert banner when crossed, CPU+RAM gauges, top fan/temp summary |
| 2 | Fans | Per-fan RPM table + history sparklines, non-root warning banner, RPM input modal |
| 3 | CPU | Global gauge, GPU block, P-cluster + E-cluster split, per-core gauges + mini sparklines, CPU/GPU/cluster history chart |
| 4 | Memory | RAM + swap gauges, stacked breakdown bar, wired/compressed bytes, paging rates, pressure level, memory-history sparkline |
| 5 | Disk/Net | Per-mount usage + IO sparkline, per-interface bandwidth + sparkline, `N` opens lsof connections overlay |
| 6 | Processes | Sortable, filterable, tree/flat, pinning ★, info overlay, kill/stop/cont/renice with confirmation, CSV export |
| 7 | Temps | All sensors sorted hottest first + hottest-sensor history chart |
| 8 | Power | System / CPU / GPU watts overlay, GPU-memory session peak, battery health % when present |

## Keybindings

Run `mac_fan_mpc keys` to get a copy you can grep.

### Global

| Key | Action |
|-----|--------|
| `q`, `Ctrl-C` | Quit |
| `Tab` / `Shift-Tab` | Next / previous tab |
| `1` – `8` | Jump directly to a tab |
| `p` | Pause / resume polling |
| `r` | Force refresh |
| `e` | Export snapshot JSON to `~/.config/mac_fan_mpc/snapshots/` |
| `?`, `F1` | Help overlay |
| Mouse click on tab bar | Switch tab |
| Mouse click on process / fan row | Select that row |
| Mouse scroll wheel | Scroll the Processes list |

### Processes tab

| Key | Action |
|-----|--------|
| `↑` / `↓`, `PgUp` / `PgDn` | Move selection (tracks the PID, not the index, so the cursor follows a process as its sort position changes) |
| `Home` / `End` | Top / bottom |
| `s` | Cycle sort column (CPU / MEM / PID / NAME / READ/s / WRITE/s) |
| `t` | Toggle tree / flat view |
| `/` | Filter by name / cmd / pid; `Enter` commits, `Esc` cancels |
| `k` | `SIGTERM` selected (confirms) |
| `K` | `SIGKILL` selected (confirms) |
| `z` | `SIGSTOP` (pause) selected (confirms) |
| `c` | `SIGCONT` (resume) selected (confirms) |
| `n` | Renice (-20..=20 input dialog) |
| `i` | Info overlay: cmdline + scrollable `lsof -p PID`. `/` filters inside |
| `Space` | Pin / unpin selected (★ marker, sticks to top, persisted across restarts) |
| `E` | Export current filtered+sorted list to CSV |
| `y` / `Enter` | Confirm pending action |
| `n` / `Esc` | Cancel pending action |

### Fans tab

| Key | Action |
|-----|--------|
| `↑` / `↓` | Select fan |
| `a` | Switch to **auto** mode |
| `f` | Switch to **forced** mode |
| `+` / `-` | Target ±100 RPM |
| `[` / `]` | Target ±500 RPM |
| `m` / `n` | Target = max / min |
| `s` | Prompt for exact target RPM (clamped to fan min/max) |
| `C` | Capture current `(hottest temp, fan rpm)` into a `live` preset in `curves.json` |

### Disk/Net tab

| Key | Action |
|-----|--------|
| `N` | Open network-connections overlay (`lsof -iTCP -iUDP -P -nP +c 0`) |

### Power tab

| Key | Action |
|-----|--------|
| `R` | Reset GPU-memory session peak watermark |

## Persistence

Saved to `~/.config/mac_fan_mpc/state.json` on clean exit:

* Last active tab
* Process sort column
* Process filter string
* Alert thresholds
* Pinned PIDs

## Theme

`MAC_FAN_MPC_ACCENT=cyan|green|amber|magenta|blue|red|mono` controls the tab
highlight + CPU cluster border colors. Unknown values fall back to cyan.

```sh
MAC_FAN_MPC_ACCENT=amber mac_fan_mpc
```

## Modal overlays

* **Help** (`?`): full keyboard reference grouped by tab.
* **Kill confirmation**: shown after `k` / `K` / `z` / `c`. `y` or `Enter`
  confirms; anything else cancels.
* **Renice input**: numeric (-20..=20), `Enter` applies, `Esc` cancels.
* **Fan target input**: numeric RPM clamped to fan min/max.
* **Process info**: scrollable lsof output. `↑`/`↓` 1 line, `PgUp`/`PgDn` 10,
  `Home` top, `/` filter inside, `Esc` / `i` / `q` closes.
* **Network connections**: scrollable global lsof output.

## Alert banner

When CPU% ≥ `--alert-cpu` or hottest sensor ≥ `--alert-temp`, the Overview
tab shows a double-bordered red banner naming the offending metric, **and**
fires a native macOS notification (60 s cooldown). Pass `--no-notify` to
suppress only the notification.

## Privilege awareness

* Title bar: appends `[root]` when running with sudo.
* Overview SMC line: `connected (root)` (green) or
  `connected (read-only, run with sudo to write fans)` (yellow).
* Fans tab: yellow `Privilege` warning banner when not root.
