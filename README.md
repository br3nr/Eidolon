# Eidolon

An ultra-fast, full-replacement Rust e-reader OS/UI built for the **Kobo Sage** (`N778`, Allwinner B300, 8" `1440×1920` E Ink Carta 1200, MPP 2.0 stylus).

Eidolon shuts down Kobo's stock `nickel` Qt stack on launch and drives the e-ink panel directly with explicit waveform routing (`A2`/`DU` fast monochrome for menus & stylus strokes, partial `GL16` for page turns) and background page pre-rendering.

## Documentation

* [Roadmap](docs/roadmap.md) — Phased plan covering the core harness, library gallery, EPUB + KCC-style manga reader, stylus notes, and Stremio-style catalog addons.
* [Engineering Guide](docs/engineering-guide.md) — Repository layout, crate boundaries, commit conventions, and macOS simulator / Kobo Sage workflow.
* [Inspiration Notes](docs/tj-fast-kindle.md) — Notes on TJ DeVries' fast custom Kindle demo.

## Quickstart (Coming in Phase 0)

```bash
# Run unit tests & headless 1440x1920 simulator snapshots on macOS
cargo test

# Cross-compile static binary for Kobo Sage (armv7-unknown-linux-musleabihf)
./scripts/build-kobo.sh

# Deploy safely to connected Kobo Sage via NickelMenu
./scripts/deploy-usb.sh
```
