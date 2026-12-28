use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BookFormat {
    Epub,
    Cbz,
    Pdf,
    Txt,
}

impl BookFormat {
    pub fn from_extension(ext: &str) -> Option<Self> {
        match ext.to_ascii_lowercase().as_str() {
            "epub" => Some(Self::Epub),
            "cbz" => Some(Self::Cbz),
            "pdf" => Some(Self::Pdf),
            "txt" | "md" => Some(Self::Txt),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Epub => "EPUB",
            Self::Cbz => "CBZ",
            Self::Pdf => "PDF",
            Self::Txt => "TXT",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "CBZ" => Self::Cbz,
            "PDF" => Self::Pdf,
            "TXT" => Self::Txt,
            _ => Self::Epub,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShelfKind {
    All,
    Reading,
    Books,
    Manga,
}

impl ShelfKind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Reading => "Reading",
            Self::Books => "Books",
            Self::Manga => "Manga",
        }
    }

    pub const fn db_tag(self) -> &'static str {
        match self {
            Self::Manga => "manga",
            _ => "books",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortOrder {
    #[default]
    Recent,
    Title,
    Author,
}

impl SortOrder {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Recent => "Recent",
            Self::Title => "Title",
            Self::Author => "Author",
        }
    }

    pub const fn next(self) -> Self {
        match self {
            Self::Recent => Self::Title,
            Self::Title => Self::Author,
            Self::Author => Self::Recent,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct LibraryFilter {
    pub shelf: Option<ShelfKind>,
    pub series: Option<String>,
    pub query: String,
    pub sort: SortOrder,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BookRecord {
    pub id: i64,
    pub path: PathBuf,
    pub title: String,
    pub author: String,
    pub format: BookFormat,
    pub shelf: String,
    pub series: Option<String>,
    pub series_index: Option<f32>,
    pub file_size: u64,
    pub mtime: i64,
    pub progress: f32,
    pub current_page: u32,
    pub total_pages: u32,
    pub last_opened: i64,
    pub thumb_path: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BookmarkRecord {
    pub id: i64,
    pub book_id: i64,
    pub page: u32,
    pub label: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct ReadingStats {
    pub today_pages: u32,
    pub today_secs: u64,
    /// Measured average seconds per page (0.0 if not enough data yet).
    pub avg_secs_per_page: f32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadingDay {
    /// Local calendar day index (days since 1970-01-01 in local timezone).
    pub day_key: i64,
    pub pages: u32,
    pub elapsed_secs: u64,
}

impl ReadingDay {
    /// 5-tier e-ink intensity level (`0` = none, `1..=4` = light wash to solid ink)
    /// driven by verified active reading minutes so dense prose and manga score fairly.
    pub const fn intensity_level(self) -> u8 {
        if self.elapsed_secs == 0 && self.pages == 0 {
            return 0;
        }
        let mins = self.elapsed_secs / 60;
        if mins >= 60 {
            4
        } else if mins >= 30 {
            3
        } else if mins >= 15 {
            2
        } else {
            1
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReadingHeatmap {
    pub today_key: i64,
    /// Chronological daily cells ending on `today_key`.
    pub days: Vec<ReadingDay>,
    pub current_streak: u32,
    pub longest_streak: u32,
    pub active_days: u32,
    pub total_pages: u32,
    pub total_secs: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LibrarySummary {
    pub books_count: usize,
    pub manga_count: usize,
    pub series_count: usize,
    pub in_progress_count: usize,
}

pub struct LibraryDb {
    conn: Connection,
}

impl LibraryDb {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)
            .with_context(|| format!("failed to open library db at {}", path.display()))?;
        let db = Self { conn };
        db.init_schema()?;
        Ok(db)
    }

    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        let db = Self { conn };
        db.init_schema()?;
        Ok(db)
    }

    fn init_schema(&self) -> Result<()> {
        self.conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             CREATE TABLE IF NOT EXISTS books (
                 id           INTEGER PRIMARY KEY AUTOINCREMENT,
                 path         TEXT NOT NULL UNIQUE,
                 title        TEXT NOT NULL,
                 author       TEXT NOT NULL,
                 format       TEXT NOT NULL,
                 shelf        TEXT NOT NULL DEFAULT 'books',
                 series       TEXT,
                 series_index REAL,
                 file_size    INTEGER NOT NULL DEFAULT 0,
                 mtime        INTEGER NOT NULL DEFAULT 0,
                 progress     REAL NOT NULL DEFAULT 0.0,
                 current_page INTEGER NOT NULL DEFAULT 0,
                 total_pages  INTEGER NOT NULL DEFAULT 0,
                 last_opened  INTEGER NOT NULL DEFAULT 0,
                 thumb_path   TEXT
             );
             CREATE INDEX IF NOT EXISTS idx_books_last_opened ON books(last_opened DESC);
             CREATE INDEX IF NOT EXISTS idx_books_shelf ON books(shelf);
             CREATE INDEX IF NOT EXISTS idx_books_title ON books(title COLLATE NOCASE);
             CREATE TABLE IF NOT EXISTS bookmarks (
                 id         INTEGER PRIMARY KEY AUTOINCREMENT,
                 book_id    INTEGER NOT NULL,
                 page       INTEGER NOT NULL,
                 label      TEXT NOT NULL DEFAULT '',
                 created_at INTEGER NOT NULL DEFAULT 0,
                 UNIQUE(book_id, page)
             );
             CREATE INDEX IF NOT EXISTS idx_bookmarks_book ON bookmarks(book_id, page ASC);
             CREATE TABLE IF NOT EXISTS reading_log (
                 book_id      INTEGER NOT NULL,
                 day_key      INTEGER NOT NULL,
                 pages        INTEGER NOT NULL DEFAULT 0,
                 elapsed_secs INTEGER NOT NULL DEFAULT 0,
                 PRIMARY KEY (book_id, day_key)
             );",
        )?;
        self.migrate_series_columns()?;
        Ok(())
    }

    fn migrate_series_columns(&self) -> Result<()> {
        let mut stmt = self.conn.prepare("PRAGMA table_info(books)")?;
        let cols: HashSet<String> = stmt
            .query_map([], |r| r.get::<_, String>(1))?
            .flatten()
            .collect();
        drop(stmt);

        if !cols.contains("series") {
            self.conn.execute("ALTER TABLE books ADD COLUMN series TEXT", [])?;
        }
        if !cols.contains("series_index") {
            self.conn
                .execute("ALTER TABLE books ADD COLUMN series_index REAL", [])?;
        }
        self.conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_books_series ON books(series)",
            [],
        )?;

        // Backfill series metadata for already-indexed books/manga (e.g. 115 One Piece
        // volumes already in library.db) without forcing a full re-index on boot.
        let mut q = self
            .conn
            .prepare("SELECT id, title, path FROM books WHERE series IS NULL")?;
        let rows: Vec<(i64, String, String)> = q
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .flatten()
            .collect();
        drop(q);

        for (id, title, path_s) in rows {
            let (series, idx) =
                crate::scanner::infer_series_from_title_and_path(&title, Path::new(&path_s));
            if let Some(s) = series {
                let _ = self.conn.execute(
                    "UPDATE books SET series = ?1, series_index = ?2 WHERE id = ?3",
                    params![s, idx.map(f64::from), id],
                );
            }
        }
        Ok(())
    }

    /// Look up `(mtime, file_size)` for an existing book path to skip unchanged files.
    pub fn file_fingerprint(&self, path: &Path) -> Result<Option<(i64, u64)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT mtime, file_size FROM books WHERE path = ?1")?;
        let path_str = path.to_string_lossy();
        let mut rows = stmt.query(params![path_str.as_ref()])?;
        if let Some(row) = rows.next()? {
            let mtime: i64 = row.get(0)?;
            let size: i64 = row.get(1)?;
            Ok(Some((mtime, size.max(0) as u64)))
        } else {
            Ok(None)
        }
    }

    /// Remove database rows whose files live under `root` and are no longer in `seen`
    /// (cleaning up deleted/moved books and their orphaned `.gray8` cover thumbnails).
    pub fn prune_missing_under(&self, root: &Path, seen: &HashSet<PathBuf>) -> Result<usize> {
        let mut stmt = self.conn.prepare("SELECT id, path, thumb_path FROM books")?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                PathBuf::from(r.get::<_, String>(1)?),
                r.get::<_, Option<String>>(2)?,
            ))
        })?;
        let mut to_delete: Vec<(i64, Option<String>)> = Vec::new();
        for row in rows {
            let (id, path, thumb) = row?;
            if path.starts_with(root) && !seen.contains(&path) {
                to_delete.push((id, thumb));
            }
        }
        drop(stmt);
        let pruned = to_delete.len();
        for (id, thumb) in to_delete {
            let _ = self
                .conn
                .execute("DELETE FROM bookmarks WHERE book_id = ?1", params![id]);
            self.conn
                .execute("DELETE FROM books WHERE id = ?1", params![id])?;
            if let Some(tp) = thumb {
                let _ = std::fs::remove_file(tp);
            }
        }
        Ok(pruned)
    }

    pub fn upsert_book(&self, book: &BookRecord) -> Result<i64> {
        let path_str = book.path.to_string_lossy();
        let thumb_str = book
            .thumb_path
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned());
        self.conn.execute(
            "INSERT INTO books (path, title, author, format, shelf, series, series_index, file_size, mtime, progress, current_page, total_pages, last_opened, thumb_path)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
             ON CONFLICT(path) DO UPDATE SET
                 title = excluded.title,
                 author = excluded.author,
                 format = excluded.format,
                 shelf = excluded.shelf,
                 series = COALESCE(excluded.series, books.series),
                 series_index = COALESCE(excluded.series_index, books.series_index),
                 file_size = excluded.file_size,
                 mtime = excluded.mtime,
                 thumb_path = COALESCE(excluded.thumb_path, books.thumb_path)",
            params![
                path_str.as_ref(),
                book.title,
                book.author,
                book.format.as_str(),
                book.shelf,
                book.series.as_deref(),
                book.series_index.map(f64::from),
                book.file_size as i64,
                book.mtime,
                f64::from(book.progress),
                book.current_page,
                book.total_pages,
                book.last_opened,
                thumb_str,
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn touch_opened(&self, book_id: i64, current_page: u32, total_pages: u32) -> Result<()> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let progress = if total_pages > 0 {
            (current_page as f64 / total_pages as f64).clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.conn.execute(
            "UPDATE books SET last_opened = ?1, current_page = ?2, total_pages = ?3, progress = ?4 WHERE id = ?5",
            params![now, current_page, total_pages, progress, book_id],
        )?;
        Ok(())
    }

    /// Explicitly set a book's reading progress (e.g., Mark Finished or Reset Progress).
    pub fn set_book_progress(
        &self,
        book_id: i64,
        current_page: u32,
        total_pages: u32,
        progress: f32,
    ) -> Result<()> {
        let clamped = f64::from(progress).clamp(0.0, 1.0);
        self.conn.execute(
            "UPDATE books SET current_page = ?1, total_pages = ?2, progress = ?3 WHERE id = ?4",
            params![current_page, total_pages, clamped, book_id],
        )?;
        Ok(())
    }

    pub fn is_bookmarked(&self, book_id: i64, page: u32) -> Result<bool> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM bookmarks WHERE book_id = ?1 AND page = ?2",
            params![book_id, page],
            |r| r.get(0),
        )?;
        Ok(count > 0)
    }

    /// Toggle a bookmark for `(book_id, page)`. Returns `true` if now bookmarked, `false` if removed.
    pub fn toggle_bookmark(&self, book_id: i64, page: u32, label: &str) -> Result<bool> {
        if self.is_bookmarked(book_id, page)? {
            self.conn.execute(
                "DELETE FROM bookmarks WHERE book_id = ?1 AND page = ?2",
                params![book_id, page],
            )?;
            Ok(false)
        } else {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            self.conn.execute(
                "INSERT OR REPLACE INTO bookmarks (book_id, page, label, created_at) VALUES (?1, ?2, ?3, ?4)",
                params![book_id, page, label, now],
            )?;
            Ok(true)
        }
    }

    pub fn list_bookmarks(&self, book_id: i64) -> Result<Vec<BookmarkRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, book_id, page, label, created_at FROM bookmarks WHERE book_id = ?1 ORDER BY page ASC",
        )?;
        let rows = stmt.query_map(params![book_id], |row| {
            Ok(BookmarkRecord {
                id: row.get(0)?,
                book_id: row.get(1)?,
                page: row.get(2)?,
                label: row.get(3)?,
                created_at: row.get(4)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Record a completed, verified page turn into today's reading ledger. Clamps
    /// idle pauses above 3 minutes so stepping away never skews reading-time estimates.
    pub fn record_reading_turn(&self, book_id: i64, elapsed_secs: u64) -> Result<()> {
        self.record_reading_turn_on_day(book_id, current_day_key(), elapsed_secs)
    }

    /// Record a verified page turn on an explicit local `day_key`.
    pub fn record_reading_turn_on_day(
        &self,
        book_id: i64,
        day_key: i64,
        elapsed_secs: u64,
    ) -> Result<()> {
        let clamped = elapsed_secs.clamp(2, 180) as i64;
        self.conn.execute(
            "INSERT INTO reading_log (book_id, day_key, pages, elapsed_secs)
             VALUES (?1, ?2, 1, ?3)
             ON CONFLICT(book_id, day_key) DO UPDATE SET
                 pages = pages + 1,
                 elapsed_secs = elapsed_secs + excluded.elapsed_secs",
            params![book_id, day_key, clamped],
        )?;
        Ok(())
    }

    /// Record an aggregate day entry (used for simulator demo history & tests).
    pub fn record_reading_day_totals(
        &self,
        book_id: i64,
        day_key: i64,
        pages: u32,
        elapsed_secs: u64,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO reading_log (book_id, day_key, pages, elapsed_secs)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(book_id, day_key) DO UPDATE SET
                 pages = pages + excluded.pages,
                 elapsed_secs = elapsed_secs + excluded.elapsed_secs",
            params![book_id, day_key, i64::from(pages), elapsed_secs as i64],
        )?;
        Ok(())
    }

    /// Query today's total reading pages/time and measured seconds-per-page pace.
    pub fn reading_stats_today(&self, book_id: Option<i64>) -> Result<ReadingStats> {
        let day_key = current_day_key();
        let (today_pages, today_secs): (i64, i64) = self.conn.query_row(
            "SELECT COALESCE(SUM(pages), 0), COALESCE(SUM(elapsed_secs), 0)
             FROM reading_log WHERE day_key = ?1",
            params![day_key],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;

        let (pace_pages, pace_secs): (i64, i64) = if let Some(bid) = book_id {
            self.conn.query_row(
                "SELECT COALESCE(SUM(pages), 0), COALESCE(SUM(elapsed_secs), 0)
                 FROM reading_log WHERE book_id = ?1",
                params![bid],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?
        } else {
            (today_pages, today_secs)
        };

        let avg = if pace_pages >= 2 && pace_secs > 0 {
            pace_secs as f32 / pace_pages as f32
        } else {
            0.0
        };

        Ok(ReadingStats {
            today_pages: today_pages.max(0) as u32,
            today_secs: today_secs.max(0) as u64,
            avg_secs_per_page: avg,
        })
    }

    /// Return pages read per day over the trailing 7-day window (`[today-6 ..= today]`).
    pub fn reading_week_days(&self) -> Result<[u32; 7]> {
        let today = current_day_key();
        let start = today - 6;
        let mut out = [0u32; 7];
        let mut stmt = self.conn.prepare(
            "SELECT day_key, COALESCE(SUM(pages), 0)
             FROM reading_log WHERE day_key >= ?1 AND day_key <= ?2
             GROUP BY day_key",
        )?;
        let rows = stmt.query_map(params![start, today], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
        })?;
        for row in rows {
            let (dk, pages) = row?;
            let idx = (dk - start) as usize;
            if idx < 7 {
                out[idx] = pages.max(0) as u32;
            }
        }
        Ok(out)
    }

    /// Build a full GitHub-style daily reading activity heatmap covering the trailing
    /// `span_days` (typically `371` = 53 weeks) plus all-time streak & time totals.
    pub fn reading_heatmap(&self, span_days: usize) -> Result<ReadingHeatmap> {
        let today = current_day_key();
        let span = span_days.max(7);
        let start = today - (span as i64 - 1);

        let mut stmt = self.conn.prepare(
            "SELECT day_key, COALESCE(SUM(pages), 0), COALESCE(SUM(elapsed_secs), 0)
             FROM reading_log
             GROUP BY day_key
             ORDER BY day_key ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?.max(0) as u32,
                r.get::<_, i64>(2)?.max(0) as u64,
            ))
        })?;

        let mut by_day: HashMap<i64, (u32, u64)> = HashMap::new();
        let mut active_keys: Vec<i64> = Vec::new();
        let mut total_pages = 0u32;
        let mut total_secs = 0u64;

        for row in rows {
            let (dk, pages, secs) = row?;
            if pages > 0 || secs > 0 {
                by_day.insert(dk, (pages, secs));
                active_keys.push(dk);
                total_pages = total_pages.saturating_add(pages);
                total_secs = total_secs.saturating_add(secs);
            }
        }

        // Longest streak across all recorded days
        let mut longest_streak = 0u32;
        let mut run = 0u32;
        let mut prev_dk: Option<i64> = None;
        for &dk in &active_keys {
            if prev_dk.is_some_and(|p| dk == p + 1) {
                run += 1;
            } else {
                run = 1;
            }
            longest_streak = longest_streak.max(run);
            prev_dk = Some(dk);
        }

        // Current streak: anchored at today if read today, or yesterday if not read yet today
        let mut current_streak = 0u32;
        let anchor = if by_day.contains_key(&today) {
            Some(today)
        } else if by_day.contains_key(&(today - 1)) {
            Some(today - 1)
        } else {
            None
        };
        if let Some(mut cursor) = anchor {
            while by_day.contains_key(&cursor) {
                current_streak += 1;
                cursor -= 1;
            }
        }

        let mut days = Vec::with_capacity(span);
        for offset in 0..span {
            let dk = start + offset as i64;
            let (pages, elapsed_secs) = by_day.get(&dk).copied().unwrap_or((0, 0));
            days.push(ReadingDay {
                day_key: dk,
                pages,
                elapsed_secs,
            });
        }

        Ok(ReadingHeatmap {
            today_key: today,
            days,
            current_streak,
            longest_streak,
            active_days: active_keys.len() as u32,
            total_pages,
            total_secs,
        })
    }

    /// Lightweight library shelf & series counts for the Home screen overview.
    pub fn library_summary(&self) -> Result<LibrarySummary> {
        let books_count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM books WHERE shelf = 'books'",
            [],
            |r| r.get(0),
        )?;
        let manga_count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM books WHERE shelf = 'manga'",
            [],
            |r| r.get(0),
        )?;
        let series_count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM (SELECT series FROM books WHERE series IS NOT NULL GROUP BY series HAVING COUNT(*) >= 2)",
            [],
            |r| r.get(0),
        )?;
        let in_progress_count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM books WHERE progress > 0.0 AND progress < 0.99",
            [],
            |r| r.get(0),
        )?;
        Ok(LibrarySummary {
            books_count: books_count.max(0) as usize,
            manga_count: manga_count.max(0) as usize,
            series_count: series_count.max(0) as usize,
            in_progress_count: in_progress_count.max(0) as usize,
        })
    }

    /// Return the most recently opened books across all shelves (independent of active
    /// Library filters) for the Home page "At Your Desk" & "Up Next" shelves.
    pub fn home_recent_books(&self, limit: usize) -> Result<Vec<BookRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, path, title, author, format, shelf, series, series_index, file_size, mtime, progress, current_page, total_pages, last_opened, thumb_path
             FROM books
             ORDER BY last_opened DESC, mtime DESC, title COLLATE NOCASE ASC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit.max(1) as i64], map_book_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn count(&self) -> Result<usize> {
        let c: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM books", [], |row| row.get(0))?;
        Ok(c.max(0) as usize)
    }

    pub fn list(&self, filter: &LibraryFilter) -> Result<Vec<BookRecord>> {
        let mut sql = String::from(
            "SELECT id, path, title, author, format, shelf, series, series_index, file_size, mtime, progress, current_page, total_pages, last_opened, thumb_path
             FROM books WHERE 1=1",
        );
        let mut owned_params: Vec<rusqlite::types::Value> = Vec::new();

        match filter.shelf.unwrap_or(ShelfKind::All) {
            ShelfKind::All => {}
            ShelfKind::Reading => {
                sql.push_str(" AND progress > 0.0 AND progress < 0.99");
            }
            ShelfKind::Books => {
                sql.push_str(" AND shelf = 'books'");
            }
            ShelfKind::Manga => {
                sql.push_str(" AND shelf = 'manga'");
            }
        }

        if let Some(ref ser) = filter.series {
            sql.push_str(" AND series = ?");
            owned_params.push(rusqlite::types::Value::Text(ser.clone()));
        }

        let trimmed = filter.query.trim();
        if !trimmed.is_empty() {
            sql.push_str(" AND (title LIKE ? COLLATE NOCASE OR author LIKE ? COLLATE NOCASE)");
            let pat = format!("%{trimmed}%");
            owned_params.push(rusqlite::types::Value::Text(pat.clone()));
            owned_params.push(rusqlite::types::Value::Text(pat));
        }

        if filter.series.is_some() {
            // Inside a series drill-down, always keep natural volume order cleanly.
            sql.push_str(" ORDER BY COALESCE(series_index, 99999.0) ASC, title COLLATE NOCASE ASC");
        } else {
            match filter.sort {
                SortOrder::Recent => {
                    sql.push_str(" ORDER BY last_opened DESC, mtime DESC, title COLLATE NOCASE ASC");
                }
                SortOrder::Title => {
                    sql.push_str(" ORDER BY title COLLATE NOCASE ASC");
                }
                SortOrder::Author => {
                    sql.push_str(" ORDER BY author COLLATE NOCASE ASC, title COLLATE NOCASE ASC");
                }
            }
        }

        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(owned_params.iter()), map_book_row)?;
        let mut books = Vec::new();
        for row in rows {
            books.push(row?);
        }
        Ok(books)
    }

    /// Look up the immediately following volume in the same series (if any).
    pub fn next_volume_in_series(&self, current: &BookRecord) -> Result<Option<BookRecord>> {
        let Some(ref ser) = current.series else {
            return Ok(None);
        };
        let cur_idx = f64::from(current.series_index.unwrap_or(0.0));
        let mut stmt = self.conn.prepare(
            "SELECT id, path, title, author, format, shelf, series, series_index, file_size, mtime, progress, current_page, total_pages, last_opened, thumb_path
             FROM books
             WHERE series = ?1 AND id != ?2 AND COALESCE(series_index, 99999.0) > ?3
             ORDER BY COALESCE(series_index, 99999.0) ASC, title COLLATE NOCASE ASC
             LIMIT 1",
        )?;
        let mut rows = stmt.query_map(params![ser, current.id, cur_idx], map_book_row)?;
        match rows.next() {
            Some(r) => Ok(Some(r?)),
            None => Ok(None),
        }
    }

    /// Seed realistic sample books and manga for the macOS simulator & empty-device demos.
    pub fn seed_demo_books(&self) -> Result<()> {
        if self.count()? > 0 {
            return Ok(());
        }
        let samples = [
            ("The Way of Kings", "Brandon Sanderson", BookFormat::Epub, "books", 0.64, 642, 1007, 1734900000),
            ("Vagabond Vol. 01", "Takehiko Inoue", BookFormat::Cbz, "manga", 0.38, 84, 220, 1734890000),
            ("Dune", "Frank Herbert", BookFormat::Epub, "books", 0.21, 128, 612, 1734880000),
            ("Berserk Vol. 01", "Kentaro Miura", BookFormat::Cbz, "manga", 0.85, 190, 224, 1734870000),
            ("Designing Data-Intensive Applications", "Martin Kleppmann", BookFormat::Pdf, "books", 0.47, 260, 550, 1734860000),
            ("Vinland Saga Vol. 01", "Makoto Yukimura", BookFormat::Cbz, "manga", 0.0, 0, 214, 1734850000),
            ("Mistborn: The Final Empire", "Brandon Sanderson", BookFormat::Epub, "books", 1.0, 541, 541, 1734840000),
            ("Blame! Vol. 01", "Tsutomu Nihei", BookFormat::Cbz, "manga", 0.12, 26, 218, 1734830000),
            ("Crafting Interpreters", "Robert Nystrom", BookFormat::Epub, "books", 0.55, 340, 620, 1734820000),
            ("Dorohedoro Vol. 01", "Q Hayashida", BookFormat::Cbz, "manga", 0.0, 0, 180, 1734810000),
            ("Project Hail Mary", "Andy Weir", BookFormat::Epub, "books", 0.08, 38, 476, 1734800000),
            ("Monster Vol. 01", "Naoki Urasawa", BookFormat::Cbz, "manga", 0.72, 152, 210, 1734790000),
        ];

        for (idx, (title, author, fmt, shelf, prog, cur, total, opened)) in samples.iter().enumerate() {
            let demo_path = PathBuf::from(format!(
                "/mnt/onboard/demo_{idx:02}.{}",
                fmt.as_str().to_ascii_lowercase()
            ));
            let (series, series_index) =
                crate::scanner::infer_series_from_title_and_path(title, &demo_path);
            self.upsert_book(&BookRecord {
                id: 0,
                path: demo_path,
                title: (*title).to_string(),
                author: (*author).to_string(),
                format: *fmt,
                shelf: (*shelf).to_string(),
                series,
                series_index,
                file_size: 4_200_000,
                mtime: *opened,
                progress: *prog,
                current_page: *cur,
                total_pages: *total,
                last_opened: *opened,
                thumb_path: None,
            })?;
        }
        Ok(())
    }
}

fn map_book_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<BookRecord> {
    let path_s: String = row.get(1)?;
    let fmt_s: String = row.get(4)?;
    let series_idx: Option<f64> = row.get(7)?;
    let thumb_s: Option<String> = row.get(14)?;
    Ok(BookRecord {
        id: row.get(0)?,
        path: PathBuf::from(path_s),
        title: row.get(2)?,
        author: row.get(3)?,
        format: BookFormat::from_db(&fmt_s),
        shelf: row.get(5)?,
        series: row.get(6)?,
        series_index: series_idx.map(|v| v as f32),
        file_size: row.get::<_, i64>(8)?.max(0) as u64,
        mtime: row.get(9)?,
        progress: row.get::<_, f64>(10)? as f32,
        current_page: row.get(11)?,
        total_pages: row.get(12)?,
        last_opened: row.get(13)?,
        thumb_path: thumb_s.map(PathBuf::from),
    })
}

/// Current local calendar day index (days since 1970-01-01 in the device's local
/// timezone) so evening/morning reading always lands on the right calendar square.
pub fn current_day_key() -> i64 {
    let unix_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as libc::time_t)
        .unwrap_or(0);
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let ok = unsafe { !libc::localtime_r(&unix_secs, &mut tm).is_null() };
    if ok {
        days_from_civil(
            tm.tm_year + 1900,
            (tm.tm_mon + 1).clamp(1, 12) as u32,
            tm.tm_mday.clamp(1, 31) as u32,
        )
    } else {
        #[allow(clippy::unnecessary_cast)]
        let secs_i64 = unix_secs as i64;
        secs_i64.div_euclid(86_400)
    }
}

/// Howard Hinnant's exact proleptic Gregorian `(y, m, d)` -> days since 1970-01-01.
pub fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let y = i64::from(year) - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = (y - era * 400) as u64;
    let m = u64::from(month);
    let d = u64::from(day);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

/// Exact inverse: days since 1970-01-01 -> `(year, month 1..=12, day 1..=31)`.
pub fn civil_from_days(day_key: i64) -> (i32, u32, u32) {
    let z = day_key + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = (y + i64::from(m <= 2)) as i32;
    (year, m as u32, d as u32)
}

/// ISO weekday for a `day_key`: `0 = Monday .. 6 = Sunday`.
pub fn weekday_from_day_key(day_key: i64) -> u32 {
    (day_key + 3).rem_euclid(7) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_db_filters_and_sorts() {
        let db = LibraryDb::open_in_memory().unwrap();
        db.seed_demo_books().unwrap();
        assert_eq!(db.count().unwrap(), 12);

        let manga = db
            .list(&LibraryFilter {
                shelf: Some(ShelfKind::Manga),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(manga.len(), 6);

        let search = db
            .list(&LibraryFilter {
                query: "sanderson".to_string(),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(search.len(), 2);
    }

    #[test]
    fn bookmarks_toggle_and_list() {
        let db = LibraryDb::open_in_memory().unwrap();
        db.seed_demo_books().unwrap();
        let books = db.list(&LibraryFilter::default()).unwrap();
        let book_id = books[0].id;

        assert!(!db.is_bookmarked(book_id, 12).unwrap());
        assert!(db.toggle_bookmark(book_id, 12, "Chapter I").unwrap());
        assert!(db.is_bookmarked(book_id, 12).unwrap());
        assert!(db.toggle_bookmark(book_id, 4, "Prologue").unwrap());

        let list = db.list_bookmarks(book_id).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].page, 4);
        assert_eq!(list[1].page, 12);

        assert!(!db.toggle_bookmark(book_id, 12, "Chapter I").unwrap());
        assert_eq!(db.list_bookmarks(book_id).unwrap().len(), 1);
    }

    #[test]
    fn reading_stats_tracks_pace_and_today_totals() {
        let db = LibraryDb::open_in_memory().unwrap();
        db.seed_demo_books().unwrap();
        let books = db.list(&LibraryFilter::default()).unwrap();
        let book_id = books[0].id;

        db.record_reading_turn(book_id, 30).unwrap();
        db.record_reading_turn(book_id, 50).unwrap();
        db.record_reading_turn(book_id, 9999).unwrap(); // clamped to 180s

        let st = db.reading_stats_today(Some(book_id)).unwrap();
        assert_eq!(st.today_pages, 3);
        assert_eq!(st.today_secs, 30 + 50 + 180);
        assert!((st.avg_secs_per_page - (260.0 / 3.0)).abs() < 0.1);

        let week = db.reading_week_days().unwrap();
        assert_eq!(week[6], 3);
        assert_eq!(week[0], 0);
    }
}
