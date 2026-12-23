# Eidolon — Kobo Sage Replacement UI Roadmap

**Target Hardware:** Kobo Sage (`N778` / ID `383`) — Allwinner B300 (quad-core Cortex-A53 @ 1.8 GHz, 1 GB RAM, 32 GB storage), 8" E Ink Carta 1200 (`1440×1920`, 300 PPI), physical page buttons, capacitive touch, MPP 2.0 active stylus, Linux `4.9.56` (`armhf` userland).

**Core Goal:** A full-replacement, ultra-snappy native e-reader OS/UI written in **Rust** (cross-compiled to static `armv7-unknown-linux-musleabihf` via `cargo-zigbuild` + Zig) that shuts down Kobo's stock `nickel` Qt stack and drives the e-ink panel directly for near-instant menus, page turns, manga viewing, stylus note-taking, and Stremio-style catalog plugins.

---

## Architecture Foundations

* **Dual-Backend HAL (`kobo` + `sim`):**
  * **`eidolon-kobo`:** `FBInk` C FFI for Allwinner Sunxi EPDC refresh control (`A2`/`DU` fast monochrome, partial `GL16`/`GC16`, full flash), Linux `evdev` (`/dev/input/event*`) for touch, physical buttons, and MPP 2.0 stylus, plus sysfs control for frontlight, warmth, Wi-Fi, battery, and sleep.
  * **`eidolon-sim`:** Native macOS desktop & headless `1440×1920` 8-bit grayscale renderer that outputs PNG frames and simulates e-ink waveforms/dirty-rects—allowing fast autonomous development and visual verification without needing the Kobo plugged in.
* **Why It Will Feel Ultra-Fast:**
  * Stop Kobo's stock `nickel` stack completely on launch (and cleanly restore it on exit/crash).
  * **Waveform routing per interaction:** `A2`/`DU` (~100 ms) for menu taps, highlights, toggles, and live stylus strokes; partial `GL16`/`GC16` dirty-rect updates for text page turns; full flash only every *N* pages or on gesture.
  * **Aggressive lookahead caching:** Pre-render pages `N-1`, `N`, `N+1`, `N+2` as raw `1440×1920` grayscale bitmaps on a background thread so page turns are a `memcpy` + EPDC ioctl.
  * **Pre-dithered raw cover thumbnails + SQLite index** so library gallery paging never decodes JPEGs on the fly.

---

## Phased Roadmap

### Phase 0 — Toolchain, Dual-Backend Core & Safe Kobo Harness ✅
* Set up Cargo workspace (`eidolon-hal`, `eidolon-gfx`, `eidolon-sim`, `eidolon-kobo`, `eidolon-app`).
* Build a safe **NickelMenu launcher** (`launch.sh` + `nickel.sh`) that stops `nickel`, locks Sunxi Portrait orientation, launches `eidolon`, and restores `nickel` cleanly on exit.
* Live **Hardware Bench** screen verifying `A2`/`DU`/`GL16`/`GC16` partial updates and `/dev/input/event*` touch, page button, and MPP 2.0 stylus mappings.

### Phase 1 — Ultra-Fast Paper & Ink UI Shell & Library Gallery ✅
* Full-replacement **Paper & Ink editorial stationery** UI (generous paper whitespace, 1px graphite hairlines, Newsreader serif titles & prose, Atkinson Hyperlegible calm UI controls, JetBrains Mono tabular numerals, composable `crates/eidolon-ui/src/components/`).
* Covers & Index ledger views, shelves (`All`, `Reading`, `Books`, `Manga`), sorting, live on-screen search keyboard, Book Detail colophon sheet, and Device Controls vellum sheet (frontlight, ComfortLight warmth, Wi-Fi, auto-sleep, Clear screen, Rest/Sleep, Return to Nickel).
* SQLite metadata store + instant boot from cache with background `/mnt/onboard` scanning and pre-dithered raw `.gray8` thumbnails for EPUB & CBZ.

### Phase 2 — Blazing-Fast Reader Engine (Books + Embedded Manga Pipeline) ✅
* **EPUB & Text Reader (`eidolon-reader`):** Real EPUB spine/TOC parser, deterministic Newsreader serif paginator, paper-strip Reader HUD & Contents/Bookmarks drawer, font size & margin controls, and `N±1` lookahead bitmap caching with automatic progress persistence.
* **Embedded KCC-Style Manga Engine (`eidolon-reader::manga`):** Native Rust CBZ pipeline with natural numeric sorting, white-margin auto-crop, RTL/LTR double-page spread detection & splitting, precomputed gamma LUT, `1440×1920` resize, Floyd-Steinberg 4-bit & Atkinson 1-bit dithering, and background lookahead pre-processing.

### Phase 3 — Low-Latency Stylus Note-Taking Studio ✅
* **Vector Notes Studio (`eidolon-notes`):** Persistent SQLite notebooks with Notebook Picker & `+ New Notebook`, and compact binary pressure-sensitive stroke storage (`6 bytes/pt`).
* Direct-to-framebuffer `FastA2` stroke blitting inside minimal dirty bounding boxes, automatic MPP 2.0 eraser support, 5 fine-stationery templates (`Grid`, `Dots`, `Ruled`, `Margin`, `Blank`), Fine/Pen/Brush/Eraser tools, multi-page navigation, Undo/Clear, and clean `.svg` export.

### Phase 4 — Stremio-Style Provider Addons & OPDS ✅
* **OPDS 1.2 & HTTP Addon Engine (`eidolon-addons`):** Built-in OPDS 1.2 Atom XML feed parser plus stateless Stremio-style `manifest.json` HTTP JSON protocol (`docs/addon-protocol.md`) powered by pure-Rust `ureq` + `rustls`.
* Interactive **Catalogs** ledger with persistent `addons.json` registry and one-tap streaming download + automatic SQLite library indexing.

### Phase 5 — Daily-Driver Polish ✅
* **Book-Cover Sleep Screen & Power Management:** Double-hairline framed sleep cover with current book artwork & progress, magnetic cover (`SW_LID`) & power-button deep suspend/wake with frontlight power-down/restore, configurable idle auto-sleep timer, and Wi-Fi battery auto-sleep.
* **Bookmarks & Inline Stylus Margin Annotations:** SQLite per-book bookmarks with subtle ribbon marker and Contents drawer tab, plus live `FastA2` MPP 2.0 stylus ink written directly on EPUB & CBZ pages and persisted in `notes.db`.
* **Persistent Settings & Dev Ergonomics:** `settings.json` persistence, Kobo Sage Elan touch swap/mirror calibration + Touch Crosshair Calibration Pad, `launch.sh` session log rotation, and Wi-Fi SSH dev-deploy (`scripts/deploy-ssh.sh`).
* *Future optional follow-on:* Native PDF rasterizer (MuPDF C FFI) and optional boot-direct mode once battle-tested via NickelMenu.
