# Eidolon

An ultra-fast, full-replacement Rust e-reader OS/UI built for the **Kobo Sage** (`N778`, Allwinner B300, 8" `1440×1920` E Ink Carta 1200, MPP 2.0 stylus) styled with the **shadcn Lyra** monochrome e-ink design system (`0px` sharp boxy geometry, JetBrains Mono UI chrome, Atkinson Hyperlegible reading copy).

Eidolon shuts down Kobo's stock `nickel` Qt stack on launch, drives the Allwinner Sunxi EPDC directly via `FBInk` with explicit waveform routing (`A2`/`DU` for menus & live stylus ink, partial `GL16` for page turns, periodic `GC16` clear), and pre-renders upcoming book & manga pages in RAM.

## Features Implemented (Phases 0–4)

* **Home Library Gallery (`eidolon-library` + `eidolon-ui`):** Instant cold boot from SQLite cache + background incremental `/mnt/onboard` scanner, EPUB & CBZ cover extraction into pre-dithered raw `.gray8` thumbnails, Grid/List views, shelves, sorting, live on-screen QWERTY search, and Quick Controls drawer (frontlight, warmth, Wi-Fi, Full Flash, Sleep, Exit -> Nickel).
* **Ultra-Fast Reader + Embedded KCC-Style Manga Engine (`eidolon-reader`):** Real EPUB spine/TOC parser & deterministic paginator, `N±1` sliding-window grayscale bitmap cache, Lyra HUD & TOC jump drawer, plus native CBZ manga processing (white-margin auto-crop, RTL/LTR double-page spread splitting, gamma LUT, 1440×1920 scaling, Floyd-Steinberg 4-bit & Atkinson 1-bit dithering).
* **MPP 2.0 Stylus Notes Studio (`eidolon-notes`):** Persistent SQLite vector notebooks, multi-page navigation, 5 templates (`Cornell`, `DotGrid`, `Ruled`, `Grid`, `Blank`), pen/marker/eraser tools with direct `FastA2` dirty-rect ink blitting, Undo/Clear, and clean `.svg` export to `/mnt/onboard/EidolonNotes/`.
* **OPDS 1.2 & Stremio-Style HTTP Addons (`eidolon-addons`):** Protocol-driven OPDS 1.2 Atom XML parser + stateless `manifest.json` HTTP JSON catalog client with streaming downloads auto-indexed into the library.
* **Hardware Probe & macOS Simulator (`eidolon-kobo` + `eidolon-sim`):** Live on-device `A2`/`DU`/`GL16`/`GC16` latency benchmark + `evdev` diagnostic screen, plus a headless `1440×1920` PNG snapshot simulator on macOS.

## Documentation

* [Roadmap](docs/roadmap.md) — Phased implementation plan & status.
* [Engineering Guide](docs/engineering-guide.md) — Repository layout, crate boundaries, and commit conventions.
* [Kobo Sage Hardware Reference](docs/hardware-sage.md) — Device specs, Sunxi EPDC quirks, and safe NickelMenu launch.
* [Addon Protocol](docs/addon-protocol.md) — `addons.json` setup, OPDS 1.2, and Stremio-style `manifest.json` spec.
* [Inspiration Notes](docs/tj-fast-kindle.md) — Notes on TJ DeVries' fast custom Kindle demo.

## Build, Test & Deploy

```bash
# Run all unit & integration tests on macOS
cargo test --workspace

# Render 1440x1920 grayscale simulator PNG snapshots to out/snapshots/
cargo run --bin eidolon -- --sim-snapshots out/snapshots

# Cross-compile static ARMv7 musl binary for Kobo Sage
./scripts/build-kobo.sh

# Deploy safely to connected Kobo Sage via NickelMenu (COPYFILE_DISABLE=1)
./scripts/deploy-usb.sh
```
