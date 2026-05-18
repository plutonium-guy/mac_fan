# Contributing to mac_fan_mpc

Thanks for considering a contribution. This file lists the conventions the
project uses so changes land smoothly.

## Quick checks before opening a PR

```sh
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test
```

All three should pass with zero output. Clippy is treated as an error gate, so
add `#[allow(...)]` only when you can articulate why in the same commit.

## Layout

| File                | Purpose                                                  |
|---------------------|----------------------------------------------------------|
| `src/main.rs`       | clap definitions, subcommand dispatch, CLI-only helpers  |
| `src/app.rs`        | TUI state machine, key handling, mouse, persistence      |
| `src/ui.rs`         | ratatui rendering for every tab and overlay              |
| `src/smc.rs`        | AppleSMC IOKit FFI + numeric type decode/encode          |
| `src/system.rs`     | sysinfo wrapper, vm_stat, ioreg, battery, CPU clusters   |
| `src/autofan.rs`    | Fan curve daemon + preset file loader + hot-reload       |
| `src/daemon.rs`     | launchd plist generator + status                         |
| `src/logger.rs`     | Streaming CSV / JSON-lines sampler                       |
| `src/notify.rs`     | macOS notification wrapper (AppleScript-injection safe)  |
| `src/state.rs`      | Persisted TUI state                                      |
| `src/theme.rs`      | Accent color theme                                       |
| `src/util.rs`       | Pure helpers: human_bytes, truncate, color thresholds    |
| `tests/cli.rs`      | End-to-end integration tests (spawn the binary)          |
| `examples/`         | Sample config files (see `examples/curves.json`)         |

## Testing

* **Unit tests** live next to the code they cover in `#[cfg(test)] mod tests`.
* **Integration tests** live in `tests/cli.rs` and exercise the compiled
  binary via `Command::new(env!("CARGO_BIN_EXE_mac_fan_mpc"))`.
* Tests that need SMC access should detect failure and `return` early with an
  `eprintln!("skipping: …")` so they pass on non-Mac CI runners.
* Pure helpers (codec, parsing, color thresholds) are mandatory to test. SMC
  IOKit FFI is exempt — there is no way to mock the kernel from a unit test.

## Adding a new subcommand

1. Add an enum variant to `Command` in `src/main.rs`.
2. Wire it in the `match cli.command` block.
3. If it's a thin shell-out, keep the logic in `main.rs`. If it's substantial
   (more than ~30 lines), put it in the relevant module and call from main.
4. Add at least one integration test covering the happy path and one for an
   error path.
5. Document it in `README.md` and in the `keys` subcommand's static text if
   it has a TUI keybinding.

## Adding a new TUI key

1. Pick a key that's free in the relevant tab — check `src/app.rs`
   `handle_key` and the `keys` subcommand output.
2. Add the binding to `handle_key`.
3. Add the shortcut hint to the status bar in `ui.rs` `render_status` for
   that tab.
4. Add a line to the help overlay (`?` key) in `ui.rs` `render_help`.
5. Add a line to the static `keys` subcommand output in `main.rs`
   `print_keys`.

That triple update keeps the three reference surfaces in sync.

## SMC keys

`smc.rs` decodes numeric SMC values type-aware. If you add support for a new
type:

1. Add a `match` arm in `decode_numeric` (and `encode_numeric` if writable).
2. Add at least one unit test for the new arm (see `smc::tests`).
3. Note in the comment block at the top of `smc.rs` whether the type is
   read-only or read-write.

## Style

* `rustfmt` runs by default. Don't manually format.
* Prefer `&str` over `String` in function signatures unless ownership is
  needed.
* Bubble errors up with `?` and `anyhow::Context`. Don't `unwrap()` outside
  of tests and code marked unreachable.
* Avoid heavy dependencies — every dep gets reviewed for build-time impact.

## Commit messages

Imperative voice. First line ≤ 72 chars. Body wrapped at ~72 chars if
present. Reference issues with `#NNN` where applicable.
