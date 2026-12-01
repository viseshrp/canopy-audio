# CLAUDE.md — Canopy Audio

## Project Rules

1. **Clean-Room Boundaries**: Never include proprietary brand strings, icons, firmware binaries, or personal device identifiers (MAC addresses, serial numbers) in source code, fixtures, or documentation.
2. **Supported Platforms Only**: Canopy Audio targets **Windows (`x64`) and macOS (`arm64` & `x64`) only**. Do not add Linux or other OS targets, runners, or packaging jobs.
3. **Protocol Fidelity**: Keep `src/shared/types.ts` and `crates/mdr-core/src/types.rs` strictly aligned. All MDR wire protocol code lives in `crates/mdr-core` with golden-vector tests in `crates/mdr-core/tests/golden_vectors.rs`.
4. **Hardware Safety**:
   - Firmware update endpoints (`FOTA` / flash write) must remain strictly read-only.
   - Destructive or disruptive actions (`setMultipointEnabled`, `powerOffHeadphones`, `startNcOptimizer`, `resetAllToDefaults`) must always pass through native `<dialog>` confirmation flows in the UI and explicit confirmation flags in the backend.
5. **Platform Transports**:
   - Windows Bluetooth RFCOMM uses `AF_BTH` / `BTHPROTO_RFCOMM` with `#[repr(C, packed)]` 30-byte `SockAddrBth` (never default C alignment).
   - macOS uses `IOBluetooth.framework` (Bluetooth Classic RFCOMM, never CoreBluetooth) with an active `CFRunLoop` and Swift target triples matching `CARGO_CFG_TARGET_ARCH`.
6. **Git Workflow**:
   - No pull requests — always commit and push directly to `main`.
7. **Verification**:
   - Always run `cargo test --workspace --locked`, `npm run typecheck`, and `npm run build` before committing.
