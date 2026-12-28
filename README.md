# Eidolon

A quiet reading environment and notebook for the Kobo Sage, written in Rust.

Eidolon replaces the stock interface on launch and writes directly to the 8-inch, 300 PPI e-ink framebuffer through FBInk. Everything on the device stays local: books, covers, reading history, stylus ink, and settings live in plain SQLite databases and JSON files on onboard storage.

---

| Home | Library |
| :---: | :---: |
| <img src="docs/screenshots/home.png" alt="Eidolon home screen with daily date, current books, and reading activity grid" width="380" /> | <img src="docs/screenshots/library.png" alt="Eidolon library bookshelf view" width="380" /> |

| Reader | Notes |
| :---: | :---: |
| <img src="docs/screenshots/reader.png" alt="Eidolon book reader view" width="380" /> | <img src="docs/screenshots/notes.png" alt="Eidolon stylus notebook day template" width="380" /> |

---

## Inside

**Home & Reading Log**
Eidolon opens to a daily desk showing the date, current books across shelves, recent notebooks, and a 6-month or 1-year reading activity grid shaded in five grayscale tones by verified reading time. Turns are filtered by dwell duration (8 seconds for prose, 3 seconds for manga), forward progression, and a short session threshold so opening a book to glance at a page never records a false reading day.

**Library & Series**
Books and manga are indexed incrementally from `/mnt/onboard` with pre-dithered raw grayscale thumbnails for instant gallery redraws. Multi-volume series collapse into stacked cards in both grid and index views, open in natural volume order, and surface a single-tap jump to the next volume from the reader bar.

**Reader**
EPUB and plain-text books paginate deterministically in Newsreader, Atkinson Hyperlegible, or user-supplied fonts placed in `/mnt/onboard/fonts/`, with `N±1` lookahead rendering in RAM, bookmarks, table of contents, night mode, and stylus margin marks. CBZ and fixed-layout EPUB manga run through a native image pipeline with margin cropping, spread splitting, gamma adjustment, and Floyd-Steinberg or Atkinson dithering. Left and right screen-edge swipes adjust frontlight brightness and warmth.

**Notes**
Stylus notebooks draw directly to the display using fast partial updates and save vector strokes to SQLite. Pages support Grid, Dot, Ruled, Day, and Blank templates, pen and eraser tools, undo/redo, palm rejection, and SVG export to `/mnt/onboard/EidolonNotes/`.

**Sleep, USB & Wi-Fi**
Three sleep screen styles are selectable from Controls: framed cover, full-bleed cover, and a minimal date card, rendered from source covers at 300 PPI and cached on disk. Locking uses a brief grace window before entering deep RAM suspend so quick unlocks stay immediate while idle sleep preserves battery. Plugging in USB offers a direct Mass Storage handoff and returns cleanly on eject; Wi-Fi Drop serves a PIN-protected local web page for sending books or updates over the local network.

---

## Building and Installing

Eidolon runs on macOS as a headless `1440×1920` grayscale simulator and cross-compiles to a single static ARMv7 binary for the Kobo Sage (`N778`, Allwinner B300, Cortex-A7).

```sh
# Run workspace tests
cargo test --workspace

# Render 1440x1920 grayscale simulator snapshots to out/snapshots/
cargo run --bin eidolon -- --sim-snapshots out/snapshots

# Cross-compile static ARMv7 musl binary for Kobo Sage
./scripts/build-kobo.sh

# Copy binary and launcher scripts to a mounted Kobo Sage (via NickelMenu)
./scripts/deploy-usb.sh
```

To return to stock Kobo firmware at any time, open **Controls → Return to Nickel**.

---

## Workspace

| Crate | Purpose |
| :--- | :--- |
| `eidolon-app` | Device entry point, background indexing, Wi-Fi Drop server, and simulator runner |
| `eidolon-ui` | Screen state, hit testing, settings persistence, and grayscale layout renderer |
| `eidolon-gfx` | 8-bit framebuffer canvas, dirty-rectangle tracking, font atlas, and dithering |
| `eidolon-library` | SQLite catalog, OPF/series scanner, reading log queries, and cover cache |
| `eidolon-reader` | EPUB parser, deterministic text paginator, and manga image pipeline |
| `eidolon-notes` | Vector stroke storage, page templates, and SVG export |
| `eidolon-addons` | Local OPDS 1.2 and `manifest.json` catalog client |
| `eidolon-kobo` | FBInk C shim, Linux `evdev` touch/stylus/button input, frontlight, and suspend |
| `eidolon-hal` | Hardware traits for display, input, and power control |
| `eidolon-sim` | Headless `1440×1920` simulator display and input backend |

Additional notes live in [docs/hardware-sage.md](docs/hardware-sage.md), [docs/engineering-guide.md](docs/engineering-guide.md), and [docs/addon-protocol.md](docs/addon-protocol.md).

---

## Colophon

Built for the Kobo Sage (`N778`, `1440×1920`, 300 PPI Carta 1200).
Display driving via [FBInk](https://github.com/NiLuJe/FBInk). Set in Newsreader, Atkinson Hyperlegible, and IBM Plex Mono.
Licensed under MIT.
