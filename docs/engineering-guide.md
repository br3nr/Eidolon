# Eidolon Engineering Guide

This document defines the repository layout, crate boundaries, commit conventions, and development workflow for **Eidolon**.

---

## 1. Repository Structure

```text
Eidolon/
├── Cargo.toml                 # Workspace manifest & shared dependency versions
├── Cargo.lock                 # Committed for reproducible macOS & Kobo ARM builds
├── rustfmt.toml               # Rust formatting configuration
├── .gitignore                 # Ignores build artifacts, macOS junk, local device dumps
├── README.md                  # Overview, architecture summary, quickstart commands
├── docs/
│   ├── roadmap.md             # Phased feature roadmap (Phases 0–5)
│   ├── engineering-guide.md   # This document
│   ├── hardware-sage.md       # Kobo Sage (N778) kernel/EPDC/evdev notes
│   └── tj-fast-kindle.md      # Inspiration notes
├── crates/
│   ├── eidolon-gfx/           # Pure-Rust 1440×1920 8-bit grayscale canvas, dirty rects,
│   │                          # font rasterizer, dithering, UI primitives (no OS deps)
│   ├── eidolon-hal/           # Platform traits: Display, Input, System, RefreshMode
│   ├── eidolon-library/       # SQLite index, scanner (EPUB/CBZ/PDF), metadata & thumbnail cache
│   ├── eidolon-reader/        # (Phase 2) EPUB/PDF layout, KCC-style manga pipeline, lookahead
│   ├── eidolon-notes/         # (Phase 3) MPP 2.0 stylus strokes, templates, vector export
│   ├── eidolon-addons/        # (Phase 4) OPDS client + Stremio-style manifest.json addons
│   ├── eidolon-ui/            # Screen router, gallery, drawers, menus, shared UI logic
│   ├── eidolon-sim/           # macOS headless PNG snapshotter & interactive desktop simulator
│   ├── eidolon-kobo/          # Kobo Sage backend: FBInk FFI, Linux evdev, sysfs controls
│   └── eidolon-app/           # Main executable (selects `sim` or `kobo` backend)
├── kobo/                      # On-device NickelMenu & safe launcher scripts
│   ├── nm/eidolon             # NickelMenu entry
│   └── eidolon/launch.sh      # Stops nickel safely, runs eidolon, restores nickel on exit
├── assets/
│   └── fonts/                 # Bundled open-source fonts for crisp e-ink typography
├── vendor/                    # Vendored C libraries (e.g., FBInk) for offline ARM builds
├── scripts/
│   ├── build-kobo.sh          # Cross-compile static ARMv7 musl binary via cargo-zigbuild
│   ├── deploy-usb.sh          # Deploy to /Volumes/KOBOeReader with COPYFILE_DISABLE=1
│   └── deploy-ssh.sh          # Deploy & restart over Wi-Fi SSH
└── tests/
    └── fixtures/              # Small sample EPUB/CBZ assets for automated tests
```

---

## 2. Crate Boundaries & Architecture Rules

1. **Strict Dependency DAG:**
   * `eidolon-gfx` and `eidolon-hal` must remain **platform-agnostic** (zero Linux/Kobo syscalls) so the entire core builds and tests natively on macOS in milliseconds.
   * `eidolon-ui`, `eidolon-library`, `eidolon-reader`, `eidolon-notes`, and `eidolon-addons` depend only on `eidolon-gfx` and `eidolon-hal`—never on `eidolon-kobo`.
   * Only `eidolon-kobo` touches `/dev/fb0`, `FBInk`, `/dev/input/event*`, or `/sys/class/*`.
2. **Explicit E-Ink Refresh Discipline:**
   * Every UI render pass tracks **dirty rectangles** and declares an explicit `RefreshMode`:
     * `FastMono` (`A2`/`DU`): menu clicks, toggles, highlights, live stylus strokes.
     * `PartialGray` (`GL16`): text page turns and partial UI cards.
     * `FullClear` (`GC16`): periodic ghosting clear or manual refresh.
   * Full-screen redraws during menu navigation are treated as performance bugs.
3. **Safe On-Device Execution:**
   * Never modify Kobo boot scripts during development. Always launch via NickelMenu (`launch.sh`) with a `trap` / watchdog that restarts `nickel` cleanly on exit or crash.
   * Always deploy to Kobo's FAT32 volume with `COPYFILE_DISABLE=1` to avoid macOS `._*` AppleDouble clutter.

---

## 3. Commit Conventions

Eidolon uses **Conventional Commits**:

```text
<type>(<scope>): <imperative lowercase summary>
```

* **Types:**
  * `feat` — new user-facing capability or hardware support
  * `fix` — bug fix
  * `perf` — latency, refresh speed, memory, or rendering optimization
  * `refactor` — internal restructuring without behavior change
  * `docs` — documentation, roadmaps, hardware notes
  * `build` — Cargo workspace, cross-compilation, vendored deps
  * `test` — unit, integration, or visual snapshot tests
  * `chore` — repo hygiene, scripts, formatting
* **Scopes:** `repo`, `docs`, `gfx`, `hal`, `library`, `reader`, `manga`, `notes`, `addons`, `ui`, `sim`, `kobo`, `app`, `deploy`

### Commit Hygiene Rules
* **Small & atomic:** One coherent logical change per commit (e.g., separate scaffolding, graphics primitives, library indexer, UI screens, and Kobo HAL).
* **Always green:** Run `cargo test` (and ARM cross-check once `eidolon-kobo` is wired) before committing.
* **No accidental blobs:** Keep generated simulator screenshots (`out/`), Rust `target/`, and macOS metadata out of git via `.gitignore`.
* **Never force-push `main`.**

---

## 4. Development & Verification Loop

1. **Fast local loop (macOS):** Implement features against `eidolon-hal`, run `cargo test`, and generate `1440×1920` grayscale PNG snapshots via `eidolon-sim` to visually verify layout, typography, contrast, and dirty rects.
2. **Cross-compile gate:** Build the static Kobo Sage binary (`armv7-unknown-linux-musleabihf`) via `scripts/build-kobo.sh` (`cargo-zigbuild`).
3. **On-device validation:** Deploy to `/Volumes/KOBOeReader` (USB) or via SSH, launch **Eidolon** from NickelMenu, and verify real Sunxi EPDC refresh feel, physical page buttons, touch, and MPP 2.0 stylus latency.
