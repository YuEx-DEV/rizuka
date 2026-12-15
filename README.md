# Rizuka

[![Built with Pure Rust](https://img.shields.io/badge/Built%20with-100%25%20Pure%20Rust-DEA584?logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Platform](https://img.shields.io/badge/Platform-Windows%2010%2F11%20(64--bit)-0078D6?logo=windows&logoColor=white)](https://github.com/YuEx-DEV/rizuka/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-22C55E.svg)](LICENSE)
[![Release](https://img.shields.io/github/v/release/YuEx-DEV/rizuka?color=blue&label=Download)](https://github.com/YuEx-DEV/rizuka/releases)

**Rizuka** is an ultra-lightweight, **100% pure-Rust** Windows desktop audio mixer, AI noise canceller, real-time voice changer, and soundboard — combining the everyday utility of **Voicemeeter + Voicemod** in one clean, distraction-free native app.

> **100% Free & Open-Source (MIT).** No Electron, no WebView, no Pro tier, no account/login, no ads, and zero telemetry.

---

## Why Pure Rust?

Most modern voice changers and mixers bundle a Chromium/WebView runtime that idles at 300–800 MB RAM and introduces garbage-collection audio stutters. **Rizuka is written end-to-end in Rust** — from lock-free WASAPI audio threads and real-time DSP all the way to its native GPU-accelerated `egui` interface.

### Measured Real-World Benchmarks
*Tested on Windows 11 (4-core Intel UHD laptop) in Low Latency mode with per-app loopback active and 567 MB of custom WAV mixtapes registered in the soundboard:*

| Metric | Measured Result |
|---|---|
| **Idle Private RAM** | **54 – 62 MB** *(even with 567 MB of large WAVs configured)* |
| **Cold Boot to Window** | **~217 ms** *(async engine boot & on-demand pad preload)* |
| **Total CPU (Windowed)** | **~1.25%** |
| **Total CPU (Minimized / Tray)** | **~1.33%** |
| **Minimize → Restore Latency** | **1.0 – 2.3 ms** *(0.08 ms UI responsiveness, zero freeze)* |
| **Audio Stability (15s Live Hardware Soak)** | **0 underruns, 0 overruns** |
| **1-Hour Accelerated Soak (172.8M frames @ 48 kHz + ±120 ppm drift)** | **0 underruns, 0 overruns, 0 NaN/Inf** *(68.8× real-time)* |

---

## Key Features

### 1. Simple 4-Slot Audio Mixer (No Routing Matrix Headache)
- **Mic (`IN 1`):** Physical microphone with perceptual volume taper up to **150% (+6 dB soft-limited boost)** → Noise Cancelling → Voice Effects → Virtual Mic.
- **Apps (`IN 2`):** Native **Windows Process Loopback** captures only the apps you check (Spotify, Chrome, games, etc.) and sends them cleanly to your Virtual Mic — never leaking Windows notifications or Discord voice echo.
- **Monitor (`OUT 1`):** Hear yourself (*Hear myself*) and soundboard clips (*Hear soundboard*) in your own headset without routing loops.
- **Virtual Mic (`OUT 2`):** Sends your mixed mic + apps + soundboard stream to Discord, OBS, Zoom, Google Meet, or games, with a one-click **Panic** mute button.
- Closing Rizuka never breaks your normal Windows speaker/headset audio.

### 2. 4-Mode AI Noise Cancelling (`Off` / `Low` / `Mid` / `High`)
Cycle modes right from the Mic row or Settings with zero audio dropouts:
- **Off:** True 0% CPU, 0 ms latency bypass.
- **Low:** 85 Hz 2nd-order Butterworth HPF + exact sample-aligned adaptive RNNoise (`nnnoiseless`) wet/dry blend + `-18 dB` soft expander — keeps natural room warmth while taming hiss.
- **Mid *(Recommended)*:** 100 Hz HPF + adaptive RNNoise + smart VAD noise gate — balanced clarity for fans and room noise.
- **High:** 125 Hz HPF + full RNNoise + aggressive non-speech attenuation — maximum suppression for loud fans, AC, or mechanical keyboards.

### 3. 8 Studio-Clear Voice Effects (1-Click)
Zero-allocation real-time DSP with soft limiting and smooth 5 ms crossfades:
- **Normal** — bit-exact bypass when Noise Cancelling is Off.
- **Chipmunk** & **Deep** — custom **Tri-Tap Pitch Shifter** (3 overlapping raised-cosine windows + 4-point Catmull-Rom cubic interpolation + vocal articulation EQ) for smooth, jitter-free pitch shifting.
- **Robot** — dual harmonic comb resonators (115 Hz / 230 Hz) with a dry consonant clarity path (`> 2.8 kHz`) so every word stays intelligible.
- **Radio** — 4th-order 300–3400 Hz communication bandpass + fast walkie-talkie AGC + 1.65 kHz presence peak.
- **Echo** — band-limited stereo ping-pong delay (210 ms / 285 ms).
- **Cave** — 24 ms pre-delay + 220 Hz input HPF + 4-comb / 3-allpass stereo reverb tank.
- **Distortion** — asymmetric warm overdrive blended with 18% dry signal for aggressive yet understandable speech.

### 4. Smart Soundboard & Anti-Cheat-Safe Global Hotkeys
- **Drag & drop** or pick `WAV`, `MP3`, `OGG`, and `FLAC` files directly onto the soundboard grid, with instant search, per-pad volume, and playback modes (*Stop if pressed again*, *Overlap*, *Loop*).
- **Compact 16-bit PCM (`Arc<[PcmFrame]>`)** + chunked streaming resampler cuts soundboard memory in half.
- **Smart On-Demand Cache:** Short SFX (`≤ 8 MB`) stay preloaded in RAM for **0 ms** instant triggers; massive long tracks (`> 8 MB`, e.g., full DJ mixtapes) load asynchronously on demand and automatically release RAM 12 seconds after stopping.
- **Global Hotkeys** for sound pads, **Stop All**, **Push-to-Talk**, and **Push-to-Mute** using official Windows `RegisterHotKey` (no hooks or game injection — safe with anti-cheat).

### 5. Thoughtful Everyday Polish
- **Bilingual UI:** English (default) & Bahasa Indonesia live toggle without restart.
- **Dark, Light, & Follow Windows** themes, **System Tray** background mode, **Launch at Windows startup**, **3 Buffer Modes** (*Low Latency*, *Balanced*, *Potato PC Safe*), and a built-in **4-second OUT 2 loopback preview test**.

---

## Pure-Rust Architecture

```mermaid
flowchart LR
    MIC["IN 1: Mic (WASAPI)"] --> RES1["Adaptive Cubic Resampler"]
    RES1 --> DSP["rizuka-dsp\n4-Mode NC + 8 Voice FX"]
    APPS["IN 2: Per-App Loopback"] --> MIX
    SB["rizuka-soundboard\n16-bit PCM + On-Demand Cache"] --> MIX
    DSP --> MIX["rizuka-engine\nLock-Free 4-Slot Mixer (48 kHz)"]
    MIX --> OUT1["OUT 1: Headset Monitor"]
    MIX --> OUT2["OUT 2: Virtual Mic (VB-Cable)"]
    UI["rizuka (egui/eframe)\nZero-Lock Atomic UI + Hotkeys"] -. atomics & rtrb .-> MIX
```

| Crate | Role | Key Engineering Details |
|---|---|---|
| [`crates/engine`](crates/engine) | Audio I/O & Mixer | WASAPI capture/render, Windows Process Loopback, MMCSS Pro Audio threads, adaptive `rubato` cubic drift resampler, calibrated perceptual gain curves |
| [`crates/dsp`](crates/dsp) | Real-Time Voice DSP | Zero-allocation `MicDspChain`, phase-aligned `nnnoiseless` RNNoise, Tri-Tap cubic pitch shifter, biquad filters & stereo reverb |
| [`crates/soundboard`](crates/soundboard) | Decoder & Pad Player | `symphonia` streaming decoder, 4-byte stereo `PcmFrame`, lock-free `rtrb` command/GC queues & atomic play-state |
| [`crates/app`](crates/app) | Native Desktop UI | `eframe`/`egui` zero-lock render loop, async boot, setup wizard, settings, modals, tray icon, global hotkeys, TOML config |

---

## System Requirements

- **Windows 10 version 2004 (Build 19041) or newer**, or **Windows 11** (64-bit).
  *(On older Windows 10 builds, per-app capture `IN 2` is disabled automatically while all other slots keep working.)*
- **VB-Audio Virtual Cable** (free) for the Virtual Mic (`OUT 2`) device:
  - Official download: https://vb-audio.com/Cable/
  - *Note: VB-Cable is intentionally not bundled to respect VB-Audio's license.*

---

## Installation

### 1. Install VB-Audio Virtual Cable (One-Time Setup)
1. Download **VBCABLE_Driver_Pack** for Windows from https://vb-audio.com/Cable/.
2. Extract the `.zip` archive.
3. Right-click **`VBCABLE_Setup_x64.exe`** → **Run as administrator** → click **Install Driver**.
4. **Restart** Windows so *CABLE Input* and *CABLE Output* appear in Windows audio settings.

### 2. Download & Run Rizuka
Go to the [**Releases**](https://github.com/YuEx-DEV/rizuka/releases) page and choose either:
- **Installer (Recommended):** Download `Rizuka-Setup-0.1.0.exe` and follow the installer steps.
- **Portable (No Install):** Download `Rizuka-Portable-0.1.0.zip`, extract anywhere, and run `Rizuka.exe`.

On first launch, the built-in **First-Time Setup Wizard** walks you through selecting your mic, monitor headset, checking VB-Cable, and picking apps.

---

## Quick Setup for Discord, OBS, Zoom & Google Meet

Keep Rizuka running (minimized or in the System Tray), then select **`CABLE Output (VB-Audio Virtual Cable)`** as your microphone:

- **Discord:** *User Settings → Voice & Video → Input Device:* `CABLE Output (VB-Audio Virtual Cable)`. Keep *Output Device* on your normal headset. *(Tip: Turn off Discord's Krisp/Noise Suppression when using Rizuka's Noise Cancelling so music and soundboard clips aren't cut off.)*
- **OBS Studio:** *Settings → Audio → Mic/Auxiliary Audio:* `CABLE Output (VB-Audio Virtual Cable)`.
- **Zoom / Google Meet:** Choose `CABLE Output (VB-Audio Virtual Cable)` as your Microphone and keep your regular headset as Speaker.

---

## Building from Source

Requires Rust (stable, `x86_64-pc-windows-msvc`) and Visual Studio C++ Build Tools:

```powershell
git clone https://github.com/YuEx-DEV/rizuka.git
cd rizuka

# Run strict clippy checks and all 34 unit tests
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Build optimized release binary -> target\release\Rizuka.exe
cargo build --release --bin Rizuka

# Optional: run built-in latency + live hardware + soak benchmark
.\target\release\Rizuka.exe --bench
```

---

## Troubleshooting

- **No sound in Discord / OBS / Zoom:** Verify VB-Cable is installed (and Windows was restarted), check that **Panic** (`Virtual mic`) and **Mute** (`Mic`) aren't active in Rizuka, and make sure Discord uses **`CABLE Output`** (not *CABLE Input*).
- **Friends hear their own echo:** Do not select **Discord**, **Zoom**, **Teams**, or **WhatsApp** inside Rizuka's **Apps (`IN 2`)** picker.
- **Crackling or audio dropouts on older PCs:** Open **Settings → Buffer Mode** and switch to **Potato PC Safe**.
- **USB mic/headset unplugged and reconnected:** Rizuka auto-reconnects; you can also click **Settings → Refresh devices**.
- **Reporting an issue:** Open **Settings → Open Log Folder** (`%APPDATA%\Rizuka\log.txt`) and attach the log to a GitHub Issue.

---

## License & Credits

- Source code is licensed under the [MIT License](LICENSE).
- All third-party Rust crates and assets (including the **Geist** font under SIL OFL 1.1) are documented in [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md).
- Built-in soundboard samples (**CC0 1.0 / Public Domain**) are credited in [assets/sounds/CREDITS.md](assets/sounds/CREDITS.md).
- Want to contribute? Read [CONTRIBUTING.md](CONTRIBUTING.md).

---

**Created by Rizu / Yuuka**
