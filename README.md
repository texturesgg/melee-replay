# melee-replay

A clean, lean, zero-Apache-Arrow *Super Smash Bros. Melee* replay library in pure Rust with opt-in C99/C++17 bindings (`bindings/c`). Supports Slippi **`.slp`** today and is designed around a format-extensible core (`ReplayFormat`, `detect_format`, `parse_replay`) ready for Gelee's upcoming replay format and future open specs (MEP-4).

`melee-replay` is MIT-licensed, zero-`unsafe` by default (`#![forbid(unsafe_code)]` on every Rust core module), compiles cleanly to `wasm32-unknown-unknown`, and depends only on `thiserror` (with optional `serde`/`serde_json`).

## Features

- **Format-extensible core**: `ReplayFormat` (`#[non_exhaustive]`), `detect_format(bytes)`, and `parse_replay(bytes)` produce a unified typed `Replay` model.
- **Hardened `.slp` reader**: bounds-checked UBJSON container + `0x35` event table parser with explicit minimum-size validation for every Slippi event (`0x36` Game Start, `0x37` Pre-Frame, `0x38` Post-Frame, `0x39` Game End, `0x3A` Frame Start, `0x3C` Frame Bookend, `0x3F` Fountain of Dreams, `0x40` Dream Land Whispy, `0x41` Pokémon Stadium, `0x10` Message Splitter / Gecko list) and configurable frame & Gecko buffer caps to prevent OOM DoS on malformed files.
- **Streaming `.slp` writer (`SlpWriter`)**: writes standard Slippi v3.17 UBJSON `.slp` replays (`0x35`, `0x36`, `0x10` Gecko chunks, per-frame `0x3A`/`0x37`/`0x38`/`0x3F`/`0x40`/`0x41`/`0x3C`, `0x39` Game End, and UBJSON `metadata`) with raw-length backpatching on `finish()`.
- **Console `0x138`-byte `StartMeleeData` / `GameInfo` codec**: bidirectional big-endian `GameInfo::decode` / `GameInfo::encode` matching the console's exact `StartMeleeData` layout (rules, timer, items, stage ID, teams, damage ratio, game speed, and all 6 player slots).
- **Overflow-safe Gecko codelist walker**: checked `GeckoCodeList` iterator (`00`–`07`, `C2`/`C3`, `F0`) without 32-bit wraparound plus `has_write(addr)` helper.
- **Deterministic frame comparator / differ**: exact IEEE-754 bit comparison (`f32::to_bits()`) with optional NaN equality and configurable tolerances for corpus replay sweeps and regression testing.
- **WASM-ready core**: `--no-default-features` compiles cleanly to `wasm32-unknown-unknown`.
- **C99 / C++17 ABI (`bindings/c` & `c-api` feature)**: drop-in `melee_replay.h` using explicit `uint8_t`/`int32_t`/`uint32_t` flags (zero `bool` in ABI — safe under `-Dbool=int`) + `melee_replay::export_c_api!()` for Rust-bundling hosts.

## Install

```sh
cargo add melee-replay
```

With optional `serde` support:

```sh
cargo add melee-replay --features serde
```

## Quick example

```rust,no_run
use melee_replay::{DiffOptions, compare_replays, detect_format, parse_replay_file};

let replay = parse_replay_file("game.slp")?;
println!(
    "Format {:?}, Slippi {}, stage {}, {} frames",
    replay.format,
    replay.start.version,
    replay.start.game_info.stage_id,
    replay.frame_count(),
);

let report = compare_replays(&replay, &replay, &DiffOptions::default());
assert!(report.is_match());
# Ok::<(), melee_replay::Error>(())
```

## License

MIT — see [LICENSE](LICENSE).
