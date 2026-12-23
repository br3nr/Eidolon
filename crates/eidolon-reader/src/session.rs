//! Unified `BookSession` with sliding-window `N±1` pre-rendered grayscale bitmap
//! caching and background lookahead worker for instant page turns.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use anyhow::Result;
use eidolon_gfx::FontAtlas;
use eidolon_library::{BookFormat, BookRecord};

use crate::epub::{build_demo_text_book, load_epub, load_plain_text, ParsedTextBook};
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
        let (kind, backend) = match book.format {
            BookFormat::Cbz => {
                let vol = if book.path.exists() {
                    MangaVolume::open_cbz(&book.path, manga_opts)?
                } else {
                    MangaVolume::demo(&book.title, manga_opts)
                };
                (
                    ReaderKind::Manga,
                    SessionBackend::Manga {
                        volume: Arc::new(vol),
                    },
                )
            }
            BookFormat::Epub => {
                let raw = if book.path.exists() {
                    load_epub(&book.path)?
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
            BookFormat::Txt | BookFormat::Pdf => {
                let raw = if book.path.exists() && book.format == BookFormat::Txt {
                    load_plain_text(&book.path)?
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
                .step_by(10.max(1))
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
                // Offload CBZ decode + KCC resize/dithering to background worker thread.
                let vol = volume.clone();
                let cache = self.cache.clone();
                let w = self.width;
                let h = self.height;
                std::thread::spawn(move || {
                    for p in neighbors {
                        if cache.lock().unwrap().contains_key(&p) {
                            continue;
                        }
                        if let Ok(buf) = vol.render_page(p, w, h) {
                            cache.lock().unwrap().insert(p, Arc::new(buf));
                        }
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
}
