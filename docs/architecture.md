# Architecture

Single static binary. Zero kernel extensions, no helper process. The TUI,
CLI subcommands, HTTP server, and MCP server all live in the same Rust
crate sharing one set of modules.

## Module layout

```
src/
├── main.rs        clap definitions + subcommand dispatch
├── app.rs         TUI state machine + key + mouse handling + persistence
├── ui.rs          ratatui rendering for every tab + every overlay
├── smc.rs         AppleSMC IOKit user-client FFI + numeric codec
├── system.rs      sysinfo wrapper, vm_stat, ioreg, battery, CPU clusters
├── autofan.rs     Fan curve daemon + preset loader + hot-reload watcher
├── daemon.rs      launchd plist generator + status
├── logger.rs      Streaming CSV / JSON-lines sampler
├── notify.rs      macOS notification wrapper (AppleScript-injection safe)
├── serve.rs       Hand-rolled HTTP /metrics + /snapshot + /health
├── mcp.rs         JSON-RPC 2.0 MCP server over stdio
├── state.rs       Persisted TUI state (last tab, sort, pinned PIDs)
├── theme.rs       Accent color theme
└── util.rs        Pure helpers: human_bytes, truncate, color thresholds

tests/cli.rs       End-to-end CLI integration tests
examples/curves.json   Sample fan-curve presets
```

Approximate line counts (run `wc -l src/*.rs` for current numbers):

```
ui.rs    ~2200    largest by far — every tab is rendered here
app.rs   ~1800    state + event loop + every keybinding
main.rs  ~1300    clap definitions + subcommand dispatch + helpers
smc.rs   ~1200    FFI + codec + dump/CLI helpers
system.rs ~700    sysinfo wrapper + vm_stat parser + ioreg helpers
```

Splitting `ui.rs` per tab is a tempting refactor; the file is internally
organised by `// ---------- TabName ----------` section comments instead.

## Data flow

```
       ┌──────────────────────────────────────────────┐
       │                                              │
   keyboard ─┐                  ┌────────► TUI render (ui.rs)
   mouse ────┼─► App state ─────┤
   timer ────┘    (app.rs)      ├────────► snapshot export
                                ├────────► CSV / JSON-lines (logger.rs)
                                └────────► persist on exit (state.rs)

   subcommand args ─► main.rs ─►┬──► smc.rs   (read/write SMC)
                                ├──► system.rs (sysinfo + vm_stat + ioreg)
                                ├──► autofan.rs (curve loop)
                                ├──► daemon.rs (launchd plist)
                                ├──► serve.rs (HTTP)
                                └──► mcp.rs   (MCP over stdio)
```

`ui.rs` is the only consumer of ratatui. Everything else is plain Rust + a
handful of small crates (sysinfo, clap, serde_json, anyhow, nix, libc,
chrono, dirs, mach2). No tokio, no reqwest, no actix.

## SMC IOKit FFI

`smc.rs` talks to the kernel's `AppleSMC` user-client directly. Steps:

1. `IOServiceMatching("AppleSMC")` → matching dictionary
2. `IOServiceGetMatchingServices(MACH_PORT_NULL, dict, &iter)`
3. `IOIteratorNext(iter)` → `io_service_t`
4. `IOServiceOpen(service, mach_task_self(), 0, &conn)` → `io_connect_t`
5. `IOConnectCallStructMethod(conn, kernelIndex = 2, &in, sizeof, &out, &sz)`
   with `in.data8 = SMC_CMD_*` for read / write / index iteration

Struct layout follows the smcFanControl / SMCKit conventions:

```rust
#[repr(C)]   // C ABI alignment, not packed
struct SMCKeyData {
    key: u32,
    vers: SMCKeyDataVers,          // 6 bytes + 2 pad → 8
    plimit: SMCKeyDataPLimit,      // 16 bytes
    key_info: SMCKeyDataKeyInfo,   // 9 bytes + 3 pad → 12
    result: u8,
    status: u8,
    data8: u8,
    /* 1 byte pad */
    data32: u32,
    bytes: [u8; 32],
}
// Final size: 80 bytes. Critical — packed/unaligned layouts fail with
// kIOReturnUnsupported (0xe00002c2).
```

### Numeric type decode

SMC keys carry a 4-character type tag. We decode the bytes per tag:

| Tag | Layout |
|-----|--------|
| `flt ` | little-endian IEEE-754 float32 |
| `ioft` | little-endian int64 / 2^16 (IOKit fixed) |
| `fpe2` | big-endian u16 / 4 (14.2 fixed) |
| `fp4c` / `fp5b` / `fp6a` / `fp79` / `fp88` | big-endian u16 / 2^(N) |
| `sp78` / `sp87` / `sp96` | big-endian i16 / 2^(N), signed |
| `ui8`, `ui16`, `ui32`, `si8`, `si16` | obvious |

Encoder for `flt`, `fpe2`, `fp88`, `sp78`, `ui8`, `ui16`, `ui32` covers all
the keys we currently write to.

Apple Silicon stores most fan keys (`F<n>Ac`, `F<n>Mn`, `F<n>Mx`, `F<n>Tg`)
as `flt`. Intel stored them as `fpe2`. The codec picks per-key based on the
type tag returned by `keyInfo`, so the same code works on both.

### Privileges

Reads work as any user (the user-client lets unprivileged tasks open it).
Writes go through the same `IOConnectCallStructMethod` selector but the
kernel checks task credentials inside the SMC driver — non-root returns
`kIOReturnNotPrivileged` (`0xe00002c1`).

The kernel still enforces thermal envelopes regardless of forced fan
targets — you cannot disable critical temperature shutdown from user space.

## sysinfo + vm_stat + ioreg + pmset

`system.rs` is a thin layer over sysinfo plus a handful of macOS-specific
shell-outs:

| Source | Used for |
|--------|----------|
| sysinfo 0.33 | CPU% per core, RAM total/used, swap, processes (cmdline, parent, signals), disks (incl. byte rates), networks (rx/tx) |
| `vm_stat` | wired / active / inactive / compressor pages, pageins / pageouts / swapins / swapouts |
| `sysctl kern.memorystatus_vm_pressure_level` | Memory pressure: normal / warn / critical |
| `sysctl hw.perflevel0.logicalcpu` / `hw.perflevel1.logicalcpu` | P-core / E-core split on Apple Silicon |
| `ioreg -c IOAccelerator` | GPU device/renderer/tiler %, GPU memory in-use / allocated |
| `pmset -g batt` | Battery source, charge %, state, time remaining |
| `ioreg -c AppleSmartBattery` | Battery cycle count, current/max/design capacity, health ratio |
| `libc::geteuid` | Root check |

Shell-outs are cached at refresh granularity (1 s default), so the overhead
is bounded.

## Hot-reload watcher

`autofan.rs` reads the config file's mtime every tick. On change it
re-parses the preset and swaps the curve / interval / smoothing into the
running `Config`. The smoothing logic reads `cfg.smoothing` live each tick
instead of capturing at startup, so reloads take effect immediately.

## MCP

`mcp.rs` is a from-scratch JSON-RPC 2.0 implementation. Reads one line at a
time from stdin, dispatches to the appropriate handler, writes a single
line of JSON to stdout. Notifications (no `id`) get no response.

Tools wrap the existing modules — no new logic, just shaping output as
MCP `content: [{type: "text", text: "..."}]`.

## Testing

* **Unit tests** live next to the code they cover in `#[cfg(test)] mod tests`.
  Focus: pure helpers (codec, parsing, curve interpolation, color
  thresholds, AppleScript escaping).
* **Integration tests** in `tests/cli.rs` spawn the compiled binary and
  exercise user-visible behavior — help output, version, snapshot
  contents, MCP handshake, serve endpoints, completion generators, daemon
  plist rendering.
* SMC IOKit FFI is by design **not** unit-tested. There is no honest way to
  mock the kernel.

## Build

* Rust 1.85+ (uses 2024 edition + the modern `unsafe extern` syntax)
* macOS only for the SMC features. Compiles on other platforms (`cfg(not
  target_os = "macos")` stubs return errors).
* Release profile uses `lto = "thin"`, `codegen-units = 1`, `strip = true`,
  `panic = "abort"`. Final binary ~2.1 MB.

## Why no SDK dependencies for MCP / HTTP?

* Adding a web framework (axum, actix) or tokio doubles compile time and
  build size.
* MCP is line-delimited JSON. The whole protocol fits in 150 lines of
  hand-rolled dispatch in `mcp.rs`.
* HTTP just needs to write a status line + headers + body to a TCP socket;
  also < 200 lines in `serve.rs`.
* Keeping the binary small and dependency-light makes auditing easier and
  release builds fast.

## See also

* [CONTRIBUTING.md](../CONTRIBUTING.md) — conventions, testing rules
* [safety.md](safety.md) — recovery / failure modes
