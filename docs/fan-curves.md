# Fan Curves

Drive your fans from a piecewise-linear temperature → RPM curve. Three ways
to compose the curve: type it inline, load from a saved preset, or capture
it from observation.

## Inline curve string

Format: `T:RPM,T:RPM,...`. Whitespace and trailing commas tolerated. Sorted
automatically. Minimum two points.

```sh
sudo mac_fan_mpc auto-fan --curve "40:1000,55:1500,70:2500,85:3500"
```

Behaviour outside the range: clamps to the first or last RPM.

## Preset file

`~/.config/mac_fan_mpc/curves.json` holds named presets. Sample file:
[`examples/curves.json`](../examples/curves.json).

```json
{
  "curves": {
    "silent": {
      "description": "Minimum audible noise",
      "interval": 3,
      "smoothing": 0.3,
      "points": [[40, 1000], [60, 1500], [80, 2500]]
    },
    "aggressive": {
      "description": "Maximum cooling under load",
      "interval": 1,
      "smoothing": 0.8,
      "points": [[40, 1500], [55, 2500], [70, 3500]]
    }
  }
}
```

Per-preset overrides:

| Field | Purpose |
|-------|---------|
| `points` | Required. `[[temp, rpm], ...]` |
| `interval` | Optional seconds between ticks (overrides `--interval`) |
| `smoothing` | Optional 0.05..1.0 (overrides `--smoothing`) |
| `description` | Free-text label, shown by `presets` |

Run a preset:

```sh
sudo mac_fan_mpc auto-fan --preset aggressive
```

List saved presets:

```sh
mac_fan_mpc presets
mac_fan_mpc presets --json | jq '.presets[] | .name'
```

## Hot reload

While `auto-fan --preset NAME` runs, edit `curves.json` in another terminal
or have a tool rewrite it. The daemon detects the mtime change on the next
tick and reloads the named preset (curve + interval + smoothing). A log
line reports the reload:

```
auto-fan: reloaded preset 'aggressive' (curve [...], interval 1s, smoothing 0.80)
```

Useful for live tuning without restarting the daemon (and without losing
forced-mode state on the fans).

## Sensor selection

By default, `auto-fan` drives off whichever temperature sensor is hottest at
each tick. Pin a specific key:

```sh
sudo mac_fan_mpc auto-fan --preset aggressive --sensor Tp01
```

Or drive off the maximum of several:

```sh
sudo mac_fan_mpc auto-fan --preset aggressive --sensors Tp01,Tg0f,Tp0X
```

List candidate sensor keys: `mac_fan_mpc temps --raw`.

## Smoothing

Each tick computes a *desired* RPM from the curve, then:

```
new_target = last_target + (desired − last_target) × smoothing
```

* `smoothing = 1.0` → immediate jump to desired (noisy under transient load)
* `smoothing = 0.5` → halfway each tick (default, decent default)
* `smoothing = 0.2` → slow ramp, hides short spikes

Combined with `--interval`, this controls how quickly the fans react to
load changes.

## Workflow: observe → save → run

The fastest way to a custom curve is to let the firmware decide first, then
copy it.

```sh
# 1. Put the Mac through a realistic mix of idle / load for 5 minutes,
#    sampling temperature + observed fan RPM into a curve named "observed".
mac_fan_mpc recommend-curve --secs 300 --save-as observed

# 2. (optional) Tweak the preset by hand in $EDITOR
$EDITOR ~/.config/mac_fan_mpc/curves.json

# 3. Drive fans from your captured curve.
sudo mac_fan_mpc auto-fan --preset observed
```

`recommend-curve`:

* Buckets samples by `--bucket-celsius` (default 5°C)
* Averages RPM and temperature inside each bucket
* Enforces monotonic-non-decreasing RPM as temperature rises (a noisy
  high-bucket sample with a low RPM gets clamped up)
* Refuses to overwrite an existing preset without `--force`

## Workflow: capture from the TUI

While `auto-fan` is running on one preset, press `C` on the Fans tab to
snapshot the current `(hottest sensor, selected fan actual RPM)` into a
`live` preset. The hot-reload watcher picks up each new point on the next
tick.

Useful for "I like the current behaviour at this load level — record it".

## Boot-time fan control

Install as a LaunchDaemon so the curve persists across reboots:

```sh
sudo mac_fan_mpc install-daemon --preset aggressive --system
# prints the launchctl bootstrap command
sudo launchctl bootstrap system /Library/LaunchDaemons/com.user.mac_fan_mpc.autofan.plist

mac_fan_mpc daemon-status --system     # verify loaded
mac_fan_mpc logs --system              # tail logs
```

Stop:

```sh
sudo launchctl bootout system/com.user.mac_fan_mpc.autofan
sudo mac_fan_mpc uninstall-daemon --system
```

When running under launchd, pass `--quiet` to your invocation if you don't
want per-tick log lines in `/var/log/mac_fan_mpc.out.log` (the daemon plist
template uses `auto-fan --preset NAME`; edit it manually to add `--quiet`).

## Returning to firmware control

`auto-fan` restores auto mode for the fans it was managing on Ctrl-C or
SIGTERM. If it was killed -9 or crashed, fans stay in forced mode at
whatever was last written. Force them back:

```sh
sudo mac_fan_mpc set-mode all auto
```

## See also

* [cli.md](cli.md) — full `auto-fan` flag reference
* [safety.md](safety.md) — what can go wrong, recovery
* [`examples/curves.json`](../examples/curves.json) — sample presets
