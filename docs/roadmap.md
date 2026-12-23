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

### Phase 0 — Toolchain, Dual-Backend Core & Safe Kobo Harness
* Set up Cargo workspace:
  * `crates/eidolon-gfx` — `1440×1920` 8-bit grayscale canvas, dirty-rect tracking, fast text rasterizer (`fontdue`), UI primitives, and Floyd-Steinberg/Atkinson dithering.
  * `crates/eidolon-hal` — `Display`, `Input`, and `System` traits shared by Kobo and Mac simulator.
  * `crates/eidolon-sim` — Headless PNG snapshot runner + interactive macOS preview window.
  * `crates/eidolon-kobo` — `FBInk` bindings + `evdev` input reader + sysfs helpers (cross-compiled with `cargo-zigbuild`).
  * `crates/eidolon-app` — Main event loop, state machine, and screen router.
* Build a safe **NickelMenu launcher** (`launch.sh`) that pauses/stops `nickel`, launches `eidolon`, and always restarts `nickel` on exit or crash (plus optional Wi-Fi SSH dev mode).
* **Milestone check:** Run a live hardware probe & fast-refresh benchmark on the Kobo Sage verifying Sunxi EPDC waveforms (`A2`/`DU`/`GL16`/`GC16`) and logging exact `/dev/input/event*` mappings for touch, page buttons, and MPP stylus.

### Phase 1 — Ultra-Fast UI Shell & Library Gallery
* Full-replacement home interface: cover grid & compact list views, shelves/collections, recently read, reading progress indicators, instant search/filter.
* Snappy top/bottom quick drawer (frontlight brightness, warm light, Wi-Fi toggle, battery, manual full-refresh, return to Nickel / sleep).
* SQLite metadata store scanning `/mnt/onboard` for EPUB, CBZ, and PDF files, extracting covers, and caching raw pre-dithered thumbnails.
* Menu clicks and navigation strictly driven with dirty-rect `DU`/`A2` updates.

### Phase 2 — Blazing-Fast Reader Engine (Books + Embedded Manga Pipeline)
* **EPUB & Document Reader:** Fast layout/pagination engine with customizable fonts, margins, line height, instant chapter/TOC jump, bookmarks, text highlights, and background `N±1` page pre-rendering.
* **Embedded KCC-Style Manga Engine (CBZ/CBR/PDF):** Native Rust image pipeline built directly into the reader:
  * Auto-crop white borders and margins.
  * Automatic double-page spread detection & splitting with RTL (manga) / LTR (comic) reading order.
  * Contrast/gamma stretch, Lanczos resize to native `1440×1920`, and 4-bit grayscale dithering.
  * Multi-core lookahead cache (pre-processing next 2–3 pages on the Sage's quad-core A53) + optional background batch pre-processor.

### Phase 3 — Low-Latency Stylus Note-Taking Studio
* Dedicated high-priority input thread reading Kobo Sage **MPP 2.0** stylus `evdev` events (coordinates, pressure, tilt, side/eraser button) with capacitive palm rejection.
* Direct-to-framebuffer monochrome (`DU`/`A2`) stroke blitting inside minimal dirty bounding boxes for paper-like ink latency.
* Notebooks with page templates (blank, lined, dot grid, grid), pen/highlighter/eraser tools, vector polyline storage in SQLite, and clean export to SVG/PDF.
* Margin & inline stylus annotations directly on top of EPUB/PDF/manga pages.

### Phase 4 — Stremio-Style Provider Addons & OPDS
* **Built-in OPDS (1.2 / 2.0) Client:** Browse, search, and download directly from standard catalogs (Calibre-Web, Komga, Kavita, Standard Ebooks, Project Gutenberg, etc.).
* **Eidolon Addon Protocol (Stremio-inspired):** Content-agnostic, stateless HTTP JSON addon spec where users paste a provider's `manifest.json` URL:
  * Standard endpoints: `/manifest.json`, `/catalog`, `/search`, `/meta`, and `/download`.
  * Works for indie/OC distribution feeds, self-hosted bridges, or community catalogs while keeping the core reader strictly protocol-driven, lightweight, and clean.
* Asynchronous download manager with progress bar that drops completed EPUB/CBZ/PDF files directly into the SQLite library index (and triggers thumbnail / optional manga processing automatically).

### Phase 5 — Daily-Driver Polish
* Power management: cover-art sleep screen, deep suspend/wake on power button or magnetic cover sensor, auto-sleep timer, and Wi-Fi power saving.
* One-tap USB storage mode and crash-recovery watchdog back to `nickel`.
* Optional boot-into-Eidolon mode (only once thoroughly battle-tested via NickelMenu).
