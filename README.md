# Canopy Audio

[![CI (Windows & macOS)](https://github.com/viseshrp/canopy-audio/actions/workflows/ci.yml/badge.svg)](https://github.com/viseshrp/canopy-audio/actions/workflows/ci.yml)
[![Release (Windows & macOS)](https://github.com/viseshrp/canopy-audio/actions/workflows/release.yml/badge.svg)](https://github.com/viseshrp/canopy-audio/actions/workflows/release.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-teal.svg)](LICENSE)

A clean-room, native **Windows & macOS** desktop studio control center for Bluetooth wireless headphones implementing the MDR v1 (`0x7000`) RFCOMM control protocol — built with **Electron 45**, **React 19 + TypeScript**, and a pure-**Rust** native engine sidecar (`canopy-engine`).

> **Supported Platforms:** Windows 10/11 (`x64`) and macOS 13+ (`arm64` Apple Silicon & `x64` Intel). No other operating systems are targeted.

## Highlights

- **Acoustic & Noise Control:** Noise Canceling (ANC Full), Wind Noise Reduction, 20-step Ambient Sound Control with Focus on Voice, DSEE Extreme upscaling with live DSP indicator, Bluetooth Connection Quality priority, and NC Optimizer status & calibration trigger.
- **Equalizer Studio:** Interactive 6-band frequency curve, 12 hardware presets (`Off`, `Bright`, `Excited`, `Mellow`, `Relaxed`, `Vocal`, `Treble Boost`, `Bass Boost`, `Speech`, `Manual`, `Custom 1`, `Custom 2`), 14 curated custom studio curves (Audiophile, Music Genres, Gaming & Cinema, Voice & Focus) with curve previews, verified 2-step `0xFF` custom band persistence, plus unlimited saved custom profiles with JSON import/export.
- **System & Smart Listening:** Speak-to-Chat with sensitivity, voice focus, and timeout tuning; CUSTOM button remapping; Touch Panel lock; Wear Detection auto-pause; Auto Power Off; Voice Guidance toggle & read-only language readout; guarded Multipoint toggle, Factory Settings Reset, and Remote Power Off.
- **Desktop Media & Volume Dock:** Live Windows SMTC track/artist/player sync (with MDR AVRCP fallback), play/pause/skip controls, and smooth serialized WASAPI endpoint volume control.
- **Advanced Mode (Behind a Clean Toggle):**
  - **HFP Audio Degradation Guard:** Real-time Windows WASAPI / macOS CoreAudio monitoring identifying exact processes capturing the headset microphone and dropping A2DP Stereo audio to 16 kHz HFP Mono.
  - **Desktop Automation & Global Hotkeys:** Automatically switch to Ambient Sound during voice calls and restore ANC when calls end, plus system-wide keyboard shortcuts.
  - **Wire Protocol & Diagnostics:** Real-time Table 1 (`0x0C`) and Table 2 (`0x0E`) TX/RX frame inspector, Bluetooth pairing mode trigger with hardware readback, passive BLE `0x012D` RSSI proximity correlation, read-only firmware metadata, and anonymized JSON export.

## Architecture

- [`crates/mdr-core`](crates/mdr-core): Pure Rust MDR v1 protocol engine (byte-stuffed framing, checksums, Table 1 & Table 2 codecs, alert confirmation handling, async Stop-and-Wait ARQ session). Zero OS dependencies, backed by golden wire-frame test vectors.
- [`crates/os-bridge`](crates/os-bridge): Native platform bridge — Windows Winsock2 `AF_BTH` RFCOMM + WASAPI Audio Guard & volume worker + WinRT SMTC & BLE advertisement watcher; macOS `IOBluetooth.framework` + CoreAudio Swift FFI bridge.
- [`crates/canopy-engine`](crates/canopy-engine): Standalone native Rust sidecar speaking line-delimited JSON-RPC over stdin/stdout to Electron, managing automation rules and local JSON persistence.
- [`electron/`](electron) & [`src/`](src): Frameless Electron 45 desktop shell (system tray, global shortcuts, theme-synced title bar) + React 19 / TypeScript studio interface with automatic Light/Dark themes.

## Development (Windows & macOS)

### Prerequisites
- **Node.js 22+** and **npm**
- **Rust 1.85+** (`rustup` / `cargo`)
- On macOS: Xcode Command Line Tools (`swiftc`, `IOBluetooth`, `CoreAudio`)

### Build & Run Locally

```bash
npm ci
cargo test --workspace --locked
cargo build --release --locked -p canopy-engine
npm run build
npm run electron
```

To inspect the UI without hardware connected, launch Vite dev mode and open `http://localhost:1420/?data=demo`:

```bash
npm run dev
```

### Local Packaging

```bash
# Windows (x64 unpacked / NSIS installer + portable zip)
npm run pack:win
npm run dist:win

# macOS (Apple Silicon / Intel DMG + zip)
npm run dist:mac:arm64
npm run dist:mac:x64
```

## CI/CD & GitHub-Only Releases

This repository uses GitHub Actions exclusively for **Windows and macOS** (no Linux or other OS jobs):

- **CI ([`.github/workflows/ci.yml`](.github/workflows/ci.yml)):** Runs on every push to `main` across `windows-latest` and `macos-15` — executes TypeScript checks, Vite production builds, Rust workspace tests, native `canopy-engine` startup smoke tests (plus `x86_64-apple-darwin` cross-build verification), and Electron packaging dry-runs.
- **GitHub-Only Releases ([`.github/workflows/release.yml`](.github/workflows/release.yml)):** Builds Windows (`x64` NSIS `.exe` + portable `.zip`) and macOS (`arm64` & `x64` `.dmg` + `.zip`) plus `SHA256SUMS.txt` and publishes exclusively to **GitHub Releases**.
  - Trigger automatically by pushing a tag (`git tag v0.1.0 && git push origin v0.1.0`), or
  - Trigger manually from **Actions → Release (Windows & macOS) → Run workflow** with a version tag (e.g., `v0.1.0`).

## Safety & Clean-Room Notice

- Firmware and voice-pack flashing (`FOTA`) are strictly disabled and read-only — Canopy Audio never writes to headphone flash memory.
- Clean-room original implementation with no bundled proprietary code, third-party brand assets, or hardcoded device identifiers. Model names and metadata are read dynamically from connected hardware.
- Licensed under the [MIT License](LICENSE).
