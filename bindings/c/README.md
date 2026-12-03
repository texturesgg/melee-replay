# melee-replay C99 ABI

Drop-in C99 / C++17 bindings (`melee_replay.h`) for reading and streaming *Super Smash Bros. Melee* replays (`.slp` today, extensible for Gelee and MEP-4) from C/C++ ports, emulators, and tools with zero `bool` ABI hazards (`-Dbool=int` safe).

## Build from source

```sh
cargo build --release --locked -p melee-replay-c
```

Produces `target/release/libmelee_replay.{a,so,dylib}` (or `melee_replay.{lib,dll}` on Windows) alongside `include/melee_replay.h`.
