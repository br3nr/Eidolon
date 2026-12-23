# Eidolon

An ultra-fast, full-replacement Rust e-reader OS/UI built for the **Kobo Sage** (`N778`, Allwinner B300, 8" `1440×1920` E Ink Carta 1200, MPP 2.0 stylus) styled with a calm **Paper & Ink editorial stationery** design system (generous paper margins, 1px graphite hairlines, Newsreader serif titles & prose, Atkinson Hyperlegible calm UI controls, and quiet tabular numerals).

Eidolon shuts down Kobo's stock `nickel` Qt stack on launch, drives the Allwinner Sunxi EPDC directly via `FBInk` with explicit waveform routing (`A2`/`DU` for menus & live stylus ink, partial `GL16` for page turns, periodic `GC16` clear), and pre-renders upcoming book & manga pages in RAM.

## Features Implemented (Phases 0–5)

* **Home Library Gallery (`eidolon-library` + `eidolon-ui`):** Instant cold boot from SQLite cache + background incremental `/mnt/onboard` scanner, EPUB & CBZ cover extraction into pre-dithered raw `.gray8` thumbnails, Covers & Index ledger views, shelves, sorting, live on-screen QWERTY search, Book Detail colophon sheet, and Device Controls vellum sheet (frontlight, ComfortLight warmth, Wi-Fi, auto-sleep timer, Clear screen, Rest/Sleep, Return to Nickel).
* **Ultra-Fast Reader + Embedded KCC-Style Manga Engine (`eidolon-reader`):** Real EPUB spine/TOC parser & deterministic Newsreader serif paginator, `N±1` sliding-window grayscale bitmap cache, paper-strip Reader HUD, Contents & Bookmarks drawer, inline MPP 2.0 stylus margin annotations persisted in SQLite, plus native CBZ manga processing (white-margin auto-crop, RTL/LTR double-page spread splitting, gamma LUT, 1440×1920 scaling, Floyd-Steinberg 4-bit & Atkinson 1-bit dithering).
* **MPP 2.0 Stylus Notes Studio (`eidolon-notes`):** Persistent SQLite vector notebooks with Notebook Picker & `+ New Notebook`, multi-page navigation, 5 fine-stationery templates (`Grid`, `Dots`, `Ruled`, `Margin`, `Blank`), Fine/Pen/Brush/Eraser tools with direct `FastA2` dirty-rect ink blitting, Undo/Clear, and clean `.svg` export to `/mnt/onboard/EidolonNotes/`.
* **OPDS 1.2 & Stremio-Style HTTP Addons (`eidolon-addons`):** Protocol-driven OPDS 1.2 Atom XML parser + stateless `manifest.json` HTTP JSON catalog client with streaming downloads auto-indexed into the library.
* **Daily-Driver Polish (`eidolon-app` + `eidolon-kobo`):** Persistent `settings.json`, Book-Cover Sleep Screen, magnetic cover `SW_LID` & power-button deep suspend/wake with frontlight save/restore, idle auto-sleep & Wi-Fi battery auto-sleep, Elan portrait touch calibration, and Wi-Fi SSH dev-deploy (`scripts/deploy-ssh.sh`).
* **Tools Specimen & macOS Simulator (`eidolon-kobo` + `eidolon-sim`):** Live on-device `A2`/`DU`/`GL16`/`GC16` latency specimen + Touch Crosshair Calibration Pad, plus a headless `1440×1920` PNG snapshot simulator on macOS.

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

# Or deploy directly over Wi-Fi SSH
./scripts/deploy-ssh.sh root@<kobo-ip>
```
