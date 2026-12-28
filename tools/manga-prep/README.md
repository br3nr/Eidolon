# Eidolon Manga Prep (Calibre-Free KCC + Metadata + Covers)

Converts raw manga `.cbz` archives into Kobo Sage-optimized `.kepub.epub` volumes with full Calibre-grade OPF metadata, series indexing, official covers, and automatic bundling of loose post-volume chapters — with **zero Calibre dependency**.

## Kobo Sage (`KoS`) Settings Used

| Flag | Setting | Why |
| :--- | :--- | :--- |
| `-p KoS` | `1440 × 1920` (300 PPI) | Exact native Kobo Sage Carta 1200 panel resolution (zero runtime scaling on device) |
| `-m` | Manga mode (RTL) | Right-to-left page progression & spread split order |
| `-u` | Upscale | Cleanly scales smaller scans up to full panel height |
| `-r 0` | Split spreads | Splits double-page spreads into 2 crisp RTL portrait pages |
| `-c 2` | Margin + page-number crop | Trims white scan borders and gutter page numbers |
| `--autolevel` | Auto black-point | Deepens ink blacks and cleans scanned paper whites |
| `--mozjpeg --jpeg-quality 75` | Lossless-optimized grayscale JPEG | ~70% smaller files & faster Cortex-A7 decode vs raw PNG, razor-sharp on 300 PPI Carta 1200 |
| `-f EPUB` | `.kepub.epub` | Native fixed-layout KEPUB supported by both **Eidolon** and stock **Nickel** |

## Metadata & Covers (Calibre-Free)

- **AniList GraphQL API:** Canonical series title, author, genres, and series synopsis.
- **Wikipedia MediaWiki API:** Per-volume official English titles, release dates, ISBNs, chapter ranges (used to bundle loose weekly chapters into exact Tankōbon volumes), and per-volume synopses.
- **MangaDex Public API + Embedded `p000`:** Preserves embedded high-res English digital covers (`p000`) when present and automatically fetches official Tankōbon covers for bundled/missing volumes.
- **OPF Injection:** Writes EPUB 3 `belongs-to-collection` + `group-position` AND Kobo/Calibre `calibre:series` / `calibre:series_index` tags + `<meta name="cover">` directly into `content.opf`.

## Usage

```bash
# Convert an entire series into ~/Documents/manga/Kobo Ready/<Series>/
./tools/manga-prep/run.sh ~/Documents/manga/"One Piece (Digital) (1r0n)" --series "One Piece"

# Test a single volume or range first
./tools/manga-prep/run.sh ~/Documents/manga/"One Piece (Digital) (1r0n)" --only 1,112-115
```
