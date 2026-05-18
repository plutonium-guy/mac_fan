# MCP Server

`mac_fan_mpc mcp` speaks [Model Context Protocol](https://modelcontextprotocol.io/)
JSON-RPC 2.0 over stdio so Claude Code / Claude Desktop / any other agent
can read live system data and manage fans through structured tool calls.

Hand-rolled (no tokio, no SDK dependency). Single-threaded. Line-delimited
JSON on stdin/stdout.

## Setup (Claude Desktop)

### Step 1 — install the binary somewhere stable

```sh
sudo install -m 0755 /path/to/target/release/mac_fan_mpc /usr/local/bin/
which mac_fan_mpc
```

### Step 2 — register in Claude Desktop config

Edit `~/Library/Application Support/Claude/claude_desktop_config.json`
(create if absent), preserving any existing keys:

```json
{
  "mcpServers": {
    "mac_fan_mpc": {
      "command": "/usr/local/bin/mac_fan_mpc",
      "args": ["mcp"]
    }
  }
}
```

Quit and relaunch Claude Desktop. The hammer/tools icon in the chat input
should now list 12 `mac_fan_mpc` tools.

### Step 3 (optional) — enable mutating tools

Read-only by default. To allow `set_fan_mode`, `set_fan_rpm`, and
`kill_process` on root-owned processes, grant passwordless sudo just for the
MCP invocation:

```sh
echo "$(whoami) ALL=(root) NOPASSWD: /usr/local/bin/mac_fan_mpc mcp" | \
  sudo tee /etc/sudoers.d/mac_fan_mpc
sudo chmod 0440 /etc/sudoers.d/mac_fan_mpc
sudo visudo -c   # syntax check
sudo -n /usr/local/bin/mac_fan_mpc info | head -1   # smoke (no password prompt)
```

Then change the config command to wrap in sudo:

```json
{
  "mcpServers": {
    "mac_fan_mpc": {
      "command": "/usr/bin/sudo",
      "args": ["-n", "/usr/local/bin/mac_fan_mpc", "mcp"]
    }
  }
}
```

Restart Claude Desktop. The `get_info` tool should report `"root": true`.

Revoke anytime:

```sh
sudo rm /etc/sudoers.d/mac_fan_mpc
# flip the config back to the non-sudo command
```

## Setup (Claude Code)

Same config schema, different path. Try:

* `~/.config/claude-code/mcp.json`, or
* the workspace config at `.mcp.json`, or
* `claude mcp add mac_fan_mpc /usr/local/bin/mac_fan_mpc mcp` (CLI helper).

## Protocol

Methods supported:

| Method | Purpose |
|--------|---------|
| `initialize` | Handshake. Returns protocol version `2024-11-05`, server name/version, capabilities `{tools, resources}`. |
| `notifications/initialized` | Notification — no response. |
| `ping` | Returns `{}`. |
| `tools/list` | Enumerate all 12 tools with JSON Schema for arguments. |
| `tools/call` | Invoke a tool by name with a JSON object of arguments. |
| `resources/list` | 4 read-only URIs. |
| `resources/read` | Fetch one URI's content. |

Unknown method → error `-32601 method not found`. Parse error → `-32700`.

Manual smoke test:

```sh
printf '%s\n%s\n%s\n' \
  '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","clientInfo":{"name":"t"}}}' \
  '{"jsonrpc":"2.0","method":"notifications/initialized"}' \
  '{"jsonrpc":"2.0","id":2,"method":"tools/list"}' \
  | /usr/local/bin/mac_fan_mpc mcp | head -2
```

## Tools

| Tool | Args | Purpose | Needs root |
|------|------|---------|------------|
| `get_summary` | none | CPU% / RAM% / GPU% / hottest sensor / fans / watts | no |
| `get_info` | none | Hardware + capability inventory; reports `root` flag | no |
| `get_fans` | none | Per-fan RPM / target / min / max / mode | no |
| `get_temps` | none | All sensors sorted hottest first | no |
| `get_snapshot` | `top_n?: int 1..200` | Full system JSON | no |
| `get_processes` | `top_n?: int`, `sort_by?: cpu\|memory\|read\|write\|pid` | Top-N processes | no |
| `set_fan_mode` | `fan: int\|"all"`, `mode: "auto"\|"forced"` | Switch mode | **yes** |
| `set_fan_rpm` | `fan: int\|"all"`, `rpm: number` | Force a target RPM (auto-switches to forced) | **yes** |
| `list_presets` | none | Curves.json presets | no |
| `recommend_curve` | `secs?`, `bucket_celsius?`, `fan?`, `sensor?` | Observe & emit a curve | no |
| `kill_process` | `pid: int`, `signal?: SIGTERM\|SIGKILL\|SIGSTOP\|SIGCONT` | Signal a PID | only for root-owned procs |
| `read_smc_key` | `key: string(4)` | Single SMC key + decoded value | no |

Each tool returns its result as MCP `content: [{type: "text", text: "..."}]`
where the text is pretty-printed JSON. Agents can `JSON.parse(content[0].text)`.

## Resources

| URI | mimeType | Content |
|-----|----------|---------|
| `mfm://summary` | `application/json` | Same shape as `get_summary` |
| `mfm://fans` | `application/json` | Same shape as `get_fans` |
| `mfm://temps` | `application/json` | Same shape as `get_temps` |
| `mfm://info` | `application/json` | Same shape as `get_info` |

Resources are read-only; mutating tools live in the tool list.

## Example prompts

> What's my Mac's current CPU temp and fan speed?

Agent calls `get_summary` or `get_fans` + `get_temps`.

> Show the top 5 processes by memory.

Agent calls `get_processes` with `{top_n: 5, sort_by: "memory"}`.

> Capture my Mac's current fan behaviour over 60 seconds.

Agent calls `recommend_curve` with `{secs: 60}` and reports the resulting
curve string.

> Set both fans to 3000 RPM for testing.

(Privileged mode only.) Agent calls `set_fan_rpm` with
`{fan: "all", rpm: 3000}`.

> Switch fans back to auto.

Agent calls `set_fan_mode` with `{fan: "all", mode: "auto"}`.

## Security model

* Read-only by default. The unprivileged binary can call SMC reads, lsof,
  vm_stat, pmset — all already runnable by any user.
* `set_fan_mode`, `set_fan_rpm`, and root-owned `kill_process` calls return
  error `set_fan_mode requires the MCP server to run as root` when the
  server is not running as root. The agent sees a structured error; the
  user knows immediately.
* Granting passwordless sudo for the **exact argv** `mac_fan_mpc mcp` does
  not give the binary blanket root for other invocations.
* SMC writes go through the AppleSMC user-client; the kernel still enforces
  thermal envelopes — you cannot disable critical thermal protection.

## Troubleshooting

| Symptom | Fix |
|---------|-----|
| Empty tool list in Claude UI | `tail -50 ~/Library/Logs/Claude/mcp-server-mac_fan_mpc.log`; verify path with `which mac_fan_mpc` |
| `command not found` in log | Use absolute path in config; `which` to confirm |
| `sudo: a password is required` | sudoers entry missing or wrong username; re-run the `tee /etc/sudoers.d/...` step |
| `IOConnectCallStructMethod kr=0xe00002c1` from a mutating tool | Server still running unprivileged. Switch to the sudo-wrapped config and restart Claude Desktop. |
| JSON parse error in client | Something on the server's stderr leaked into stdout. Run the manual smoke test above and confirm only JSON-RPC lines come out. |

## See also

* [cli.md](cli.md) — same data via direct CLI subcommands
* [safety.md](safety.md) — what writes can and can't do
