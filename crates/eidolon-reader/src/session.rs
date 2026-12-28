//! Unified `BookSession` with sliding-window `N±1` pre-rendered grayscale bitmap
//! caching and background lookahead worker for instant page turns.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use anyhow::Result;
use eidolon_gfx::FontAtlas;
use eidolon_library::{BookFormat, BookRecord};

use crate::epub::{
    build_demo_text_book, extract_epub_image_spine, load_epub, load_plain_text, ParsedTextBook,
};
use crate::manga::{MangaOptions, MangaVolume};
use crate::paginator::{paginate_book, rasterize_text_page, PaginatedBook, ReaderPrefs, TocEntry};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReaderKind {
    Text,
    Manga,
}

#[derive(Debug, Clone)]
pub struct PageRender {
    pub page: usize,
    pub total_pages: usize,
    pub chapter_label: String,
    pub pixels: Arc<Vec<u8>>,
    pub cache_hit: bool,
}

enum SessionBackend {
    Text {
        raw: ParsedTextBook,
        paginated: PaginatedBook,
        prefs: ReaderPrefs,
    },
    Manga {
        volume: Arc<MangaVolume>,
    },
}

pub struct BookSession {
    pub book_id: i64,
    pub path: PathBuf,
    pub title: String,
    pub author: String,
    pub kind: ReaderKind,
    pub width: u32,
    pub height: u32,
    pub current_page: usize,
    backend: SessionBackend,
    cache: Arc<Mutex<HashMap<usize, Arc<Vec<u8>>>>>,
    in_flight: Arc<Mutex<HashSet<usize>>>,
}

impl BookSession {
    pub fn open(
        book: &BookRecord,
        width: u32,
        height: u32,
        prefs: ReaderPrefs,
        manga_opts: MangaOptions,
        atlas: &mut FontAtlas,
    ) -> Result<Self> {
        let open_error_book = |err: anyhow::Error, atlas: &mut FontAtlas| {
            let raw = crate::epub::parse_markdown_like(
                &book.title,
                &book.author,
                &format!(
                    "# Unable to Open Book\n\n\
                     Eidolon could not read `{}`.\n\n\
                     > {err:#}\n\n\
                     The file may be incomplete, corrupted, or DRM-encrypted. Try re-transferring it over USB or Wi-Fi Drop.",
                    book.path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                ),
            );
            let paginated = paginate_book(&raw, width, height, prefs, atlas);
            (
                ReaderKind::Text,
                SessionBackend::Text {
                    raw,
                    paginated,
                    prefs,
                },
            )
        };

        let (kind, backend) = match book.format {
            BookFormat::Cbz => {
                if book.path.exists() {
                    match MangaVolume::open_cbz(&book.path, manga_opts) {
                        Ok(vol) => (
                            ReaderKind::Manga,
                            SessionBackend::Manga {
                                volume: Arc::new(vol),
                            },
                        ),
                        Err(err) => open_error_book(err, atlas),
                    }
                } else {
                    (
                        ReaderKind::Manga,
                        SessionBackend::Manga {
                            volume: Arc::new(MangaVolume::demo(&book.title, manga_opts)),
                        },
                    )
                }
            }
            BookFormat::Epub => {
                if book.path.exists() {
                    match extract_epub_image_spine(&book.path) {
                        Ok(Some(img_vol)) => {
                            let mut opts = manga_opts;
                            opts.rtl = img_vol.rtl;
                            match MangaVolume::open_epub_images(
                                &book.path,
                                img_vol.title,
                                img_vol.entries,
                                opts,
                            ) {
                                Ok(vol) => (
                                    ReaderKind::Manga,
                                    SessionBackend::Manga {
                                        volume: Arc::new(vol),
                                    },
                                ),
                                Err(err) => open_error_book(err, atlas),
                            }
                        }
                        Ok(None) => match load_epub(&book.path) {
                            Ok(raw) => {
                                let paginated = paginate_book(&raw, width, height, prefs, atlas);
                                (
                                    ReaderKind::Text,
                                    SessionBackend::Text {
                                        raw,
                                        paginated,
                                        prefs,
                                    },
                                )
                            }
                            Err(err) => open_error_book(err, atlas),
                        },
                        Err(err) => open_error_book(err, atlas),
                    }
                } else {
                    let raw = build_demo_text_book(&book.title, &book.author);
                    let paginated = paginate_book(&raw, width, height, prefs, atlas);
                    (
                        ReaderKind::Text,
                        SessionBackend::Text {
                            raw,
                            paginated,
                            prefs,
                        },
                    )
                }
            }
            BookFormat::Txt | BookFormat::Pdf => {
                let raw = if book.path.exists() && book.format == BookFormat::Txt {
                    match load_plain_text(&book.path) {
                        Ok(r) => r,
                        Err(err) => {
                            let (k, b) = open_error_book(err, atlas);
                            return Self::finish_open(book, width, height, k, b);
                        }
                    }
                } else {
                    build_demo_text_book(&book.title, &book.author)
                };
                let paginated = paginate_book(&raw, width, height, prefs, atlas);
                (
                    ReaderKind::Text,
                    SessionBackend::Text {
                        raw,
                        paginated,
                        prefs,
                    },
                )
            }
        };

        Self::finish_open(book, width, height, kind, backend)
    }

    fn finish_open(
        book: &BookRecord,
        width: u32,
        height: u32,
        kind: ReaderKind,
        backend: SessionBackend,
    ) -> Result<Self> {

        let mut session = Self {
            book_id: book.id,
            path: book.path.clone(),
            title: book.title.clone(),
            author: book.author.clone(),
            kind,
            width,
            height,
            current_page: 0,
            backend,
            cache: Arc::new(Mutex::new(HashMap::new())),
            in_flight: Arc::new(Mutex::new(HashSet::new())),
        };

        let total = session.total_pages();
        if total > 0 {
            let initial = if book.current_page > 0 {
                (book.current_page as usize).min(total - 1)
            } else {
                ((book.progress * (total.saturating_sub(1) as f32)).round() as usize)
                    .min(total - 1)
            };
            session.current_page = initial;
        }

        Ok(session)
    }

    pub fn total_pages(&self) -> usize {
        match &self.backend {
            SessionBackend::Text { paginated, .. } => paginated.pages.len().max(1),
            SessionBackend::Manga { volume } => volume.pages.len().max(1),
        }
    }

    pub fn toc(&self) -> Vec<TocEntry> {
        match &self.backend {
            SessionBackend::Text { paginated, .. } => paginated.toc.clone(),
            SessionBackend::Manga { volume } => volume
                .pages
                .iter()
                .enumerate()
                .step_by(10)
                .map(|(idx, p)| TocEntry {
                    title: format!("Page {:03} — {}", idx + 1, p.label),
                    start_page: idx,
                })
                .collect(),
        }
    }

    pub fn reader_prefs(&self) -> ReaderPrefs {
        match &self.backend {
            SessionBackend::Text { prefs, .. } => *prefs,
            SessionBackend::Manga { .. } => ReaderPrefs::default(),
        }
    }

    pub fn manga_options(&self) -> MangaOptions {
        match &self.backend {
            SessionBackend::Manga { volume } => volume.options,
            SessionBackend::Text { .. } => MangaOptions::default(),
        }
    }

    pub fn update_text_prefs(&mut self, new_prefs: ReaderPrefs, atlas: &mut FontAtlas) {
        let ratio = self.current_page as f32 / self.total_pages().max(1) as f32;
        if let SessionBackend::Text {
            raw,
            paginated,
            prefs,
        } = &mut self.backend
        {
            *prefs = new_prefs;
            *paginated = paginate_book(raw, self.width, self.height, new_prefs, atlas);
            self.cache.lock().unwrap().clear();
            let new_total = paginated.pages.len().max(1);
            self.current_page = ((ratio * (new_total - 1) as f32).round() as usize).min(new_total - 1);
        }
    }

    pub fn update_manga_options(&mut self, new_opts: MangaOptions) -> Result<()> {
        let ratio = self.current_page as f32 / self.total_pages().max(1) as f32;
        if let SessionBackend::Manga { volume } = &mut self.backend {
            let rebuilt = if volume.is_synthetic_demo {
                MangaVolume::demo(&self.title, new_opts)
            } else if let Some(ref entries) = volume.source_entries {
                MangaVolume::open_epub_images(
                    &self.path,
                    volume.title.clone(),
                    entries.clone(),
                    new_opts,
                )?
            } else {
                MangaVolume::open_cbz(&self.path, new_opts)?
            };
            let new_total = rebuilt.pages.len().max(1);
            *volume = Arc::new(rebuilt);
            self.cache.lock().unwrap().clear();
            self.current_page = ((ratio * (new_total - 1) as f32).round() as usize).min(new_total - 1);
        }
        Ok(())
    }

    pub fn go_to_page(&mut self, page: usize) {
        let max_page = self.total_pages().saturating_sub(1);
        self.current_page = page.min(max_page);
    }

    pub fn next_page(&mut self) -> bool {
        if self.current_page + 1 < self.total_pages() {
            self.current_page += 1;
            true
        } else {
            false
        }
    }

    pub fn prev_page(&mut self) -> bool {
        if self.current_page > 0 {
            self.current_page -= 1;
            true
        } else {
            false
        }
    }

    /// Fetch the current page bitmap (instant `Arc` clone on cache hit) and
    /// warm up `[page - 1, page + 1, page + 2]` for zero-lag subsequent turns.
    pub fn render_current_page(&mut self, atlas: &mut FontAtlas) -> Result<PageRender> {
        let page = self.current_page;
        let total = self.total_pages();
        let chapter_label = self.label_for(page);

        let cached = self.cache.lock().unwrap().get(&page).cloned();
        let (pixels, cache_hit) = if let Some(hit) = cached {
            (hit, true)
        } else {
            let rendered = Arc::new(self.rasterize_page(page, atlas)?);
            self.cache.lock().unwrap().insert(page, rendered.clone());
            (rendered, false)
        };

        self.evict_distant_pages(page);
        self.prefetch_neighbors(page, atlas);

        Ok(PageRender {
            page,
            total_pages: total,
            chapter_label,
            pixels,
            cache_hit,
        })
    }

    fn label_for(&self, page: usize) -> String {
        match &self.backend {
            SessionBackend::Text { paginated, .. } => paginated
                .pages
                .get(page)
                .map(|p| p.chapter_title.clone())
                .unwrap_or_else(|| self.title.clone()),
            SessionBackend::Manga { volume } => volume
                .pages
                .get(page)
                .map(|p| p.label.clone())
                .unwrap_or_else(|| self.title.clone()),
        }
    }

    fn rasterize_page(&self, page: usize, atlas: &mut FontAtlas) -> Result<Vec<u8>> {
        match &self.backend {
            SessionBackend::Text {
                paginated, prefs, ..
            } => Ok(rasterize_text_page(
                paginated,
                page,
                self.width,
                self.height,
                *prefs,
                atlas,
            )),
            SessionBackend::Manga { volume } => volume.render_page(page, self.width, self.height),
        }
    }

    fn evict_distant_pages(&self, center: usize) {
        let mut map = self.cache.lock().unwrap();
        map.retain(|&p, _| p + 2 >= center && p <= center + 3);
    }

    fn prefetch_neighbors(&self, center: usize, atlas: &mut FontAtlas) {
        let total = self.total_pages();
        let neighbors: Vec<usize> = [
            center.checked_add(1),
            center.checked_add(2),
            center.checked_add(3),
            center.checked_sub(1),
        ]
        .into_iter()
        .flatten()
        .filter(|&p| p < total)
        .collect();

        match &self.backend {
            SessionBackend::Text {
                paginated, prefs, ..
            } => {
                // Text rasterization is < 2 ms per page, so warm N+1 immediately.
                let mut map = self.cache.lock().unwrap();
                for p in neighbors.into_iter().take(2) {
                    map.entry(p).or_insert_with(|| {
                        Arc::new(rasterize_text_page(
                            paginated,
                            p,
                            self.width,
                            self.height,
                            *prefs,
                            atlas,
                        ))
                    });
                }
            }
            SessionBackend::Manga { volume } => {
                // Deduplicate in-flight decodes so rapid page turns never spawn
                // competing ARM threads decoding the same manga page twice.
                let to_decode: Vec<usize> = {
                    let cache_guard = self.cache.lock().unwrap();
                    let mut inflight = self.in_flight.lock().unwrap();
                    neighbors
                        .into_iter()
                        .filter(|p| !cache_guard.contains_key(p) && inflight.insert(*p))
                        .collect()
                };
                if to_decode.is_empty() {
                    return;
                }
                let vol = volume.clone();
                let cache = self.cache.clone();
                let in_flight = self.in_flight.clone();
                let w = self.width;
                let h = self.height;
                std::thread::spawn(move || {
                    for p in to_decode {
                        let already_cached = cache.lock().unwrap().contains_key(&p);
                        if !already_cached {
                            if let Ok(buf) = vol.render_page(p, w, h) {
                                cache.lock().unwrap().insert(p, Arc::new(buf));
                            }
                        }
                        in_flight.lock().unwrap().remove(&p);
                    }
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eidolon_hal::{SAGE_HEIGHT, SAGE_WIDTH};

    #[test]
    fn text_session_paginates_and_warms_lookahead_cache() {
        let mut atlas = FontAtlas::new();
        let book = BookRecord {
            id: 1,
            path: PathBuf::from("/nonexistent/demo.epub"),
            title: "Test Novel".to_string(),
            author: "Author".to_string(),
            format: BookFormat::Epub,
            shelf: "books".to_string(),
            series: None,
            series_index: None,
            file_size: 1000,
            mtime: 0,
            progress: 0.0,
            current_page: 0,
            total_pages: 0,
            last_opened: 0,
            thumb_path: None,
        };

        let mut session = BookSession::open(
            &book,
            SAGE_WIDTH,
            SAGE_HEIGHT,
            ReaderPrefs::default(),
            MangaOptions::default(),
            &mut atlas,
        )
        .unwrap();
        assert!(session.total_pages() >= 3);
        assert!(session.toc().len() >= 3);

        let r0 = session.render_current_page(&mut atlas).unwrap();
        assert!(!r0.cache_hit);
        assert_eq!(r0.pixels.len(), (SAGE_WIDTH * SAGE_HEIGHT) as usize);

        assert!(session.next_page());
        let r1 = session.render_current_page(&mut atlas).unwrap();
        assert!(r1.cache_hit, "page N+1 must be served directly from lookahead cache");
    }

    #[test]
    fn fixed_layout_kcc_manga_epub_opens_in_manga_pipeline() {
        use std::io::Write;
        use zip::write::SimpleFileOptions;

        let tmp = std::env::temp_dir().join(format!("eidolon_kcc_test_{}.kepub.epub", std::process::id()));
        {
            let file = std::fs::File::create(&tmp).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            let opts = SimpleFileOptions::default();

            zip.start_file("META-INF/container.xml", opts).unwrap();
            zip.write_all(
                br#"<?xml version="1.0"?><container version="1.0"><rootfiles><rootfile full-path="OEBPS/content.opf"/></rootfiles></container>"#,
            )
            .unwrap();

            zip.start_file("OEBPS/content.opf", opts).unwrap();
            zip.write_all(
                br#"<?xml version="1.0"?><package><metadata><dc:title>Test Manga Vol. 1</dc:title></metadata>
                <manifest>
                  <item id="p1" href="Text/page_001.xhtml" media-type="application/xhtml+xml"/>
                  <item id="p2" href="Text/page_002.xhtml" media-type="application/xhtml+xml"/>
                  <item id="i1" href="Images/kcc_001.png" media-type="image/png"/>
                  <item id="i2" href="Images/kcc_002.png" media-type="image/png"/>
                </manifest>
                <spine page-progression-direction="rtl">
                  <itemref idref="p1"/><itemref idref="p2"/>
                </spine></package>"#,
            )
            .unwrap();

            zip.start_file("OEBPS/Text/page_001.xhtml", opts).unwrap();
            zip.write_all(
                br#"<html><body><div><img src="../Images/kcc_001.png"/></div></body></html>"#,
            )
            .unwrap();

            zip.start_file("OEBPS/Text/page_002.xhtml", opts).unwrap();
            zip.write_all(
                br#"<html><body><svg><image xlink:href="../Images/kcc_002.png"/></svg></body></html>"#,
            )
            .unwrap();

            let mut png_bytes = Vec::new();
            let img = image::GrayImage::from_pixel(120, 180, image::Luma([40]));
            image::DynamicImage::ImageLuma8(img)
                .write_to(&mut std::io::Cursor::new(&mut png_bytes), image::ImageFormat::Png)
                .unwrap();

            zip.start_file("OEBPS/Images/kcc_001.png", opts).unwrap();
            zip.write_all(&png_bytes).unwrap();
            zip.start_file("OEBPS/Images/kcc_002.png", opts).unwrap();
            zip.write_all(&png_bytes).unwrap();
            zip.finish().unwrap();
        }

        let book = BookRecord {
            id: 2,
            path: tmp.clone(),
            title: "Test Manga Vol. 1".to_string(),
            author: "Mangaka".to_string(),
            format: BookFormat::Epub,
            shelf: "books".to_string(),
            series: Some("Test Manga".to_string()),
            series_index: Some(1.0),
            file_size: 4096,
            mtime: 0,
            progress: 0.0,
            current_page: 0,
            total_pages: 0,
            last_opened: 0,
            thumb_path: None,
        };

        let mut atlas = FontAtlas::new();
        let mut session = BookSession::open(
            &book,
            240,
            320,
            ReaderPrefs::default(),
            MangaOptions::default(),
            &mut atlas,
        )
        .unwrap();
        assert_eq!(session.kind, ReaderKind::Manga);
        assert_eq!(session.total_pages(), 2);
        assert!(session.manga_options().rtl);
        let page = session.render_current_page(&mut atlas).unwrap();
        assert_eq!(page.pixels.len(), 240 * 320);

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn text_epub_renders_inline_chapter_images_alongside_prose() {
        use std::io::Write;
        use zip::write::SimpleFileOptions;

        let tmp = std::env::temp_dir().join(format!("eidolon_inline_img_{}.epub", std::process::id()));
        {
            let file = std::fs::File::create(&tmp).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            let opts = SimpleFileOptions::default();

            zip.start_file("META-INF/container.xml", opts).unwrap();
            zip.write_all(
                br#"<?xml version="1.0"?><container version="1.0"><rootfiles><rootfile full-path="OEBPS/content.opf"/></rootfiles></container>"#,
            )
            .unwrap();

            zip.start_file("OEBPS/content.opf", opts).unwrap();
            zip.write_all(
                br#"<?xml version="1.0"?><package><metadata><dc:title>Illustrated Novel</dc:title><dc:creator>Author</dc:creator></metadata>
                <manifest>
                  <item id="ch1" href="Text/ch1.xhtml" media-type="application/xhtml+xml"/>
                  <item id="fig1" href="Images/map.png" media-type="image/png"/>
                </manifest>
                <spine><itemref idref="ch1"/></spine></package>"#,
            )
            .unwrap();

            zip.start_file("OEBPS/Text/ch1.xhtml", opts).unwrap();
            zip.write_all(
                br#"<html><body><h1>Chapter One</h1><p>Before the map lies a long passage of prose explaining the northern frontier.</p><p><img src="../Images/map.png" alt="Map"/></p><p>After the illustration the journey resumes across the valley.</p></body></html>"#,
            )
            .unwrap();

            let mut png_bytes = Vec::new();
            let img = image::GrayImage::from_pixel(200, 120, image::Luma([16]));
            image::DynamicImage::ImageLuma8(img)
                .write_to(&mut std::io::Cursor::new(&mut png_bytes), image::ImageFormat::Png)
                .unwrap();

            zip.start_file("OEBPS/Images/map.png", opts).unwrap();
            zip.write_all(&png_bytes).unwrap();
            zip.finish().unwrap();
        }

        let book = BookRecord {
            id: 3,
            path: tmp.clone(),
            title: "Illustrated Novel".to_string(),
            author: "Author".to_string(),
            format: BookFormat::Epub,
            shelf: "books".to_string(),
            series: None,
            series_index: None,
            file_size: 4096,
            mtime: 0,
            progress: 0.0,
            current_page: 0,
            total_pages: 0,
            last_opened: 0,
            thumb_path: None,
        };

        let mut atlas = FontAtlas::new();
        let mut session = BookSession::open(
            &book,
            SAGE_WIDTH,
            SAGE_HEIGHT,
            ReaderPrefs::default(),
            MangaOptions::default(),
            &mut atlas,
        )
        .unwrap();
        assert_eq!(session.kind, ReaderKind::Text);
        let rendered = session.render_current_page(&mut atlas).unwrap();
        // Verify the dark inline map illustration actually rendered onto the page
        let dark_pixels = rendered.pixels.iter().filter(|&&p| p < 40).count();
        assert!(
            dark_pixels > 20_000,
            "expected >20k dark pixels from inline 200x120 illustration + prose, got {dark_pixels}"
        );

        let _ = std::fs::remove_file(&tmp);
    }
}
