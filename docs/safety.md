# Safety & Recovery

Fan control is genuinely useful, also genuinely capable of inconveniencing
you. This file lists what each privilege level can do, what fails how, and
how to put your Mac back in a sane state.

## Privilege matrix

| Operation | Read-only (no sudo) | Root (`sudo`) |
|-----------|--------------------|----|
| `info`, `summary`, `fans`, `temps`, `snapshot`, `read`, `dump-keys`, `decode` | ✓ | ✓ |
| `log`, `stress`, `recommend-curve` | ✓ | ✓ |
| `serve`, `mcp` (server starts) | ✓ | ✓ |
| TUI dashboard | ✓ | ✓ |
| `set-mode`, `set-rpm`, `auto-fan` | ✗ (`kIOReturnNotPrivileged`) | ✓ |
| `kill_process` on root-owned PID via MCP | ✗ (POSIX `EPERM`) | ✓ |
| `install-daemon --system`, `launchctl bootstrap system/...` | ✗ | ✓ |
| `install-daemon` (user agent) | ✓ | n/a |
| `smart` reads | depends on disk + macOS — usually ✓ | ✓ |

If a privileged tool is called from an unprivileged process, the kernel /
POSIX layer rejects the syscall and we surface the error. We do **not** try
to escalate silently.

## What the kernel still enforces (you can't override)

* Critical thermal shutdown. Setting fans to 0 RPM while CPU is at 100°C
  won't disable the firmware's emergency shutdown.
* SMC value clamping. Even with root, writing `F0Tg = 999999` lands at
  whatever the firmware permits (typically `F0Mx`).
* Process credentials. `kill_process` cannot signal a process owned by a
  different user without root.

## Common failure modes

### `IOConnectCallStructMethod kr=0xe00002c1 (root privileges required)`

The write needs root. Re-run with `sudo`. Most common surface: tried to
`set-mode` / `set-rpm` / `auto-fan` without sudo.

### `IOConnectCallStructMethod kr=0xe00002c2 (operation not supported by this SMC)`

The SMC user-client rejected the call. Almost always means the
`SMCKeyData` struct layout doesn't match the kernel's expectation — likely
because someone broke `#[repr(C)]` to `#[repr(C, packed)]`. See
[architecture.md](architecture.md). Don't change those repr attributes.

### `kIOReturnError 0xe00002bc (no such SMC key)`

The key isn't present on this Mac. `mac_fan_mpc dump-keys` will tell you
what's actually there. M2 Max doesn't expose `PGPC`/`PCPC`; M1 Pro doesn't
expose all the same Tp* keys; etc.

### Auto-fan crashed / killed -9 — fans stuck in forced mode

```sh
sudo mac_fan_mpc set-mode all auto
mac_fan_mpc fans --raw    # confirm MODE column reads "auto"
```

Then check what killed it:

```sh
mac_fan_mpc logs --system     # or --no-system if it was a user agent
```

### Fans stuck loud after disconnecting power / sleep

Some Macs hold the last SMC fan target across short sleeps but lose it on
deep sleep or shutdown. After waking, fans should resume firmware control.
If not:

```sh
sudo mac_fan_mpc set-mode all auto
# or full reset via SMC reset, e.g. shut down and restart with power
# disconnected for 30s on Intel Macs (Apple Silicon does this automatically)
```

### `Operation not permitted` on `sudo -n mac_fan_mpc mcp`

sudoers entry missing or username wrong:

```sh
sudo cat /etc/sudoers.d/mac_fan_mpc
sudo visudo -c
```

Expected line: `<your_user> ALL=(root) NOPASSWD: /usr/local/bin/mac_fan_mpc mcp`

### Claude Desktop shows zero tools

```sh
tail -50 ~/Library/Logs/Claude/mcp-server-mac_fan_mpc.log
```

Usual causes:
* wrong absolute path in `claude_desktop_config.json`
* stderr leaking into stdout (we always emit JSON-RPC on stdout and human
  text on stderr — confirm with the manual smoke test in
  [mcp.md](mcp.md))

## Recovery commands

Cheat sheet for when something looks weird:

```sh
# Reset all fans to firmware-controlled auto mode.
sudo mac_fan_mpc set-mode all auto

# Reset a specific fan.
sudo mac_fan_mpc set-mode 0 auto

# Remove the LaunchDaemon and stop boot-time fan control.
sudo launchctl bootout system/com.user.mac_fan_mpc.autofan
sudo mac_fan_mpc uninstall-daemon --system

# Revoke MCP sudoers entry.
sudo rm /etc/sudoers.d/mac_fan_mpc

# Confirm SMC connectivity + privilege state at a glance.
mac_fan_mpc info | head -25
```

## What's not in scope

* Bypassing SIP. We don't.
* Disabling thermal protection. We can't — kernel-enforced.
* Modifying fan curves outside macOS (e.g. recovery / single-user). We
  don't run there.
* Persistent fan RPM through a kernel panic. The plist + auto-fan daemon
  recovers on next boot, not during a panic.

## Reporting issues

If you hit a failure mode not listed here, include:

```sh
mac_fan_mpc info --json
mac_fan_mpc snapshot --out /tmp/mfm-bug.json
```

…in the bug report. That's enough to reproduce the SMC state, hardware,
and current fan/temp readings.
