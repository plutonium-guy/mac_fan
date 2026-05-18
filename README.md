# mac_fan_mpc

Terminal UI **and** CLI **and** MCP server for managing Mac fan speeds and
watching live system metrics. Single static binary, no kernel extension, no
LaunchDaemon required.

Tested on Apple Silicon (M2 Max Mac Studio). Intel SMC keys are probed but
not verified live.

> :warning: **Writing** to fan SMC keys requires root (`sudo`). Reads are
> unprivileged.

## At a glance

* **TUI** — 8-tab live dashboard (Overview / Fans / CPU / Memory / Disk-Net /
  Processes / Temps / Power) with mouse, keyboard, theme, persistent state,
  per-core sparklines, P/E cluster grouping, native macOS notifications.
* **CLI** — 27 subcommands: read or write SMC keys, drive curves, export
  snapshots, run a stress test, generate completions, install as a
  LaunchDaemon, ...
* **HTTP** — `serve` subcommand exposes `/metrics` (Prometheus text),
  `/snapshot` (JSON), `/health`.
* **MCP** — `mcp` subcommand speaks Model Context Protocol over stdio so
  Claude Code / Desktop / other agents can read fans & temps and manage
  processes through structured tool calls.

## Install

```sh
git clone <repo> && cd mac_fan_mpc
cargo build --release
sudo install -m 0755 target/release/mac_fan_mpc /usr/local/bin/mac_fan_mpc
```

Verify:

```sh
mac_fan_mpc info
mac_fan_mpc summary
```

## Quick start

| Want to                                         | Run                                           |
|-------------------------------------------------|-----------------------------------------------|
| Open the live dashboard                         | `mac_fan_mpc`                                  |
| Write fan settings                              | `sudo mac_fan_mpc`                             |
| One-line metric snapshot                        | `mac_fan_mpc summary`                          |
| Full JSON snapshot                              | `mac_fan_mpc snapshot \| jq`                   |
| List fans / temps as text                       | `mac_fan_mpc fans --raw` / `temps --raw`       |
| Drive an aggressive curve until Ctrl-C          | `sudo mac_fan_mpc auto-fan --preset aggressive`|
| Reset fans to auto                              | `sudo mac_fan_mpc set-mode all auto`           |
| Boot-time fan curve                             | `sudo mac_fan_mpc install-daemon --preset aggressive --system` |
| Prometheus / Grafana scrape                     | `mac_fan_mpc serve --bind 127.0.0.1:9876`      |
| Wire into Claude Desktop                        | see [docs/mcp.md](docs/mcp.md)                 |

## Documentation

| Doc                              | Topic                                                                 |
|----------------------------------|-----------------------------------------------------------------------|
| [docs/cli.md](docs/cli.md)       | Every subcommand: flags, examples, exit codes                         |
| [docs/tui.md](docs/tui.md)       | TUI tabs, every keybinding, mouse, theme, persistence                 |
| [docs/fan-curves.md](docs/fan-curves.md) | Preset format, observe → capture → save workflow, hot-reload   |
| [docs/mcp.md](docs/mcp.md)       | MCP server setup for Claude Code / Desktop, tool reference, security  |
| [docs/serve.md](docs/serve.md)   | HTTP `/metrics` + `/snapshot` + `/health`, Prometheus scrape config   |
| [docs/architecture.md](docs/architecture.md) | Module layout, SMC IOKit FFI internals, decode/encode types |
| [docs/safety.md](docs/safety.md) | Which operations need root, failure modes, recovery, fan-control caveats |
| [CONTRIBUTING.md](CONTRIBUTING.md) | Coding conventions, test rules, how to add a subcommand              |

## License

MIT. See [LICENSE](LICENSE).
