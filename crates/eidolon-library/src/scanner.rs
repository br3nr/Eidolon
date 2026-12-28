//! Filesystem scanner, EPUB metadata/cover parser, and CBZ manga cover extractor.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use anyhow::Result;
use quick_xml::events::Event;
use quick_xml::Reader;
use zip::ZipArchive;

use crate::db::{BookFormat, BookRecord, LibraryDb, ShelfKind};
use crate::thumb::build_and_cache_thumbnail;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ScanStats {
    pub indexed: usize,
    pub skipped_unchanged: usize,
    pub pruned: usize,
    pub failed: usize,
}

/// Recursively scan `root` for EPUB, CBZ, PDF, and TXT files, indexing new or
/// modified entries into `db`, pre-generating raw grayscale cover thumbnails,
/// and pruning rows whose files were removed from `root`.
pub fn scan_directory(root: &Path, thumb_cache_dir: &Path, db: &LibraryDb) -> Result<ScanStats> {
    let mut stats = ScanStats::default();
    if !root.exists() {
        return Ok(stats);
    }
    let mut seen = HashSet::new();
    walk_dir(root, thumb_cache_dir, db, &mut seen, &mut stats)?;
    if let Ok(pruned) = db.prune_missing_under(root, &seen) {
        stats.pruned = pruned;
    }
    Ok(stats)
}

fn walk_dir(
    dir: &Path,
    thumb_cache_dir: &Path,
    db: &LibraryDb,
    seen: &mut HashSet<PathBuf>,
    stats: &mut ScanStats,
) -> Result<()> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Ok(());
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        // Skip hidden Kobo system folders (.kobo, .adds) and macOS AppleDouble junk (._*)
        if name_str.starts_with('.') {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() {
            walk_dir(&path, thumb_cache_dir, db, seen, stats)?;
            continue;
        }
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        let Some(format) = BookFormat::from_extension(ext) else {
            continue;
        };
        seen.insert(path.clone());
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let file_size = meta.len();

        if let Ok(Some((prev_mtime, prev_size))) = db.file_fingerprint(&path) {
            if prev_size == file_size && same_fat32_timestamp(prev_mtime, mtime) {
                stats.skipped_unchanged += 1;
                continue;
            }
        }

        match index_single_file(&path, format, file_size, mtime, thumb_cache_dir) {
            Ok(record) => {
                if db.upsert_book(&record).is_ok() {
                    stats.indexed += 1;
                } else {
                    stats.failed += 1;
                }
            }
            Err(_) => {
                stats.failed += 1;
            }
        }
    }
    Ok(())
}

fn index_single_file(
    path: &Path,
    format: BookFormat,
    file_size: u64,
    mtime: i64,
    thumb_cache_dir: &Path,
) -> Result<BookRecord> {
    let fallback_title = path
        .file_stem()
        .map(|s| s.to_string_lossy().replace(['_', '.'], " "))
        .unwrap_or_else(|| "Untitled".to_string());

    let mut title = fallback_title;
    let mut author = "Unknown Author".to_string();
    let mut cover_bytes: Option<Vec<u8>> = None;
    let mut epub_is_manga = false;
    let mut series: Option<String> = None;
    let mut series_index: Option<f32> = None;

    match format {
        BookFormat::Epub => {
            if let Ok(meta) = extract_epub_metadata(path) {
                if let Some(t) = meta.title {
                    title = t;
                }
                if let Some(a) = meta.author {
                    author = a;
                }
                cover_bytes = meta.cover_bytes;
                epub_is_manga = meta.is_manga;
                series = meta.series;
                series_index = meta.series_index;
            }
        }
        BookFormat::Cbz => {
            if let Ok(bytes) = extract_cbz_cover(path) {
                cover_bytes = bytes;
            }
        }
        BookFormat::Pdf | BookFormat::Txt => {}
    }

    if series.is_none() {
        let (inferred_series, inferred_idx) = infer_series_from_title_and_path(&title, path);
        series = inferred_series;
        if series_index.is_none() {
            series_index = inferred_idx;
        }
    }

    let thumb_path = cover_bytes.and_then(|bytes| {
        let key = simple_hash_key(path);
        build_and_cache_thumbnail(&bytes, thumb_cache_dir, &key).ok()
    });

    let shelf = if format == BookFormat::Cbz || epub_is_manga {
        ShelfKind::Manga.db_tag().to_string()
    } else {
        ShelfKind::Books.db_tag().to_string()
    };

    Ok(BookRecord {
        id: 0,
        path: path.to_path_buf(),
        title,
        author,
        format,
        shelf,
        series,
        series_index,
        file_size,
        mtime,
        progress: 0.0,
        current_page: 0,
        total_pages: 0,
        last_opened: 0,
        thumb_path,
    })
}

/// Compare two FAT32 `mtime` timestamps tolerating both 2-second FAT granularity
/// and timezone shifts across macOS / Nickel / Linux `vfat` remounts (exact 15-min
/// multiples within ±14 hours) so unchanged books never trigger 30s+ rescans on boot.
fn same_fat32_timestamp(a: i64, b: i64) -> bool {
    let diff = (a - b).abs();
    if diff <= 2 {
        return true;
    }
    if diff <= 50_400 {
        let rem = diff % 900;
        return rem <= 2 || (900 - rem) <= 2;
    }
    false
}

/// Extract the raw embedded cover image bytes for a book (used lazily to render
/// a full 300 PPI high-resolution sleep screen cover instead of upscaling thumbnails).
pub fn extract_book_cover_bytes(path: &Path, format: BookFormat) -> Option<Vec<u8>> {
    match format {
        BookFormat::Epub => extract_epub_metadata(path).ok().and_then(|m| m.cover_bytes),
        BookFormat::Cbz => extract_cbz_cover(path).ok().flatten(),
        BookFormat::Pdf | BookFormat::Txt => None,
    }
}

/// Infer `(series_name, volume_number)` from common manga & multi-volume book title
/// patterns (e.g. `"One Piece, Vol. 001: Romance Dawn"`, `"Berserk Vol. 01"`,
/// `"Vagabond v03"`, `"Vinland Saga Volume 12"`).
pub fn infer_series_from_title_and_path(title: &str, _path: &Path) -> (Option<String>, Option<f32>) {
    let lower = title.to_ascii_lowercase();
    for marker in [", vol. ", ", vol ", " - vol. ", " - vol ", " vol. ", " vol ", " volume "] {
        if let Some(pos) = lower.find(marker) {
            let prefix = title[..pos].trim().trim_end_matches(['-', ',', ':']).trim();
            let rest = title[pos + marker.len()..].trim_start();
            let num_str: String = rest
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .collect();
            if !prefix.is_empty() && !num_str.is_empty() {
                if let Ok(num) = num_str.trim_end_matches('.').parse::<f32>() {
                    return (Some(prefix.to_string()), Some(num));
                }
            }
        }
    }
    // Shorthand `"Series v01"` pattern
    let bytes = lower.as_bytes();
    for i in 0..bytes.len().saturating_sub(2) {
        if bytes[i] == b' ' && bytes[i + 1] == b'v' && bytes[i + 2].is_ascii_digit() {
            let prefix = title[..i].trim().trim_end_matches(['-', ',', ':']).trim();
            let rest = &title[i + 2..];
            let num_str: String = rest
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .collect();
            if !prefix.is_empty() && !num_str.is_empty() {
                if let Ok(num) = num_str.trim_end_matches('.').parse::<f32>() {
                    return (Some(prefix.to_string()), Some(num));
                }
            }
        }
    }
    (None, None)
}

pub fn simple_hash_key(path: &Path) -> String {
    // FNV-1a 64-bit hash for deterministic, collision-resistant cache filenames.
    let mut h: u64 = 0xcbf29ce484222325;
    for b in path.to_string_lossy().as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

struct ExtractedEpub {
    title: Option<String>,
    author: Option<String>,
    cover_bytes: Option<Vec<u8>>,
    is_manga: bool,
    series: Option<String>,
    series_index: Option<f32>,
}

fn extract_epub_metadata(path: &Path) -> Result<ExtractedEpub> {
    let file = File::open(path)?;
    let mut zip = ZipArchive::new(file)?;

    // 1. Locate OPF path from META-INF/container.xml
    let container_xml = read_zip_string(&mut zip, "META-INF/container.xml")?;
    let opf_path = parse_container_opf(&container_xml)
        .ok_or_else(|| anyhow::anyhow!("missing rootfile in container.xml"))?;

    let opf_dir = Path::new(&opf_path)
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default();
    let opf_xml = read_zip_string(&mut zip, &opf_path)?;
    let opf = parse_opf(&opf_xml);

    let cover_bytes = opf.cover_href.and_then(|href| {
        let joined = join_zip_path(&opf_dir, &href);
        read_zip_bytes(&mut zip, &joined).ok()
    });

    Ok(ExtractedEpub {
        title: opf.title,
        author: opf.author,
        cover_bytes,
        is_manga: opf.is_manga,
        series: opf.series,
        series_index: opf.series_index,
    })
}

fn read_zip_string(zip: &mut ZipArchive<File>, name: &str) -> Result<String> {
    let mut entry = zip.by_name(name)?;
    let mut s = String::new();
    entry.read_to_string(&mut s)?;
    Ok(s)
}

fn read_zip_bytes(zip: &mut ZipArchive<File>, name: &str) -> Result<Vec<u8>> {
    let mut entry = zip.by_name(name)?;
    let mut buf = Vec::with_capacity(entry.size().min(16 * 1024 * 1024) as usize);
    entry.read_to_end(&mut buf)?;
    Ok(buf)
}

fn join_zip_path(dir: &Path, href: &str) -> String {
    let joined: PathBuf = if dir.as_os_str().is_empty() {
        PathBuf::from(href)
    } else {
        dir.join(href)
    };
    joined.to_string_lossy().replace('\\', "/")
}

fn parse_container_opf(xml: &str) -> Option<String> {
    let mut reader = Reader::from_str(xml);
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Empty(e)) | Ok(Event::Start(e)) if e.name().as_ref().ends_with(b"rootfile") => {
                for attr in e.attributes().flatten() {
                    if attr.key.as_ref() == b"full-path" {
                        return Some(String::from_utf8_lossy(&attr.value).into_owned());
                    }
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    None
}

struct ParsedOpf {
    title: Option<String>,
    author: Option<String>,
    cover_href: Option<String>,
    is_manga: bool,
    series: Option<String>,
    series_index: Option<f32>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MetaTextKind {
    None,
    RenditionLayout,
    BelongsToCollection,
    GroupPosition,
}

fn parse_opf(xml: &str) -> ParsedOpf {
    let mut reader = Reader::from_str(xml);
    let mut buf = Vec::new();
    let mut in_title = false;
    let mut in_creator = false;
    let mut in_contributor = false;
    let mut in_subject = false;
    let mut meta_text_kind = MetaTextKind::None;

    let mut title: Option<String> = None;
    let mut author: Option<String> = None;
    let mut cover_id: Option<String> = None;
    let mut cover_href_direct: Option<String> = None;
    let mut is_manga = false;
    let mut series: Option<String> = None;
    let mut series_index: Option<f32> = None;
    let mut manifest: HashMap<String, String> = HashMap::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let name = e.name();
                let local = local_name(name.as_ref());
                if local == b"title" {
                    in_title = true;
                } else if local == b"creator" {
                    in_creator = true;
                } else if local == b"contributor" {
                    in_contributor = true;
                } else if local == b"subject" {
                    in_subject = true;
                } else if local == b"spine" {
                    for attr in e.attributes().flatten() {
                        if attr.key.as_ref() == b"page-progression-direction"
                            && attr.value.eq_ignore_ascii_case(b"rtl")
                        {
                            is_manga = true;
                        }
                    }
                } else if local == b"item" {
                    inspect_manifest_item(&e, &mut manifest, &mut cover_href_direct);
                } else if local == b"meta" {
                    meta_text_kind = inspect_meta(
                        &e,
                        &mut cover_id,
                        &mut is_manga,
                        &mut series,
                        &mut series_index,
                    );
                }
            }
            Ok(Event::Empty(e)) => {
                let name = e.name();
                let local = local_name(name.as_ref());
                if local == b"item" {
                    inspect_manifest_item(&e, &mut manifest, &mut cover_href_direct);
                } else if local == b"meta" {
                    inspect_meta(
                        &e,
                        &mut cover_id,
                        &mut is_manga,
                        &mut series,
                        &mut series_index,
                    );
                }
            }
            Ok(Event::Text(t)) => {
                let text = t.unescape().unwrap_or_default().trim().to_string();
                if text.is_empty() {
                    buf.clear();
                    continue;
                }
                if in_title && title.is_none() {
                    title = Some(text);
                } else if in_creator && author.is_none() {
                    author = Some(text);
                } else if in_contributor {
                    if text.to_ascii_lowercase().contains("kindlecomicconverter") {
                        is_manga = true;
                    }
                } else if in_subject {
                    let low = text.to_ascii_lowercase();
                    if low.contains("manga") || low.contains("comic") || low.contains("graphic novel")
                    {
                        is_manga = true;
                    }
                } else {
                    match meta_text_kind {
                        MetaTextKind::RenditionLayout
                            if text.eq_ignore_ascii_case("pre-paginated") =>
                        {
                            is_manga = true;
                        }
                        MetaTextKind::BelongsToCollection if series.is_none() => {
                            series = Some(text);
                        }
                        MetaTextKind::GroupPosition if series_index.is_none() => {
                            if let Ok(v) = text.parse::<f32>() {
                                series_index = Some(v);
                            }
                        }
                        _ => {}
                    }
                }
            }
            Ok(Event::End(e)) => {
                let name = e.name();
                let local = local_name(name.as_ref());
                if local == b"title" {
                    in_title = false;
                } else if local == b"creator" {
                    in_creator = false;
                } else if local == b"contributor" {
                    in_contributor = false;
                } else if local == b"subject" {
                    in_subject = false;
                } else if local == b"meta" {
                    meta_text_kind = MetaTextKind::None;
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    let cover_href = cover_href_direct
        .or_else(|| cover_id.and_then(|id| manifest.get(&id).cloned()));
    ParsedOpf {
        title,
        author,
        cover_href,
        is_manga,
        series,
        series_index,
    }
}

fn local_name(full: &[u8]) -> &[u8] {
    match full.iter().rposition(|&b| b == b':') {
        Some(pos) => &full[pos + 1..],
        None => full,
    }
}

/// Inspect `<meta ...>` attributes for cover ID, fixed-layout/comic manga tags,
/// and Calibre/EPUB3 series metadata.
fn inspect_meta(
    e: &quick_xml::events::BytesStart<'_>,
    cover_id: &mut Option<String>,
    is_manga: &mut bool,
    series: &mut Option<String>,
    series_index: &mut Option<f32>,
) -> MetaTextKind {
    let mut name_val = None;
    let mut content_val = None;
    let mut prop_val = None;
    for attr in e.attributes().flatten() {
        match attr.key.as_ref() {
            b"name" => name_val = Some(String::from_utf8_lossy(&attr.value).into_owned()),
            b"content" => content_val = Some(String::from_utf8_lossy(&attr.value).into_owned()),
            b"property" => prop_val = Some(String::from_utf8_lossy(&attr.value).into_owned()),
            _ => {}
        }
    }
    if name_val.as_deref() == Some("cover") {
        *cover_id = content_val.clone();
    } else if name_val.as_deref() == Some("calibre:series") {
        if let Some(s) = content_val.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            *series = Some(s.to_string());
        }
    } else if name_val.as_deref() == Some("calibre:series_index") {
        if let Some(v) = content_val.as_deref().and_then(|s| s.trim().parse::<f32>().ok()) {
            *series_index = Some(v);
        }
    } else if (name_val.as_deref() == Some("fixed-layout")
        && content_val
            .as_deref()
            .is_some_and(|v| v.eq_ignore_ascii_case("true")))
        || (name_val.as_deref() == Some("book-type")
            && content_val
                .as_deref()
                .is_some_and(|v| v.eq_ignore_ascii_case("comic")))
    {
        *is_manga = true;
    }
    match prop_val.as_deref() {
        Some("rendition:layout") => MetaTextKind::RenditionLayout,
        Some("belongs-to-collection") => MetaTextKind::BelongsToCollection,
        Some("group-position") => MetaTextKind::GroupPosition,
        _ => MetaTextKind::None,
    }
}

fn inspect_manifest_item(
    e: &quick_xml::events::BytesStart<'_>,
    manifest: &mut HashMap<String, String>,
    cover_href_direct: &mut Option<String>,
) {
    let mut id = None;
    let mut href = None;
    let mut is_cover = false;
    for attr in e.attributes().flatten() {
        match attr.key.as_ref() {
            b"id" => id = Some(String::from_utf8_lossy(&attr.value).into_owned()),
            b"href" => href = Some(String::from_utf8_lossy(&attr.value).into_owned()),
            b"properties" => {
                let p = String::from_utf8_lossy(&attr.value);
                if p.split_whitespace().any(|tok| tok == "cover-image") {
                    is_cover = true;
                }
            }
            _ => {}
        }
    }
    if let (Some(i), Some(h)) = (id, href) {
        if is_cover {
            *cover_href_direct = Some(h.clone());
        }
        manifest.insert(i, h);
    }
}

fn extract_cbz_cover(path: &Path) -> Result<Option<Vec<u8>>> {
    let file = File::open(path)?;
    let mut zip = ZipArchive::new(file)?;
    let mut image_names: Vec<String> = Vec::new();
    for i in 0..zip.len() {
        if let Ok(entry) = zip.by_index(i) {
            let name = entry.name().to_string();
            if name.starts_with("__MACOSX") || entry.is_dir() {
                continue;
            }
            let lower = name.to_ascii_lowercase();
            if lower.ends_with(".jpg")
                || lower.ends_with(".jpeg")
                || lower.ends_with(".png")
                || lower.ends_with(".webp")
            {
                image_names.push(name);
            }
        }
    }
    image_names.sort();
    let Some(first) = image_names.first() else {
        return Ok(None);
    };
    Ok(Some(read_zip_bytes(&mut zip, first)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_epub_opf_title_author_and_cover() {
        let opf = r#"<?xml version="1.0" encoding="utf-8"?>
        <package xmlns="http://www.idpf.org/2007/opf">
          <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
            <dc:title>Hyperion</dc:title>
            <dc:creator>Dan Simmons</dc:creator>
            <meta name="cover" content="cover-img"/>
          </metadata>
          <manifest>
            <item id="cover-img" href="images/cover.jpg" media-type="image/jpeg"/>
          </manifest>
        </package>"#;
        let opf = parse_opf(opf);
        assert_eq!(opf.title.as_deref(), Some("Hyperion"));
        assert_eq!(opf.author.as_deref(), Some("Dan Simmons"));
        assert_eq!(opf.cover_href.as_deref(), Some("images/cover.jpg"));
        assert!(!opf.is_manga);
    }

    #[test]
    fn classifies_kcc_and_fixed_layout_kepub_as_manga() {
        let kcc_opf = r#"<?xml version="1.0" encoding="utf-8"?>
        <package version="3.0" xmlns="http://www.idpf.org/2007/opf">
          <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
            <dc:title>One Piece, Vol. 001: Romance Dawn</dc:title>
            <dc:creator>Eiichiro Oda</dc:creator>
            <dc:contributor>KindleComicConverter-13.0.4</dc:contributor>
            <dc:subject>Manga</dc:subject>
            <meta property="rendition:layout">pre-paginated</meta>
          </metadata>
          <spine page-progression-direction="rtl"/>
        </package>"#;
        let opf = parse_opf(kcc_opf);
        assert_eq!(opf.title.as_deref(), Some("One Piece, Vol. 001: Romance Dawn"));
        assert!(opf.is_manga);
    }

    #[test]
    fn scans_real_epub_and_cbz_and_caches_dithered_thumbnails() {
        use std::io::Write;
        use zip::write::SimpleFileOptions;
        use zip::ZipWriter;

        let tmp = std::env::temp_dir().join(format!(
            "eidolon_scan_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();

        // Build a minimal valid PNG cover using `image`
        let img = image::GrayImage::from_fn(64, 96, |x, y| image::Luma([((x + y) * 2) as u8]));
        let mut png_bytes = std::io::Cursor::new(Vec::new());
        img.write_to(&mut png_bytes, image::ImageFormat::Png).unwrap();
        let png_data = png_bytes.into_inner();

        // 1. Create a real EPUB
        let epub_path = tmp.join("test_novel.epub");
        {
            let f = File::create(&epub_path).unwrap();
            let mut zw = ZipWriter::new(f);
            let opts = SimpleFileOptions::default();
            zw.start_file("META-INF/container.xml", opts).unwrap();
            zw.write_all(
                br#"<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#,
            )
            .unwrap();
            zw.start_file("OEBPS/content.opf", opts).unwrap();
            zw.write_all(
                br#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>Neuromancer</dc:title><dc:creator>William Gibson</dc:creator></metadata><manifest><item id="c1" href="cover.png" properties="cover-image" media-type="image/png"/></manifest></package>"#,
            )
            .unwrap();
            zw.start_file("OEBPS/cover.png", opts).unwrap();
            zw.write_all(&png_data).unwrap();
            zw.finish().unwrap();
        }

        // 2. Create a real CBZ manga volume
        let cbz_path = tmp.join("akira_vol01.cbz");
        {
            let f = File::create(&cbz_path).unwrap();
            let mut zw = ZipWriter::new(f);
            let opts = SimpleFileOptions::default();
            zw.start_file("001.png", opts).unwrap();
            zw.write_all(&png_data).unwrap();
            zw.finish().unwrap();
        }

        // 3. Drop an AppleDouble junk file that must be ignored
        fs::write(tmp.join("._akira_vol01.cbz"), b"junk").unwrap();

        let db = LibraryDb::open_in_memory().unwrap();
        let cache = tmp.join("thumbs");
        let stats1 = scan_directory(&tmp, &cache, &db).unwrap();
        assert_eq!(stats1.indexed, 2);
        assert_eq!(stats1.failed, 0);

        // Rescan must skip unchanged files cleanly
        let stats2 = scan_directory(&tmp, &cache, &db).unwrap();
        assert_eq!(stats2.indexed, 0);
        assert_eq!(stats2.skipped_unchanged, 2);

        let all = db.list(&crate::db::LibraryFilter::default()).unwrap();
        assert_eq!(all.len(), 2);
        let novel = all.iter().find(|b| b.title == "Neuromancer").unwrap();
        assert_eq!(novel.author, "William Gibson");
        assert_eq!(novel.shelf, "books");
        let thumb_path = novel.thumb_path.as_ref().unwrap();
        let raw = crate::thumb::load_thumbnail(thumb_path).unwrap();
        assert_eq!(raw.width, crate::thumb::THUMB_WIDTH);
        assert_eq!(raw.height, crate::thumb::THUMB_HEIGHT);
        assert_eq!(raw.pixels.len(), (raw.width * raw.height) as usize);

        let manga = all.iter().find(|b| b.format == BookFormat::Cbz).unwrap();
        assert_eq!(manga.shelf, "manga");
        assert!(manga.thumb_path.is_some());

        // Deleting a file on disk must prune it cleanly on the next scan
        fs::remove_file(&cbz_path).unwrap();
        let stats3 = scan_directory(&tmp, &cache, &db).unwrap();
        assert_eq!(stats3.pruned, 1);
        assert_eq!(db.list(&crate::db::LibraryFilter::default()).unwrap().len(), 1);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn fat32_timestamp_tolerates_timezone_shifts_but_detects_real_edits() {
        let base = 1_785_712_994i64;
        assert!(same_fat32_timestamp(base, base));
        assert!(same_fat32_timestamp(base, base + 2));
        // +8h AWST timezone shift on vfat remount -> skipped
        assert!(same_fat32_timestamp(base, base + 8 * 3600));
        assert!(same_fat32_timestamp(base, base - 8 * 3600 + 2));
        // Real file edit 7 minutes later -> NOT skipped
        assert!(!same_fat32_timestamp(base, base + 420));
        // Real file edit 3 days later -> NOT skipped
        assert!(!same_fat32_timestamp(base, base + 3 * 86_400));
    }
}
