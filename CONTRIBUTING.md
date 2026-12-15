# Contributing to Rizuka

Thank you for your interest in contributing to **Rizuka**! This project is 100% free, open-source (MIT), and welcomes bug reports, audio/DSP improvements, and documentation PRs.

## Core Principles

Before opening a Pull Request, please keep these principles in mind:
1. **Stay simple and lightweight:** Keep the 4-slot mixer layout clean without adding routing matrix bloat. Keep idle RAM, CPU, and startup time minimal.
2. **Real-time audio safety:** Inside audio capture, mixer, DSP, and render threads, never allocate memory, acquire blocking locks, perform disk I/O, or log synchronously. Use lock-free ring buffers (`rtrb`) and atomics.
3. **Permissive licensing only:** Only add dependencies compatible with the MIT license (`MIT`, `Apache-2.0`, `BSD`, `Zlib`, `MPL-2.0`, `ISC`, `BSL-1.0`, `CC0`, `SIL OFL`). Never add GPL-only/AGPL crates or copyrighted audio/visual assets.
4. **No monetization or telemetry:** No accounts, paywalls, ads, or analytics.

## Build Setup on Windows

1. Install stable **Rust** (`rustup`) with target `x86_64-pc-windows-msvc`.
2. Install **Visual Studio Build Tools** (*Desktop development with C++* workload).
3. *(Optional, for building the installer)* Install **Inno Setup 6**.

## Useful Commands

```powershell
# Run strict lint checks across all crates
cargo clippy --workspace --all-targets -- -D warnings

# Run all 34 unit tests (DSP, mixer, resampler, soundboard, config, UI gating)
cargo test --workspace

# Run in debug mode
cargo run --bin Rizuka

# Build optimized release binary (target/release/Rizuka.exe)
cargo build --release --bin Rizuka

# Run built-in latency + live hardware + accelerated soak benchmark
.\target\release\Rizuka.exe --bench

# (Optional) Build Windows installer (requires Inno Setup 6)
iscc installer\rizuka.iss
```

## Workspace Structure

- `crates/engine/` — WASAPI capture/render, Windows Process Loopback (`IN 2`), 4-slot perceptual mixer, adaptive cubic resampler, MMCSS scheduling, and virtual output abstraction.
- `crates/dsp/` — 4-mode AI Noise Cancelling (Butterworth HPF + phase-aligned adaptive RNNoise + smart gate) and 8 studio-grade Voice Changer presets.
- `crates/soundboard/` — Streaming audio decoder (`symphonia` + chunked cubic resampling to compact 16-bit `Arc<[PcmFrame]>`) and lock-free multi-voice pad player.
- `crates/app/` — Native `egui`/`eframe` UI (zero-lock render loop), setup wizard, settings, modal dialogs, global hotkeys (`RegisterHotKey`), system tray, and TOML config with auto-migration.
- `assets/` — Application icon, Geist font (SIL OFL 1.1), and synthesized built-in CC0 soundboard WAVs.
- `installer/` — Inno Setup 6 Windows installer script.

## Submitting Changes

1. Fork this repository and create a branch from `main`.
2. Keep changes focused and minimal.
3. Ensure `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, and `cargo build --release --bin Rizuka` all pass.
4. Update `THIRD_PARTY_LICENSES.md` if you add or upgrade dependencies.
5. Open a Pull Request describing what changed and how you verified it.
