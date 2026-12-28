use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use eidolon_addons::{
    download_asset, fetch_provider_catalog, fetch_provider_catalog_with_query, fetch_sub_catalog,
    AddonRegistry, CatalogItem,
};
use eidolon_gfx::{Canvas, FontAtlas};
use eidolon_hal::{
    Button, DeviceInfo, Display, InputEvent, Rect, RefreshMode, RefreshReport, SystemControl,
    SystemStatus, TouchPhase,
};
use eidolon_library::{
    build_and_cache_hd_cover, extract_book_cover_bytes, load_thumbnail, simple_hash_key,
    BookRecord, BookmarkRecord, LibraryDb, LibraryFilter, LibrarySummary, RawThumbnail,
    ReadingHeatmap, ReadingStats, ShelfKind, SortOrder,
};
use eidolon_notes::{export_page_svg, Notebook, NotesDb, PageTemplate, PenTool, StrokePoint, VectorStroke};
use eidolon_reader::{BookSession, MangaOptions, PageRender, ReaderKind, ReaderPrefs};

use crate::render;
use crate::settings::UserSettings;

/// Stacked multi-volume series card synthesized from books sharing `series: Some(name)`.
#[derive(Debug, Clone)]
pub struct SeriesStack {
    pub name: String,
    pub author: String,
    pub volume_count: usize,
    pub finished_count: usize,
    /// Index into `EidolonApp::books` for the representative active/first volume cover.
    pub cover_book_idx: usize,
    pub active_vol_label: String,
    pub progress: f32,
}

/// Top-level Library display entry: either a standalone book or a stacked multi-volume series.
#[derive(Debug, Clone)]
pub enum LibraryEntry {
    Book(usize),
    Series(SeriesStack),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Home,
    Library,
    Notes,
    Addons,
    Bench,
    Reader,
    Sleep,
    UsbConnected,
}

impl Screen {
    pub const ALL: [Screen; 5] = [
        Screen::Home,
        Screen::Library,
        Screen::Notes,
        Screen::Addons,
        Screen::Bench,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Home => "Home",
            Self::Library => "Library",
            Self::Notes => "Notes",
            Self::Addons => "Catalogs",
            Self::Bench => "Tools",
            Self::Reader => "Reader",
            Self::Sleep => "Resting",
            Self::UsbConnected => "USB Storage",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryViewMode {
    Grid,
    List,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Overlay {
    None,
    QuickDrawer,
    BookDetail(usize),
    Search,
    ReaderHud,
    ReaderToc,
    NotebookPicker,
    UsbPrompt,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Noop,
    SwitchScreen(Screen),
    ToggleQuickDrawer,
    CloseOverlay,
    SelectShelf(ShelfKind),
    OpenSeries(String),
    CloseSeries,
    CycleSort,
    ToggleViewMode,
    OpenSearch,
    SearchKey(char),
    SearchBackspace,
    SearchClear,
    PrevPage,
    NextPage,
    OpenBook(usize),
    BookMarkFinished(usize),
    BookResetProgress(usize),
    StartReading(usize),
    StartReadingById(i64),
    OpenShelfFromHome(ShelfKind),
    ToggleHeatmapRange,
    OpenNextVolume,
    CloseReader,
    ToggleReaderHud,
    OpenReaderToc,
    ToggleBookmark,
    SetTocBookmarksTab(bool),
    ClearReaderAnnotations,
    JumpToPage(usize),
    ReaderJumpDelta(i32),
    ReaderFontDelta(i8),
    ReaderCycleMargin,
    ReaderCycleFont,
    MangaToggleCrop,
    MangaToggleSplit,
    MangaToggleRtl,
    MangaToggleDither,
    MangaGammaDelta(i8),
    MangaCycleFlash,
    AdjustBrightness(i8),
    SetBrightness(u8),
    AdjustWarmth(i8),
    SetWarmth(u8),
    ToggleWifi,
    ToggleWifiServer,
    ToggleSwapButtons,
    ToggleNightMode,
    CycleAutoSleep,
    CycleSleepStyle,
    FullRefresh,
    Sleep,
    StartUsbMode,
    DismissUsbPrompt,
    ExitToNickel,
    BenchRefresh(RefreshMode),
    ClearSketch,
    NotesSelectNotebook(usize),
    NotesNewNotebook,
    OpenNotebookPicker,
    NotesSelectTool(PenTool),
    NotesCycleTemplate,
    NotesPrevPage,
    NotesNextPage,
    NotesAddPage,
    NotesUndo,
    NotesRedo,
    NotesClearPage,
    NotesExportSvg,
    AddonsBrowseProvider(usize),
    AddonsLoadDemoCatalog,
    AddonsBackToProviders,
    AddonsOpenSubCatalog(usize),
    AddonsSearchCatalog,
    AddonsDownloadItem(usize),
}

#[derive(Debug, Clone)]
pub struct HitTarget {
    pub rect: Rect,
    pub action: Action,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppSignal {
    Continue,
    ToggleWifiServer,
    EnterUsbMode,
    ExitToNickel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EdgeSwipeKind {
    Brightness,
    Warmth,
}

#[derive(Debug, Clone, Copy)]
struct EdgeSwipeState {
    kind: EdgeSwipeKind,
    start_x: i32,
    start_y: i32,
    start_val: u8,
    last_val: u8,
    engaged: bool,
    shown_toast: bool,
    last_toast_flush: Instant,
}

#[derive(Debug, Clone, Copy)]
pub struct StrokeSegment {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
    pub width: i32,
    pub erase: bool,
}

struct DownloadOutcome {
    title: String,
    result: std::result::Result<PathBuf, String>,
}

#[derive(Debug, Clone, Copy)]
struct PendingReadingTurn {
    book_id: i64,
    elapsed_secs: u64,
}

pub struct EidolonApp {
    pub screen: Screen,
    pub view_mode: LibraryViewMode,
    pub overlay: Overlay,
    pub filter: LibraryFilter,
    pub page: usize,
    pub books: Vec<BookRecord>,
    pub entries: Vec<LibraryEntry>,
    pub home_recent: Vec<BookRecord>,
    pub library_summary: LibrarySummary,
    pub device_info: DeviceInfo,
    pub system_status: SystemStatus,
    pub wifi_server_active: bool,
    pub wifi_server_info: Option<String>,
    pub input_probe: Vec<String>,
    pub last_refresh: Option<RefreshReport>,
    pub last_event_text: String,
    pub last_touch_pos: Option<(i32, i32)>,
    pub scanning: bool,
    pub settings: UserSettings,
    settings_path: Option<PathBuf>,
    sleep_return_screen: Screen,
    reader_return_screen: Screen,
    sleep_saved_brightness: Option<u8>,
    sleep_ignore_power_until: Option<Instant>,
    pending_suspend_at: Option<Instant>,
    usb_was_connected: bool,
    usb_prompt_dismissed: bool,
    pub reader: Option<BookSession>,
    pub reader_page: Option<PageRender>,
    pub reader_bookmarks: Vec<BookmarkRecord>,
    pub toc_show_bookmarks: bool,
    pub reader_page_annotations: Vec<VectorStroke>,
    pub next_volume_book: Option<BookRecord>,
    pub reading_stats: ReadingStats,
    pub reading_week: [u32; 7],
    pub reading_heatmap: ReadingHeatmap,
    pub heatmap_full_year: bool,
    page_entered_at: Instant,
    session_counted_pages: HashSet<usize>,
    session_pending_turns: Vec<PendingReadingTurn>,
    session_qualified_secs: u64,
    session_committed: bool,
    pub reader_prefs: ReaderPrefs,
    pub manga_opts: MangaOptions,
    pub turns_since_flash: u32,
    library_turns_since_flash: u32,
    pub bench_counter: u32,
    pub bench_toggle: bool,
    pub sketch_rect: Rect,
    pub sketch_strokes: Vec<StrokeSegment>,
    pub notes_db: NotesDb,
    pub notes_export_dir: PathBuf,
    pub notebooks: Vec<Notebook>,
    pub active_notebook_idx: usize,
    pub active_note_page: u32,
    pub active_pen_tool: PenTool,
    pub active_note_strokes: Vec<VectorStroke>,
    pub notes_redo_stack: Vec<VectorStroke>,
    pub notes_status: String,
    pub addons_registry: AddonRegistry,
    pub addons_download_dir: PathBuf,
    pub addons_thumb_dir: PathBuf,
    pub active_catalog_title: Option<String>,
    pub active_provider_idx: Option<usize>,
    pub catalog_query: String,
    pub catalog_items: Vec<CatalogItem>,
    pub addons_status: String,
    pub downloading_title: Option<String>,
    pending_download_rx: Option<Receiver<DownloadOutcome>>,
    active_stroke_buf: Vec<StrokePoint>,
    active_stroke_tool: PenTool,
    active_stroke_bounds: Option<Rect>,
    last_pen_pos: Option<(i32, i32)>,
    last_stylus_at: Option<Instant>,
    last_ink_flush: Instant,
    edge_swipe: Option<EdgeSwipeState>,
    touch_down_pos: Option<(i32, i32)>,
    pub hits: Vec<HitTarget>,
    thumb_cache: HashMap<PathBuf, Option<Arc<RawThumbnail>>>,
    sleep_hd_cache: Option<(i64, u32, u32, Arc<RawThumbnail>)>,
    pub atlas: FontAtlas,
    pub canvas: Canvas,
    needs_redraw: Option<RefreshMode>,
}

impl EidolonApp {
    pub fn new(
        device_info: DeviceInfo,
        system_status: SystemStatus,
        input_probe: Vec<String>,
        db: &LibraryDb,
    ) -> Result<Self> {
        let filter = LibraryFilter {
            shelf: Some(ShelfKind::All),
            query: String::new(),
            sort: SortOrder::Recent,
            series: None,
        };
        let books = db.list(&filter)?;
        let canvas = Canvas::new(device_info.width, device_info.height);
        let notes_db = NotesDb::open_in_memory()?;
        let notebooks = notes_db.list_notebooks()?;
        let active_note_strokes = if let Some(nb) = notebooks.first() {
            notes_db.load_strokes(nb.id, 0)?
        } else {
            Vec::new()
        };
        let reading_stats = db.reading_stats_today(None).unwrap_or_default();
        let reading_week = db.reading_week_days().unwrap_or([0; 7]);
        let reading_heatmap = db.reading_heatmap(371).unwrap_or_default();
        let home_recent = db.home_recent_books(12).unwrap_or_default();
        let library_summary = db.library_summary().unwrap_or_default();
        let entries = build_library_entries(&books, &filter);
        Ok(Self {
            screen: Screen::Home,
            view_mode: LibraryViewMode::Grid,
            overlay: Overlay::None,
            filter,
            page: 0,
            books,
            entries,
            home_recent,
            library_summary,
            device_info,
            system_status,
            wifi_server_active: false,
            wifi_server_info: None,
            input_probe,
            last_refresh: None,
            last_event_text: "Ready — tap screen, press page buttons, or write with stylus".to_string(),
            last_touch_pos: None,
            scanning: false,
            settings: UserSettings::default(),
            settings_path: None,
            sleep_return_screen: Screen::Home,
            reader_return_screen: Screen::Home,
            sleep_saved_brightness: None,
            sleep_ignore_power_until: None,
            pending_suspend_at: None,
            usb_was_connected: system_status.usb_connected,
            usb_prompt_dismissed: false,
            reader: None,
            reader_page: None,
            reader_bookmarks: Vec::new(),
            toc_show_bookmarks: false,
            reader_page_annotations: Vec::new(),
            next_volume_book: None,
            reading_stats,
            reading_week,
            reading_heatmap,
            heatmap_full_year: false,
            page_entered_at: Instant::now(),
            session_counted_pages: HashSet::new(),
            session_pending_turns: Vec::new(),
            session_qualified_secs: 0,
            session_committed: false,
            reader_prefs: ReaderPrefs::default(),
            manga_opts: MangaOptions::default(),
            turns_since_flash: 0,
            library_turns_since_flash: 0,
            bench_counter: 0,
            bench_toggle: false,
            sketch_rect: Rect::new(44, 1280, 1352, 568),
            sketch_strokes: Vec::new(),
            notes_db,
            notes_export_dir: PathBuf::from("out/notes"),
            notebooks,
            active_notebook_idx: 0,
            active_note_page: 0,
            active_pen_tool: PenTool::MediumPen,
            active_note_strokes,
            notes_redo_stack: Vec::new(),
            notes_status: "MPP 2.0 A2 direct ink active — strokes auto-save to SQLite".to_string(),
            addons_registry: AddonRegistry::default(),
            addons_download_dir: PathBuf::from("out/downloads"),
            addons_thumb_dir: PathBuf::from("out/thumbs"),
            active_catalog_title: None,
            active_provider_idx: None,
            catalog_query: String::new(),
            catalog_items: Vec::new(),
            addons_status: "Edit /mnt/onboard/.adds/eidolon/addons.json to add OPDS or manifest.json URLs.".to_string(),
            downloading_title: None,
            pending_download_rx: None,
            active_stroke_buf: Vec::new(),
            active_stroke_tool: PenTool::MediumPen,
            active_stroke_bounds: None,
            last_pen_pos: None,
            last_stylus_at: None,
            last_ink_flush: Instant::now(),
            edge_swipe: None,
            touch_down_pos: None,
            hits: Vec::new(),
            thumb_cache: HashMap::new(),
            sleep_hd_cache: None,
            atlas: FontAtlas::new(),
            canvas,
            needs_redraw: Some(RefreshMode::FullClear),
        })
    }

    /// Attach a persistent on-device SQLite notes database and SVG export path.
    pub fn attach_notes_storage(&mut self, db_path: &std::path::Path, export_dir: PathBuf) -> Result<()> {
        self.notes_db = NotesDb::open(db_path)?;
        self.notes_export_dir = export_dir;
        self.notebooks = self.notes_db.list_notebooks()?;
        self.active_notebook_idx = 0;
        self.active_note_page = 0;
        self.reload_active_note_strokes()?;
        Ok(())
    }

    /// Attach a persistent on-device `addons.json` registry and download directory.
    pub fn attach_addons_storage(
        &mut self,
        registry_path: &std::path::Path,
        download_dir: PathBuf,
        thumb_dir: PathBuf,
    ) -> Result<()> {
        self.addons_registry = AddonRegistry::load_or_init(registry_path)?;
        self.addons_download_dir = download_dir;
        self.addons_thumb_dir = thumb_dir;
        Ok(())
    }

    pub fn active_notebook(&self) -> Option<&Notebook> {
        self.notebooks.get(self.active_notebook_idx)
    }

    fn reload_active_note_strokes(&mut self) -> Result<()> {
        self.notes_redo_stack.clear();
        if let Some(nb) = self.notebooks.get(self.active_notebook_idx) {
            self.active_note_strokes = self.notes_db.load_strokes(nb.id, self.active_note_page)?;
        } else {
            self.active_note_strokes.clear();
        }
        Ok(())
    }

    /// Attach persistent settings (`settings.json`) and apply them immediately.
    pub fn attach_settings(&mut self, path: PathBuf) {
        let loaded = UserSettings::load_or_default(&path);
        let mut prefs = loaded.reader_prefs();
        prefs.font_family = self.atlas.font_family_by_name(&loaded.reader_font);
        self.reader_prefs = prefs;
        self.manga_opts = loaded.manga_options();
        self.view_mode = if loaded.list_view {
            LibraryViewMode::List
        } else {
            LibraryViewMode::Grid
        };
        self.settings = loaded;
        self.settings_path = Some(path);
    }

    /// Scan `/mnt/onboard/fonts/` for custom `.ttf`/`.otf` reading fonts and re-apply
    /// the user's saved `reader_font` preference.
    pub fn load_user_fonts(&mut self, dir: &std::path::Path) -> usize {
        let count = self.atlas.load_user_fonts(dir);
        self.reader_prefs.font_family = self.atlas.font_family_by_name(&self.settings.reader_font);
        count
    }

    fn save_settings(&mut self) {
        self.settings.font_size = self.reader_prefs.font_size;
        self.settings.margin_x = self.reader_prefs.margin_x;
        self.settings.reader_font = self.atlas.font_display_name(self.reader_prefs.font_family);
        self.settings.manga_auto_crop = self.manga_opts.auto_crop;
        self.settings.manga_split_spreads = self.manga_opts.split_spreads;
        self.settings.manga_rtl = self.manga_opts.rtl;
        self.settings.manga_gamma = self.manga_opts.gamma;
        self.settings.manga_atkinson =
            self.manga_opts.dither == eidolon_reader::DitherMode::Atkinson1Bit;
        self.settings.list_view = self.view_mode == LibraryViewMode::List;
        if let Some(ref path) = self.settings_path {
            let _ = self.settings.save(path);
        }
    }

    /// Return the book to showcase on the Sleep Screen (active reader book or most recent book).
    pub fn sleep_cover_book(&self) -> Option<BookRecord> {
        if let Some(ref session) = self.reader {
            if let Some(found) = self
                .home_recent
                .iter()
                .chain(self.books.iter())
                .find(|b| b.id == session.book_id)
            {
                return Some(found.clone());
            }
        }
        self.home_recent
            .first()
            .or_else(|| self.books.first())
            .cloned()
    }

    /// Render the book-cover sleep screen, power down frontlight & Wi-Fi, flush
    /// with a clean GC16 pass, and request Kobo hardware suspend-to-RAM.
    /// If hardware suspend returns cleanly after real sleep, wakes automatically;
    /// if the kernel aborts suspend (e.g. while charging on USB), stays locked on
    /// `Screen::Sleep` with frontlight off until the Power button or cover wakes it.
    pub fn enter_sleep(
        &mut self,
        display: &mut dyn Display,
        sys: &mut dyn SystemControl,
    ) -> Result<()> {
        if self.screen != Screen::Sleep {
            self.sleep_return_screen = self.screen;
        }
        // Automatically power down Wi-Fi radio when resting to preserve battery.
        if self.system_status.wifi_enabled {
            let _ = sys.set_wifi(false);
            self.system_status = sys.status();
        }
        self.wifi_server_active = false;
        self.wifi_server_info = None;

        // Save current brightness and turn off the frontlight while locked/asleep.
        if self.sleep_saved_brightness.is_none() {
            self.sleep_saved_brightness = Some(self.system_status.frontlight_brightness);
        }
        let warmth = self.system_status.frontlight_warmth;
        let _ = sys.set_frontlight(0, warmth);
        self.system_status.frontlight_brightness = 0;

        self.overlay = Overlay::None;
        self.screen = Screen::Sleep;
        self.force_redraw(RefreshMode::FullClear);
        self.render_and_flush(display)?;

        // Defer kernel suspend-to-RAM by a 2.5s non-blocking grace window so:
        // 1. Swift lock -> unlock wakes in <0.2s without ever entering or racing `mem` suspend.
        // 2. Kobo Sage's Sunxi EPDC hardware power-down timer (~2.0-2.3s after the Sleep
        //    screen FullClear) fully completes before `/sys/power/state` is written,
        //    so deep suspend succeeds cleanly on attempt 1/3 instead of EPERM-aborting.
        self.pending_suspend_at = Some(Instant::now() + Duration::from_millis(2500));
        Ok(())
    }

    /// Time remaining until a locked device enters kernel deep suspend (`None` if not pending).
    pub fn pending_suspend_delay(&self) -> Option<Duration> {
        let at = self.pending_suspend_at?;
        Some(at.saturating_duration_since(Instant::now()))
    }

    /// Enter kernel deep suspend once the non-blocking lock grace period has elapsed.
    /// Returns `Ok(true)` if the device woke back up from hardware suspend.
    pub fn poll_pending_sleep(
        &mut self,
        display: &mut dyn Display,
        sys: &mut dyn SystemControl,
    ) -> Result<bool> {
        let Some(at) = self.pending_suspend_at else {
            return Ok(false);
        };
        if self.screen != Screen::Sleep {
            self.pending_suspend_at = None;
            return Ok(false);
        }
        if Instant::now() < at {
            return Ok(false);
        }
        self.pending_suspend_at = None;
        let resumed_from_hw = sys.request_sleep()?;
        if resumed_from_hw {
            self.wake_from_sleep(sys);
            self.render_and_flush(display)?;
            return Ok(true);
        }
        Ok(false)
    }

    pub fn wake_from_sleep(&mut self, sys: &mut dyn SystemControl) {
        self.pending_suspend_at = None;
        if let Some(prev_b) = self.sleep_saved_brightness.take() {
            let warmth = self.system_status.frontlight_warmth;
            let _ = sys.set_frontlight(prev_b, warmth);
            self.system_status.frontlight_brightness = prev_b;
        }
        self.screen = self.sleep_return_screen;
        // Reset page dwell timer on wake so hours spent sleeping never count as reading time.
        self.page_entered_at = Instant::now();
        // Suppress any buffered wake Power-button press for 500ms so waking cannot
        // immediately re-trigger sleep, while keeping rapid follow-up tests snappy.
        self.sleep_ignore_power_until = Some(Instant::now() + Duration::from_millis(500));
        // The Sleep screen is 98% clean white paper with thin hairlines, so waking with
        // 16-level non-flashing PartialGray (~220ms) instead of FullClear (~500ms) feels
        // crisp and instantaneous without a jarring full-black flash.
        self.force_redraw(RefreshMode::PartialGray);
    }

    pub fn items_per_page(&self) -> usize {
        match self.view_mode {
            LibraryViewMode::Grid => 6,
            LibraryViewMode::List => 10,
        }
    }

    pub fn total_pages(&self) -> usize {
        let per = self.items_per_page();
        self.entries.len().div_ceil(per).max(1)
    }

    pub fn reload_books(&mut self, db: &LibraryDb) -> Result<()> {
        self.books = db.list(&self.filter)?;
        self.entries = build_library_entries(&self.books, &self.filter);
        self.home_recent = db.home_recent_books(12).unwrap_or_default();
        self.library_summary = db.library_summary().unwrap_or_default();
        self.reading_stats = db.reading_stats_today(None).unwrap_or_default();
        self.reading_week = db.reading_week_days().unwrap_or([0; 7]);
        self.reading_heatmap = db.reading_heatmap(371).unwrap_or_default();
        let max_page = self.total_pages().saturating_sub(1);
        if self.page > max_page {
            self.page = max_page;
        }
        Ok(())
    }

    /// Backdate `page_entered_at` by `secs` seconds (useful in deterministic tests
    /// verifying the anti-flick dwell threshold without wall-clock sleeps).
    pub fn simulate_page_dwell_secs(&mut self, secs: u64) {
        let dur = Duration::from_secs(secs);
        self.page_entered_at = Instant::now().checked_sub(dur).unwrap_or_else(Instant::now);
    }

    /// Return a crisp 300 PPI Floyd-Steinberg dithered cover for the Sleep Screen
    /// (`target_w × target_h`), caching the raw `.gray8` image on disk once so
    /// subsequent locks render in ~8 ms without upscaling a low-res gallery thumbnail.
    pub fn sleep_hd_cover_for(
        &mut self,
        book: &BookRecord,
        target_w: u32,
        target_h: u32,
    ) -> Option<Arc<RawThumbnail>> {
        if let Some((bid, w, h, ref cached)) = self.sleep_hd_cache {
            if bid == book.id && w == target_w && h == target_h {
                return Some(cached.clone());
            }
        }
        if book.path.exists() {
            let key = simple_hash_key(&book.path);
            let hd_path = self
                .addons_thumb_dir
                .join(format!("{key}_{target_w}x{target_h}.gray8"));
            if let Ok(loaded) = load_thumbnail(&hd_path) {
                if loaded.width == target_w && loaded.height == target_h {
                    let arc = Arc::new(loaded);
                    self.sleep_hd_cache = Some((book.id, target_w, target_h, arc.clone()));
                    return Some(arc);
                }
            }
            if let Some(bytes) = extract_book_cover_bytes(&book.path, book.format) {
                if let Ok(built) =
                    build_and_cache_hd_cover(&bytes, &self.addons_thumb_dir, &key, target_w, target_h)
                {
                    let arc = Arc::new(built);
                    self.sleep_hd_cache = Some((book.id, target_w, target_h, arc.clone()));
                    return Some(arc);
                }
            }
        }
        self.thumbnail_for(book)
    }

    pub fn thumbnail_for(&mut self, book: &BookRecord) -> Option<Arc<RawThumbnail>> {
        const MAX_CACHED_THUMBS: usize = 96;
        let path = book.thumb_path.as_ref()?.clone();
        if !self.thumb_cache.contains_key(&path) {
            if self.thumb_cache.len() >= MAX_CACHED_THUMBS {
                self.thumb_cache.clear();
            }
            let loaded = load_thumbnail(&path).ok().map(Arc::new);
            self.thumb_cache.insert(path.clone(), loaded);
        }
        self.thumb_cache.get(&path).and_then(|o| o.as_ref().cloned())
    }

    pub fn force_redraw(&mut self, mode: RefreshMode) {
        self.needs_redraw = Some(match self.needs_redraw {
            Some(existing) => existing.merge(mode),
            None => mode,
        });
    }

    /// Poll Kobo USB attachment state and show/dismiss the "Computer Detected"
    /// prompt automatically whenever a USB cable is plugged in or removed.
    pub fn poll_usb_change(&mut self, sys: &dyn SystemControl) -> bool {
        let status = sys.status();
        self.system_status = status;
        let now_connected = status.usb_connected;
        let prev = self.usb_was_connected;
        self.usb_was_connected = now_connected;

        if !now_connected {
            self.usb_prompt_dismissed = false;
            if self.overlay == Overlay::UsbPrompt {
                self.overlay = Overlay::None;
                self.force_redraw(RefreshMode::PartialGray);
                return true;
            }
            return false;
        }

        if !prev
            && !self.usb_prompt_dismissed
            && !matches!(self.screen, Screen::Sleep | Screen::UsbConnected)
            && self.overlay != Overlay::UsbPrompt
        {
            self.overlay = Overlay::UsbPrompt;
            self.force_redraw(RefreshMode::PartialGray);
            return true;
        }
        false
    }

    /// True while a finger or stylus stroke is currently held down on a drawing surface.
    pub fn is_drawing_active(&self) -> bool {
        self.last_pen_pos.is_some()
    }

    /// Poll completed background tasks (such as async Catalog book downloads),
    /// auto-indexing any newly arrived file into `db`. Returns `true` if UI state changed.
    pub fn poll_background_tasks(&mut self, db: &LibraryDb) -> bool {
        let Some(ref rx) = self.pending_download_rx else {
            return false;
        };
        match rx.try_recv() {
            Ok(outcome) => {
                self.pending_download_rx = None;
                self.downloading_title = None;
                match outcome.result {
                    Ok(saved) => {
                        let _ = eidolon_library::scan_directory(
                            &self.addons_download_dir,
                            &self.addons_thumb_dir,
                            db,
                        );
                        let _ = self.reload_books(db);
                        self.addons_status = format!(
                            "Saved & indexed: {}",
                            saved.file_name().unwrap_or_default().to_string_lossy()
                        );
                    }
                    Err(err) => {
                        self.addons_status = format!("Download failed ({}): {err}", outcome.title);
                    }
                }
                self.force_redraw(RefreshMode::PartialGray);
                true
            }
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => {
                self.pending_download_rx = None;
                let title = self
                    .downloading_title
                    .take()
                    .unwrap_or_else(|| "item".to_string());
                self.addons_status = format!("Download interrupted ({title})");
                self.force_redraw(RefreshMode::PartialGray);
                true
            }
        }
    }

    /// Render the current UI into the canvas and flush dirty regions to `display`.
    /// While a live stroke is actively moving, coalesces fast A2 flushes to ~40ms
    /// intervals so the Allwinner Sunxi EPDC never drops overlapping tiny updates.
    pub fn render_and_flush(&mut self, display: &mut dyn Display) -> Result<Option<RefreshReport>> {
        if let Some(mode) = self.needs_redraw.take() {
            render::render_app(self, mode);
        } else if self.last_pen_pos.is_some()
            && self.last_ink_flush.elapsed() < Duration::from_millis(40)
        {
            return Ok(None);
        }
        let report = self.canvas.flush(display)?;
        if let Some(r) = report {
            self.last_refresh = Some(r);
            if r.mode == RefreshMode::FastA2 {
                self.last_ink_flush = Instant::now();
            }
        }
        Ok(report)
    }

    pub fn handle_event(
        &mut self,
        event: InputEvent,
        db: &LibraryDb,
        display: &mut dyn Display,
        sys: &mut dyn SystemControl,
    ) -> Result<AppSignal> {
        self.system_status = sys.status();
        if self.screen == Screen::Sleep {
            match event {
                InputEvent::Quit => return Ok(AppSignal::ExitToNickel),
                InputEvent::ButtonDown(Button::Power | Button::Wake) => {
                    self.wake_from_sleep(sys);
                }
                _ => {}
            }
            return Ok(AppSignal::Continue);
        }
        match event {
            InputEvent::Quit => return Ok(AppSignal::ExitToNickel),
            InputEvent::ButtonDown(btn) => {
                self.last_event_text = format!("Button: {btn:?}");
                return self.handle_button(btn, db, display, sys);
            }
            InputEvent::ButtonUp(btn) => {
                self.last_event_text = format!("Button released: {btn:?}");
            }
            InputEvent::Stylus(st) => {
                self.last_stylus_at = Some(Instant::now());
                self.last_touch_pos = Some((st.x, st.y));
                self.last_event_text = format!(
                    "Stylus {:?} ({}, {})  pressure {}",
                    st.phase, st.x, st.y, st.pressure
                );
                if self.overlay == Overlay::None
                    && ((matches!(self.screen, Screen::Bench | Screen::Notes)
                        && self.sketch_rect.contains(st.x, st.y))
                        || (self.screen == Screen::Reader && self.reader.is_some()))
                {
                    self.handle_sketch_point(st.x, st.y, st.phase, st.pressure, st.eraser, display)?;
                    return Ok(AppSignal::Continue);
                }
                if st.phase == TouchPhase::Up {
                    self.last_pen_pos = None;
                    if let Some(action) = self.hit_test(st.x, st.y) {
                        return self.apply_action(action, db, display, sys);
                    }
                }
            }
            InputEvent::Touch { x, y, phase } => {
                // Palm rejection: ignore stray finger/palm contact on drawing/reading
                // surfaces for 1.5s after active MPP 2.0 stylus input (toolbar buttons
                // above the paper area stay tappable).
                let palm_rejected = self
                    .last_stylus_at
                    .is_some_and(|t| t.elapsed() < Duration::from_millis(1500));
                if palm_rejected
                    && self.overlay == Overlay::None
                    && ((self.screen == Screen::Notes && self.sketch_rect.contains(x, y))
                        || (self.screen == Screen::Reader && self.reader.is_some()))
                {
                    return Ok(AppSignal::Continue);
                }
                self.last_touch_pos = Some((x, y));
                self.last_event_text = format!("Touch {:?} at ({x}, {y})", phase);
                if self.overlay == Overlay::None
                    && matches!(self.screen, Screen::Bench | Screen::Notes)
                    && self.sketch_rect.contains(x, y)
                {
                    self.handle_sketch_point(x, y, phase, 2048, false, display)?;
                    return Ok(AppSignal::Continue);
                }
                if self.handle_edge_swipe(x, y, phase, display, sys)? {
                    self.touch_down_pos = None;
                    return Ok(AppSignal::Continue);
                }
                if phase == TouchPhase::Down {
                    self.touch_down_pos = Some((x, y));
                } else if phase == TouchPhase::Up {
                    self.last_pen_pos = None;
                    // Deliberate horizontal swipe in Reader or Library turns pages cleanly.
                    if self.overlay == Overlay::None
                        && matches!(self.screen, Screen::Reader | Screen::Library)
                    {
                        if let Some((sx, sy)) = self.touch_down_pos.take() {
                            let dx = x - sx;
                            let dy = (y - sy).abs();
                            if dx.abs() >= 90 && dx.abs() >= dy * 2 {
                                let is_manga_rtl = self.screen == Screen::Reader
                                    && self
                                        .reader
                                        .as_ref()
                                        .is_some_and(|s| s.kind == ReaderKind::Manga && s.manga_options().rtl);
                                let swipe_left = dx < 0;
                                let action = if is_manga_rtl {
                                    if swipe_left {
                                        Action::PrevPage
                                    } else {
                                        Action::NextPage
                                    }
                                } else if swipe_left {
                                    Action::NextPage
                                } else {
                                    Action::PrevPage
                                };
                                return self.apply_action(action, db, display, sys);
                            }
                        }
                    } else {
                        self.touch_down_pos = None;
                    }
                    if let Some(action) = self.hit_test(x, y) {
                        return self.apply_action(action, db, display, sys);
                    } else if self.overlay != Overlay::None {
                        if self.overlay == Overlay::UsbPrompt {
                            self.usb_prompt_dismissed = true;
                        }
                        self.overlay = Overlay::None;
                        self.force_redraw(RefreshMode::PartialGray);
                    }
                }
            }
        }
        Ok(AppSignal::Continue)
    }

    /// Handle Kobo-style vertical edge swipes:
    /// - Left edge (`x < 180`) swipe up/down -> Frontlight Brightness (0..=100%)
    /// - Right edge (`x >= width - 180`) swipe up/down -> ComfortLight Warmth (0..=100%)
    ///
    /// Returns `Ok(true)` if the touch was consumed by an engaged edge swipe (so a
    /// swipe on a book's left/right edge never triggers an accidental page turn).
    fn handle_edge_swipe(
        &mut self,
        x: i32,
        y: i32,
        phase: TouchPhase,
        display: &mut dyn Display,
        sys: &mut dyn SystemControl,
    ) -> Result<bool> {
        let allowed_screen = self.overlay == Overlay::None
            && matches!(
                self.screen,
                Screen::Home | Screen::Reader | Screen::Library | Screen::Addons
            );
        let w = self.canvas.width() as i32;
        const EDGE_W: i32 = 180;

        match phase {
            TouchPhase::Down => {
                self.edge_swipe = None;
                if allowed_screen {
                    let kind = if x < EDGE_W {
                        Some(EdgeSwipeKind::Brightness)
                    } else if x >= w - EDGE_W {
                        Some(EdgeSwipeKind::Warmth)
                    } else {
                        None
                    };
                    if let Some(kind) = kind {
                        let start_val = match kind {
                            EdgeSwipeKind::Brightness => self.system_status.frontlight_brightness,
                            EdgeSwipeKind::Warmth => self.system_status.frontlight_warmth,
                        };
                        self.edge_swipe = Some(EdgeSwipeState {
                            kind,
                            start_x: x,
                            start_y: y,
                            start_val,
                            last_val: start_val,
                            engaged: false,
                            shown_toast: false,
                            last_toast_flush: Instant::now(),
                        });
                    }
                }
                Ok(false)
            }
            TouchPhase::Move => {
                let Some(mut st) = self.edge_swipe else {
                    return Ok(false);
                };
                let dy = st.start_y - y; // positive = swipe UP (brighter / warmer)
                let dx = (x - st.start_x).abs();
                if !st.engaged {
                    if dx > 64 && dx > dy.abs() {
                        self.edge_swipe = None;
                        return Ok(false);
                    }
                    if dy.abs() >= 48 && dy.abs() >= dx * 2 {
                        st.engaged = true;
                    } else {
                        self.edge_swipe = Some(st);
                        return Ok(false);
                    }
                }

                // ~1100 px vertical travel covers full 0..=100% range
                let delta = (dy * 100) / 1100;
                let raw = (i32::from(st.start_val) + delta).clamp(0, 100) as u8;
                let target = match st.kind {
                    EdgeSwipeKind::Brightness => (raw.div_ceil(2) * 2).min(100),
                    EdgeSwipeKind::Warmth => ((raw + 5) / 10 * 10).min(100),
                };

                if target != st.last_val || !st.shown_toast {
                    match st.kind {
                        EdgeSwipeKind::Brightness => {
                            sys.set_frontlight(target, self.system_status.frontlight_warmth)?;
                        }
                        EdgeSwipeKind::Warmth => {
                            sys.set_frontlight(self.system_status.frontlight_brightness, target)?;
                        }
                    }
                    self.system_status = sys.status();
                    st.last_val = target;

                    if !st.shown_toast
                        || st.last_toast_flush.elapsed() >= Duration::from_millis(120)
                    {
                        let toast_r = render::draw_edge_swipe_toast(self, st.kind, target);
                        self.canvas.mark_dirty(toast_r, RefreshMode::FastA2);
                        if let Some(r) = self.canvas.flush(display)? {
                            self.last_refresh = Some(r);
                        }
                        st.shown_toast = true;
                        st.last_toast_flush = Instant::now();
                    }
                }
                self.edge_swipe = Some(st);
                Ok(true)
            }
            TouchPhase::Up => {
                if let Some(st) = self.edge_swipe.take() {
                    if st.engaged {
                        // Cleanly remove the temporary edge-swipe toast without turning the page.
                        self.force_redraw(RefreshMode::PartialGray);
                        return Ok(true);
                    }
                }
                Ok(false)
            }
        }
    }

    fn handle_sketch_point(
        &mut self,
        x: i32,
        y: i32,
        phase: TouchPhase,
        pressure: u16,
        eraser: bool,
        display: &mut dyn Display,
    ) -> Result<()> {
        let in_notes = self.screen == Screen::Notes;
        let in_reader = self.screen == Screen::Reader;
        let tool = if eraser {
            PenTool::Eraser
        } else if in_notes {
            self.active_pen_tool
        } else if in_reader {
            PenTool::FinePen
        } else {
            PenTool::MediumPen
        };
        let (origin_x, origin_y) = if in_reader {
            (0, 0)
        } else {
            (self.sketch_rect.x, self.sketch_rect.y)
        };
        let rel_x = (x - origin_x).clamp(0, i32::from(i16::MAX)) as i16;
        let rel_y = (y - origin_y).clamp(0, i32::from(i16::MAX)) as i16;

        let tool_gray = |t: PenTool, night: bool| -> u8 {
            if in_reader && night {
                255 - t.gray()
            } else {
                t.gray()
            }
        };
        let night = self.settings.night_mode;

        match phase {
            TouchPhase::Down => {
                self.last_pen_pos = Some((x, y));
                let width = tool.stroke_width(pressure);
                let radius = (width / 2).max(1);
                let gray = tool_gray(tool, night);
                self.canvas.fill_circle(x, y, radius, gray);
                let pad = radius + 8;
                let dirty = Rect::new(
                    x - pad,
                    y - pad,
                    (pad * 2) as u32,
                    (pad * 2) as u32,
                );
                self.active_stroke_bounds = Some(dirty);
                self.canvas.mark_dirty(dirty, RefreshMode::FastA2);
                if in_notes || in_reader {
                    self.active_stroke_buf.clear();
                    self.active_stroke_tool = tool;
                    self.active_stroke_buf.push(StrokePoint {
                        x: rel_x,
                        y: rel_y,
                        pressure,
                    });
                } else {
                    self.sketch_strokes.push(StrokeSegment {
                        x0: x,
                        y0: y,
                        x1: x,
                        y1: y,
                        width,
                        erase: tool == PenTool::Eraser,
                    });
                }
                if let Some(r) = self.canvas.flush(display)? {
                    self.last_refresh = Some(r);
                    self.last_ink_flush = Instant::now();
                }
            }
            TouchPhase::Move => {
                let (x0, y0) = self.last_pen_pos.unwrap_or((x, y));
                let width = tool.stroke_width(pressure);
                let gray = tool_gray(tool, night);
                self.canvas.draw_line(x0, y0, x, y, width, gray);
                let pad = width + 8;
                let min_x = x0.min(x) - pad;
                let min_y = y0.min(y) - pad;
                let max_x = x0.max(x) + pad;
                let max_y = y0.max(y) + pad;
                let seg_dirty = Rect::new(
                    min_x,
                    min_y,
                    (max_x - min_x) as u32,
                    (max_y - min_y) as u32,
                );
                self.active_stroke_bounds = Some(match self.active_stroke_bounds {
                    Some(existing) => existing.union(seg_dirty),
                    None => seg_dirty,
                });
                self.canvas.mark_dirty(seg_dirty, RefreshMode::FastA2);
                if in_notes || in_reader {
                    self.active_stroke_buf.push(StrokePoint {
                        x: rel_x,
                        y: rel_y,
                        pressure,
                    });
                } else {
                    self.sketch_strokes.push(StrokeSegment {
                        x0,
                        y0,
                        x1: x,
                        y1: y,
                        width,
                        erase: tool == PenTool::Eraser,
                    });
                }
                self.last_pen_pos = Some((x, y));
                // Coalesce live A2 ink flushes (~40ms cadence) so Sunxi never drops
                // overlapping tiny partial updates during fast finger/stylus strokes.
                if self.last_ink_flush.elapsed() >= Duration::from_millis(40) {
                    if let Some(r) = self.canvas.flush(display)? {
                        self.last_refresh = Some(r);
                        self.last_ink_flush = Instant::now();
                    }
                }
            }
            TouchPhase::Up => {
                self.last_pen_pos = None;
                // Polish the completed stroke's exact bounding box with non-flashing
                // 16-level PartialGray so any segment skipped by Sunxi's A2 pipeline
                // fills in solidly and surrounding fine grid lines stay crisp.
                if let Some(bounds) = self.active_stroke_bounds.take() {
                    let polished = Rect::new(
                        bounds.x - 8,
                        bounds.y - 8,
                        bounds.w + 16,
                        bounds.h + 16,
                    );
                    self.canvas.mark_dirty(polished, RefreshMode::PartialGray);
                    if let Some(r) = self.canvas.flush(display)? {
                        self.last_refresh = Some(r);
                    }
                }
                if in_notes && !self.active_stroke_buf.is_empty() {
                    if let Some(nb_id) = self.active_notebook().map(|n| n.id) {
                        let pts = std::mem::take(&mut self.active_stroke_buf);
                        let id = self.notes_db.save_stroke(
                            nb_id,
                            self.active_note_page,
                            self.active_stroke_tool,
                            &pts,
                        )?;
                        self.active_note_strokes.push(VectorStroke {
                            id,
                            tool: self.active_stroke_tool,
                            points: pts,
                        });
                        self.notes_redo_stack.clear();
                        // Partially refresh only the 40px status strip (zero flash on graph paper).
                        let footer_r = crate::render::draw_notes_footer(self);
                        self.canvas.mark_dirty(footer_r, RefreshMode::PartialGray);
                        if let Some(r) = self.canvas.flush(display)? {
                            self.last_refresh = Some(r);
                        }
                    }
                } else if in_reader && !self.active_stroke_buf.is_empty() {
                    if let Some(ref session) = self.reader {
                        let pts = std::mem::take(&mut self.active_stroke_buf);
                        let id = self.notes_db.save_book_annotation(
                            session.book_id,
                            session.current_page as u32,
                            self.active_stroke_tool,
                            &pts,
                        )?;
                        self.reader_page_annotations.push(VectorStroke {
                            id,
                            tool: self.active_stroke_tool,
                            points: pts,
                        });
                    }
                }
            }
        }
        Ok(())
    }

    fn handle_button(
        &mut self,
        btn: Button,
        db: &LibraryDb,
        display: &mut dyn Display,
        sys: &mut dyn SystemControl,
    ) -> Result<AppSignal> {
        match btn {
            Button::PageNext => {
                let act = if self.settings.swap_page_buttons {
                    Action::PrevPage
                } else {
                    Action::NextPage
                };
                self.apply_action(act, db, display, sys)
            }
            Button::PagePrev => {
                let act = if self.settings.swap_page_buttons {
                    Action::NextPage
                } else {
                    Action::PrevPage
                };
                self.apply_action(act, db, display, sys)
            }
            Button::Home => self.apply_action(Action::SwitchScreen(Screen::Home), db, display, sys),
            Button::Back => self.apply_action(Action::CloseOverlay, db, display, sys),
            Button::Wake => Ok(AppSignal::Continue),
            Button::Power => {
                if self
                    .sleep_ignore_power_until
                    .is_some_and(|until| Instant::now() < until)
                {
                    return Ok(AppSignal::Continue);
                }
                self.apply_action(Action::Sleep, db, display, sys)
            }
        }
    }

    fn hit_test(&self, x: i32, y: i32) -> Option<Action> {
        // Check in reverse order so top-most overlays intercept clicks first.
        for target in self.hits.iter().rev() {
            if target.rect.contains(x, y) {
                return Some(target.action.clone());
            }
        }
        None
    }

    pub fn apply_action(
        &mut self,
        action: Action,
        db: &LibraryDb,
        display: &mut dyn Display,
        sys: &mut dyn SystemControl,
    ) -> Result<AppSignal> {
        match action {
            Action::Noop => {}
            Action::SwitchScreen(s) => {
                if self.screen == s && self.overlay == Overlay::None {
                    return Ok(AppSignal::Continue);
                }
                if s == Screen::Home {
                    self.reading_stats = db.reading_stats_today(None).unwrap_or_default();
                    self.reading_week = db.reading_week_days().unwrap_or([0; 7]);
                    self.reading_heatmap = db.reading_heatmap(371).unwrap_or_default();
                    self.home_recent = db.home_recent_books(12).unwrap_or_default();
                    self.library_summary = db.library_summary().unwrap_or_default();
                }
                self.screen = s;
                self.overlay = Overlay::None;
                self.library_turns_since_flash = 0;
                self.force_redraw(RefreshMode::FullClear);
            }
            Action::ToggleQuickDrawer => {
                self.overlay = if self.overlay == Overlay::QuickDrawer {
                    Overlay::None
                } else {
                    Overlay::QuickDrawer
                };
                self.force_redraw(RefreshMode::PartialGray);
            }
            Action::CloseOverlay => {
                if self.overlay != Overlay::None {
                    self.overlay = Overlay::None;
                    self.force_redraw(RefreshMode::PartialGray);
                } else if self.screen == Screen::Library && self.filter.series.is_some() {
                    self.filter.series = None;
                    self.page = 0;
                    self.library_turns_since_flash = 0;
                    self.reload_books(db)?;
                    self.force_redraw(RefreshMode::FullClear);
                }
            }
            Action::SelectShelf(shelf) => {
                self.filter.shelf = Some(shelf);
                self.filter.series = None;
                self.page = 0;
                self.library_turns_since_flash = 0;
                self.reload_books(db)?;
                self.force_redraw(RefreshMode::FullClear);
            }
            Action::OpenSeries(series_name) => {
                self.filter.series = Some(series_name);
                self.page = 0;
                self.library_turns_since_flash = 0;
                self.reload_books(db)?;
                self.force_redraw(RefreshMode::FullClear);
            }
            Action::CloseSeries => {
                if self.filter.series.is_some() {
                    self.filter.series = None;
                    self.page = 0;
                    self.library_turns_since_flash = 0;
                    self.reload_books(db)?;
                    self.force_redraw(RefreshMode::FullClear);
                }
            }
            Action::CycleSort => {
                self.filter.sort = self.filter.sort.next();
                self.page = 0;
                self.reload_books(db)?;
                self.force_redraw(RefreshMode::FullClear);
            }
            Action::ToggleViewMode => {
                self.view_mode = match self.view_mode {
                    LibraryViewMode::Grid => LibraryViewMode::List,
                    LibraryViewMode::List => LibraryViewMode::Grid,
                };
                self.page = 0;
                self.save_settings();
                self.force_redraw(RefreshMode::FullClear);
            }
            Action::OpenSearch => {
                self.overlay = Overlay::Search;
                self.force_redraw(RefreshMode::PartialGray);
            }
            Action::SearchKey(ch) => {
                if self.screen == Screen::Addons {
                    if self.catalog_query.len() < 32 {
                        self.catalog_query.push(ch);
                        self.force_redraw(RefreshMode::PartialGray);
                    }
                } else if self.filter.query.len() < 32 {
                    self.filter.query.push(ch);
                    self.page = 0;
                    self.reload_books(db)?;
                    self.force_redraw(RefreshMode::PartialGray);
                }
            }
            Action::SearchBackspace => {
                if self.screen == Screen::Addons {
                    self.catalog_query.pop();
                    self.force_redraw(RefreshMode::PartialGray);
                } else {
                    self.filter.query.pop();
                    self.page = 0;
                    self.reload_books(db)?;
                    self.force_redraw(RefreshMode::PartialGray);
                }
            }
            Action::SearchClear => {
                if self.screen == Screen::Addons {
                    self.catalog_query.clear();
                    self.force_redraw(RefreshMode::PartialGray);
                } else {
                    self.filter.query.clear();
                    self.page = 0;
                    self.reload_books(db)?;
                    self.force_redraw(RefreshMode::PartialGray);
                }
            }
            Action::PrevPage => {
                if self.screen == Screen::Reader {
                    self.step_reader(-1, db)?;
                } else if self.screen == Screen::Library && self.page > 0 {
                    let prev_page = self.page;
                    self.page -= 1;
                    // Flash FullClear when crossing Page 0 (desk-strip layout shift) or
                    // every 3rd cover-grid page turn; use fast PartialGray in between so
                    // consecutive button presses feel crisp and snappy with zero ghosting.
                    let mode = if self.view_mode == LibraryViewMode::Grid {
                        self.library_turns_since_flash += 1;
                        if prev_page == 0 || self.page == 0 || self.library_turns_since_flash >= 3 {
                            self.library_turns_since_flash = 0;
                            RefreshMode::FullClear
                        } else {
                            RefreshMode::PartialGray
                        }
                    } else {
                        RefreshMode::PartialGray
                    };
                    self.force_redraw(mode);
                }
            }
            Action::NextPage => {
                if self.screen == Screen::Reader {
                    self.step_reader(1, db)?;
                } else if self.screen == Screen::Library && self.page + 1 < self.total_pages() {
                    let prev_page = self.page;
                    self.page += 1;
                    let mode = if self.view_mode == LibraryViewMode::Grid {
                        self.library_turns_since_flash += 1;
                        if prev_page == 0 || self.page == 0 || self.library_turns_since_flash >= 3 {
                            self.library_turns_since_flash = 0;
                            RefreshMode::FullClear
                        } else {
                            RefreshMode::PartialGray
                        }
                    } else {
                        RefreshMode::PartialGray
                    };
                    self.force_redraw(mode);
                }
            }
            Action::OpenBook(idx) => {
                if idx < self.books.len() {
                    self.overlay = Overlay::BookDetail(idx);
                    self.force_redraw(RefreshMode::PartialGray);
                }
            }
            Action::BookMarkFinished(idx) => {
                if let Some(book) = self.books.get(idx).cloned() {
                    let total = book.total_pages.max(1);
                    let _ = db.set_book_progress(book.id, total, total, 1.0);
                    let _ = self.reload_books(db);
                    self.force_redraw(RefreshMode::PartialGray);
                }
            }
            Action::BookResetProgress(idx) => {
                if let Some(book) = self.books.get(idx).cloned() {
                    let _ = db.set_book_progress(book.id, 0, book.total_pages, 0.0);
                    let _ = self.reload_books(db);
                    self.force_redraw(RefreshMode::PartialGray);
                }
            }
            Action::StartReading(idx) => {
                if let Some(book) = self.books.get(idx).cloned() {
                    self.open_book_in_reader(book, db)?;
                }
            }
            Action::StartReadingById(book_id) => {
                let found = self
                    .home_recent
                    .iter()
                    .chain(self.books.iter())
                    .find(|b| b.id == book_id)
                    .cloned();
                if let Some(book) = found {
                    self.open_book_in_reader(book, db)?;
                }
            }
            Action::OpenShelfFromHome(shelf) => {
                self.filter.shelf = Some(shelf);
                self.filter.series = None;
                self.filter.query.clear();
                self.page = 0;
                self.library_turns_since_flash = 0;
                self.screen = Screen::Library;
                self.overlay = Overlay::None;
                self.reload_books(db)?;
                self.force_redraw(RefreshMode::FullClear);
            }
            Action::ToggleHeatmapRange => {
                self.heatmap_full_year = !self.heatmap_full_year;
                self.force_redraw(RefreshMode::PartialGray);
            }
            Action::OpenNextVolume => {
                if let Some(next_book) = self.next_volume_book.clone() {
                    self.flush_final_reader_page_if_committed(db);
                    self.persist_reader_progress(db);
                    self.open_book_in_reader(next_book, db)?;
                }
            }
            Action::CloseReader => {
                self.flush_final_reader_page_if_committed(db);
                self.persist_reader_progress(db);
                self.reset_reading_session_filter();
                self.reader = None;
                self.reader_page = None;
                self.next_volume_book = None;
                self.reader_bookmarks.clear();
                self.reader_page_annotations.clear();
                self.overlay = Overlay::None;
                self.screen = self.reader_return_screen;
                let _ = self.reload_books(db);
                self.force_redraw(RefreshMode::FullClear);
            }
            Action::ToggleReaderHud => {
                if self.screen == Screen::Reader {
                    self.overlay = if self.overlay == Overlay::ReaderHud {
                        Overlay::None
                    } else {
                        Overlay::ReaderHud
                    };
                    self.force_redraw(RefreshMode::PartialGray);
                }
            }
            Action::OpenReaderToc => {
                if self.screen == Screen::Reader {
                    self.overlay = Overlay::ReaderToc;
                    self.force_redraw(RefreshMode::PartialGray);
                }
            }
            Action::ToggleBookmark => {
                if let Some(ref session) = self.reader {
                    let page = session.current_page as u32;
                    let label = self
                        .reader_page
                        .as_ref()
                        .map(|p| p.chapter_label.clone())
                        .unwrap_or_else(|| format!("Page {}", page + 1));
                    let _ = db.toggle_bookmark(session.book_id, page, &label);
                    self.reader_bookmarks = db.list_bookmarks(session.book_id).unwrap_or_default();
                    self.force_redraw(RefreshMode::PartialGray);
                }
            }
            Action::SetTocBookmarksTab(show_bookmarks) => {
                self.toc_show_bookmarks = show_bookmarks;
                self.force_redraw(RefreshMode::PartialGray);
            }
            Action::ClearReaderAnnotations => {
                if let Some(ref session) = self.reader {
                    let _ = self
                        .notes_db
                        .clear_book_annotations(session.book_id, session.current_page as u32);
                    self.reader_page_annotations.clear();
                    self.force_redraw(RefreshMode::PartialGray);
                }
            }
            Action::JumpToPage(page) => {
                if let Some(ref mut session) = self.reader {
                    session.go_to_page(page);
                    let rendered = session.render_current_page(&mut self.atlas)?;
                    self.reader_page = Some(rendered);
                    self.overlay = Overlay::None;
                    self.persist_reader_progress(db);
                    self.reload_reader_extras(db);
                    self.force_redraw(RefreshMode::PartialGray);
                }
            }
            Action::ReaderJumpDelta(delta) => {
                self.step_reader(delta, db)?;
            }
            Action::ReaderFontDelta(delta) => {
                let next = (self.reader_prefs.font_size + f32::from(delta)).clamp(24.0, 56.0);
                self.reader_prefs.font_size = next;
                self.save_settings();
                if let Some(ref mut session) = self.reader {
                    session.update_text_prefs(self.reader_prefs, &mut self.atlas);
                    self.reader_page = Some(session.render_current_page(&mut self.atlas)?);
                    self.persist_reader_progress(db);
                    self.force_redraw(RefreshMode::PartialGray);
                }
            }
            Action::ReaderCycleMargin => {
                self.reader_prefs.margin_x = match self.reader_prefs.margin_x {
                    72 => 112,
                    112 => 148,
                    _ => 72,
                };
                self.save_settings();
                if let Some(ref mut session) = self.reader {
                    session.update_text_prefs(self.reader_prefs, &mut self.atlas);
                    self.reader_page = Some(session.render_current_page(&mut self.atlas)?);
                    self.persist_reader_progress(db);
                    self.force_redraw(RefreshMode::PartialGray);
                }
            }
            Action::ReaderCycleFont => {
                let (next_fam, _name) = self.atlas.next_reader_font(self.reader_prefs.font_family);
                self.reader_prefs.font_family = next_fam;
                self.save_settings();
                if let Some(ref mut session) = self.reader {
                    session.update_text_prefs(self.reader_prefs, &mut self.atlas);
                    self.reader_page = Some(session.render_current_page(&mut self.atlas)?);
                    self.persist_reader_progress(db);
                    self.force_redraw(RefreshMode::PartialGray);
                }
            }
            Action::MangaToggleCrop => {
                self.manga_opts.auto_crop = !self.manga_opts.auto_crop;
                self.save_settings();
                self.refresh_manga_session(db)?;
            }
            Action::MangaToggleSplit => {
                self.manga_opts.split_spreads = !self.manga_opts.split_spreads;
                self.save_settings();
                self.refresh_manga_session(db)?;
            }
            Action::MangaToggleRtl => {
                self.manga_opts.rtl = !self.manga_opts.rtl;
                self.save_settings();
                self.refresh_manga_session(db)?;
            }
            Action::MangaToggleDither => {
                self.manga_opts.dither = self.manga_opts.dither.toggle();
                self.save_settings();
                self.refresh_manga_session(db)?;
            }
            Action::MangaGammaDelta(delta) => {
                self.manga_opts.gamma =
                    (self.manga_opts.gamma + (f32::from(delta) * 0.1)).clamp(0.8, 2.4);
                self.save_settings();
                self.refresh_manga_session(db)?;
            }
            Action::MangaCycleFlash => {
                self.settings.cycle_manga_flash();
                self.save_settings();
                self.turns_since_flash = 0;
                self.force_redraw(RefreshMode::PartialGray);
            }
            Action::AdjustBrightness(delta) => {
                let next = (i16::from(self.system_status.frontlight_brightness) + i16::from(delta))
                    .clamp(0, 100) as u8;
                sys.set_frontlight(next, self.system_status.frontlight_warmth)?;
                self.system_status = sys.status();
                self.force_redraw(RefreshMode::PartialGray);
            }
            Action::SetBrightness(val) => {
                sys.set_frontlight(val.min(100), self.system_status.frontlight_warmth)?;
                self.system_status = sys.status();
                self.force_redraw(RefreshMode::PartialGray);
            }
            Action::AdjustWarmth(delta) => {
                let next = (i16::from(self.system_status.frontlight_warmth) + i16::from(delta))
                    .clamp(0, 100) as u8;
                sys.set_frontlight(self.system_status.frontlight_brightness, next)?;
                self.system_status = sys.status();
                self.force_redraw(RefreshMode::PartialGray);
            }
            Action::SetWarmth(val) => {
                sys.set_frontlight(self.system_status.frontlight_brightness, val.min(100))?;
                self.system_status = sys.status();
                self.force_redraw(RefreshMode::PartialGray);
            }
            Action::ToggleWifi => {
                let next = !self.system_status.wifi_enabled;
                sys.set_wifi(next)?;
                self.system_status = sys.status();
                if !next {
                    self.wifi_server_active = false;
                    self.wifi_server_info = None;
                }
                self.force_redraw(RefreshMode::PartialGray);
            }
            Action::ToggleWifiServer => {
                if !self.wifi_server_active && !self.system_status.wifi_enabled {
                    sys.set_wifi(true)?;
                    self.system_status = sys.status();
                }
                self.wifi_server_active = !self.wifi_server_active;
                if !self.wifi_server_active {
                    self.wifi_server_info = None;
                }
                self.force_redraw(RefreshMode::PartialGray);
                return Ok(AppSignal::ToggleWifiServer);
            }
            Action::ToggleSwapButtons => {
                self.settings.swap_page_buttons = !self.settings.swap_page_buttons;
                self.save_settings();
                self.force_redraw(RefreshMode::PartialGray);
            }
            Action::ToggleNightMode => {
                self.settings.night_mode = !self.settings.night_mode;
                self.save_settings();
                self.force_redraw(RefreshMode::FullClear);
            }
            Action::CycleAutoSleep => {
                self.settings.cycle_auto_sleep();
                self.save_settings();
                self.force_redraw(RefreshMode::PartialGray);
            }
            Action::CycleSleepStyle => {
                self.settings.cycle_sleep_style();
                self.save_settings();
                self.force_redraw(RefreshMode::PartialGray);
            }
            Action::FullRefresh => {
                self.overlay = Overlay::None;
                self.force_redraw(RefreshMode::FullClear);
            }
            Action::Sleep => {
                if self.screen == Screen::Reader {
                    self.flush_final_reader_page_if_committed(db);
                }
                self.enter_sleep(display, sys)?;
                self.last_event_text = "Resting".to_string();
            }
            Action::StartUsbMode => {
                self.persist_reader_progress(db);
                self.overlay = Overlay::None;
                self.screen = Screen::UsbConnected;
                self.force_redraw(RefreshMode::FullClear);
                self.render_and_flush(display)?;
                return Ok(AppSignal::EnterUsbMode);
            }
            Action::DismissUsbPrompt => {
                self.usb_prompt_dismissed = true;
                if self.overlay == Overlay::UsbPrompt {
                    self.overlay = Overlay::None;
                    self.force_redraw(RefreshMode::PartialGray);
                }
            }
            Action::ExitToNickel => {
                return Ok(AppSignal::ExitToNickel);
            }
            Action::BenchRefresh(mode) => {
                self.bench_counter += 1;
                self.bench_toggle = !self.bench_toggle;
                // Render only the benchmark patch and push immediately with the exact requested waveform.
                let patch = render::render_bench_patch(self);
                self.canvas.mark_dirty(patch, mode);
                if let Some(report) = self.canvas.flush(display)? {
                    self.last_refresh = Some(report);
                    self.last_event_text = format!(
                        "Bench {} ({}x{}) completed in {:.1} ms",
                        report.mode.label(),
                        report.region.w,
                        report.region.h,
                        report.duration.as_secs_f64() * 1000.0
                    );
                }
                let telemetry = render::render_bench_telemetry(self);
                self.canvas.mark_dirty(telemetry, RefreshMode::PartialGray);
                self.canvas.flush(display)?;
            }
            Action::ClearSketch => {
                self.sketch_strokes.clear();
                self.force_redraw(RefreshMode::PartialGray);
            }
            Action::NotesSelectNotebook(idx) => {
                if idx < self.notebooks.len() {
                    self.active_notebook_idx = idx;
                    self.active_note_page = 0;
                    self.overlay = Overlay::None;
                    self.reload_active_note_strokes()?;
                    self.force_redraw(RefreshMode::PartialGray);
                }
            }
            Action::NotesNewNotebook => {
                let next_num = self.notebooks.len() + 1;
                let title = format!("Notebook {:02}", next_num);
                self.notes_db.create_notebook(&title, PageTemplate::Grid)?;
                self.notebooks = self.notes_db.list_notebooks()?;
                self.active_notebook_idx = self.notebooks.len().saturating_sub(1);
                self.active_note_page = 0;
                self.overlay = Overlay::None;
                self.reload_active_note_strokes()?;
                self.notes_status = format!("Created {title}");
                self.force_redraw(RefreshMode::PartialGray);
            }
            Action::OpenNotebookPicker => {
                if self.screen == Screen::Notes {
                    self.overlay = if self.overlay == Overlay::NotebookPicker {
                        Overlay::None
                    } else {
                        Overlay::NotebookPicker
                    };
                    self.force_redraw(RefreshMode::PartialGray);
                }
            }
            Action::NotesSelectTool(tool) => {
                self.active_pen_tool = tool;
                self.notes_status = format!("Tool: {}", tool.label());
                self.force_redraw(RefreshMode::PartialGray);
            }
            Action::NotesCycleTemplate => {
                if let Some(nb) = self.notebooks.get_mut(self.active_notebook_idx) {
                    let next = nb.template.next();
                    nb.template = next;
                    let nb_id = nb.id;
                    self.notes_db.set_template(nb_id, next)?;
                    self.notes_status = format!("Template: {}", next.label());
                    self.force_redraw(RefreshMode::PartialGray);
                }
            }
            Action::NotesPrevPage => {
                if self.active_note_page > 0 {
                    self.active_note_page -= 1;
                    self.reload_active_note_strokes()?;
                    self.force_redraw(RefreshMode::PartialGray);
                }
            }
            Action::NotesNextPage => {
                if let Some(nb) = self.notebooks.get(self.active_notebook_idx) {
                    if self.active_note_page + 1 < nb.page_count {
                        self.active_note_page += 1;
                        self.reload_active_note_strokes()?;
                        self.force_redraw(RefreshMode::PartialGray);
                    }
                }
            }
            Action::NotesAddPage => {
                if let Some(nb) = self.notebooks.get_mut(self.active_notebook_idx) {
                    let nb_id = nb.id;
                    let new_total = self.notes_db.add_page(nb_id)?;
                    nb.page_count = new_total;
                    self.active_note_page = new_total - 1;
                    self.reload_active_note_strokes()?;
                    self.notes_status = format!("Added Page {new_total:02}");
                    self.force_redraw(RefreshMode::PartialGray);
                }
            }
            Action::NotesUndo => {
                if let Some(nb_id) = self.active_notebook().map(|n| n.id) {
                    if self.notes_db.undo_last_stroke(nb_id, self.active_note_page)? {
                        if let Some(popped) = self.active_note_strokes.pop() {
                            self.notes_redo_stack.push(popped);
                        } else {
                            self.active_note_strokes =
                                self.notes_db.load_strokes(nb_id, self.active_note_page)?;
                        }
                        self.notes_status = "Undid last stroke".to_string();
                        self.force_redraw(RefreshMode::PartialGray);
                    }
                }
            }
            Action::NotesRedo => {
                if let Some(nb_id) = self.active_notebook().map(|n| n.id) {
                    if let Some(mut stroke) = self.notes_redo_stack.pop() {
                        let id = self.notes_db.save_stroke(
                            nb_id,
                            self.active_note_page,
                            stroke.tool,
                            &stroke.points,
                        )?;
                        stroke.id = id;
                        self.active_note_strokes.push(stroke);
                        self.notes_status = "Redid stroke".to_string();
                        self.force_redraw(RefreshMode::PartialGray);
                    }
                }
            }
            Action::NotesClearPage => {
                if let Some(nb_id) = self.active_notebook().map(|n| n.id) {
                    self.notes_db.clear_page(nb_id, self.active_note_page)?;
                    self.active_note_strokes.clear();
                    self.notes_redo_stack.clear();
                    self.notes_status = "Cleared page".to_string();
                    self.force_redraw(RefreshMode::FullClear);
                }
            }
            Action::NotesExportSvg => {
                if let Some(nb) = self.active_notebook().cloned() {
                    let out = export_page_svg(
                        &self.notes_export_dir,
                        &nb.title,
                        self.active_note_page,
                        self.sketch_rect.w,
                        self.sketch_rect.h,
                        &self.active_note_strokes,
                    )?;
                    self.notes_status = format!("Exported SVG -> {}", out.display());
                    self.force_redraw(RefreshMode::PartialGray);
                }
            }
            Action::AddonsBrowseProvider(idx) => {
                if let Some(provider) = self.addons_registry.providers.get(idx).cloned() {
                    self.active_provider_idx = Some(idx);
                    self.catalog_query.clear();
                    self.addons_status = format!("Fetching {}...", provider.name);
                    match fetch_provider_catalog(&provider) {
                        Ok(res) => {
                            self.active_catalog_title = Some(res.feed_title);
                            self.catalog_items = res.items;
                            self.addons_status =
                                format!("Loaded {} items from {}", self.catalog_items.len(), provider.name);
                        }
                        Err(err) => {
                            self.addons_status = format!("Fetch failed ({}): {err}", provider.name);
                        }
                    }
                    self.force_redraw(RefreshMode::PartialGray);
                }
            }
            Action::AddonsSearchCatalog => {
                self.overlay = Overlay::None;
                let q = self.catalog_query.trim().to_string();
                if let Some(idx) = self.active_provider_idx {
                    if let Some(provider) = self.addons_registry.providers.get(idx).cloned() {
                        match fetch_provider_catalog_with_query(
                            &provider,
                            if q.is_empty() { None } else { Some(q.as_str()) },
                        ) {
                            Ok(res) => {
                                self.active_catalog_title = Some(if q.is_empty() {
                                    res.feed_title
                                } else {
                                    format!("{} · “{q}”", res.feed_title)
                                });
                                self.catalog_items = res.items;
                                self.addons_status = format!(
                                    "{} results from {}",
                                    self.catalog_items.len(),
                                    provider.name
                                );
                            }
                            Err(err) => {
                                self.addons_status = format!("Search failed: {err}");
                            }
                        }
                    }
                } else if !q.is_empty() {
                    let ql = q.to_ascii_lowercase();
                    self.catalog_items.retain(|i| {
                        i.title.to_ascii_lowercase().contains(&ql)
                            || i.author.to_ascii_lowercase().contains(&ql)
                    });
                    self.addons_status = format!("Filtered demo catalog for “{q}”");
                }
                self.force_redraw(RefreshMode::PartialGray);
            }
            Action::AddonsOpenSubCatalog(idx) => {
                if let Some(item) = self.catalog_items.get(idx).cloned() {
                    if let Some(ref url) = item.nav_url {
                        match fetch_sub_catalog(url, &item.title) {
                            Ok(res) => {
                                self.active_catalog_title = Some(res.feed_title);
                                self.catalog_items = res.items;
                                self.addons_status = format!(
                                    "Opened {} ({} items)",
                                    item.title,
                                    self.catalog_items.len()
                                );
                            }
                            Err(err) => {
                                self.addons_status = format!("Failed to open '{}': {err}", item.title);
                            }
                        }
                        self.force_redraw(RefreshMode::PartialGray);
                    }
                }
            }
            Action::AddonsLoadDemoCatalog => {
                self.active_provider_idx = None;
                self.catalog_query.clear();
                self.active_catalog_title = Some("Standard Ebooks & Indie OC (Demo Feed)".to_string());
                self.catalog_items = vec![
                    CatalogItem {
                        id: "se-meditations".to_string(),
                        title: "Meditations".to_string(),
                        author: "Marcus Aurelius".to_string(),
                        format: "EPUB".to_string(),
                        summary: "Public-domain Stoic philosophy edition typeset by Standard Ebooks.".to_string(),
                        download_url: Some("https://standardebooks.org/ebooks/marcus-aurelius/meditations/george-long/downloads/marcus-aurelius_meditations_george-long.epub".to_string()),
                        nav_url: None,
                    },
                    CatalogItem {
                        id: "se-frankenstein".to_string(),
                        title: "Frankenstein".to_string(),
                        author: "Mary Shelley".to_string(),
                        format: "EPUB".to_string(),
                        summary: "The 1818 classic gothic novel in clean semantic EPUB.".to_string(),
                        download_url: Some("https://standardebooks.org/ebooks/mary-shelley/frankenstein/downloads/mary-shelley_frankenstein.epub".to_string()),
                        nav_url: None,
                    },
                    CatalogItem {
                        id: "oc-starlight".to_string(),
                        title: "Starlight Drifter Vol. 01 (CC-BY OC)".to_string(),
                        author: "Indie Creator Feed".to_string(),
                        format: "CBZ".to_string(),
                        summary: "Creator-distributed original sci-fi comic served via Eidolon manifest.json.".to_string(),
                        download_url: None,
                        nav_url: None,
                    },
                ];
                self.addons_status = "Showing demo catalog (connect Wi-Fi to browse live OPDS / manifest.json feeds)".to_string();
                self.force_redraw(RefreshMode::PartialGray);
            }
            Action::AddonsBackToProviders => {
                self.active_catalog_title = None;
                self.active_provider_idx = None;
                self.catalog_query.clear();
                self.catalog_items.clear();
                self.force_redraw(RefreshMode::PartialGray);
            }
            Action::AddonsDownloadItem(idx) => {
                if let Some(item) = self.catalog_items.get(idx).cloned() {
                    if let Some(ref active) = self.downloading_title {
                        self.addons_status =
                            format!("Already downloading '{active}' — please wait…");
                        self.force_redraw(RefreshMode::PartialGray);
                        return Ok(AppSignal::Continue);
                    }
                    if let Some(url) = item.download_url.clone() {
                        let title = item.title.clone();
                        let format = item.format.clone();
                        let dest_dir = self.addons_download_dir.clone();
                        let (tx, rx) = mpsc::channel();
                        std::thread::spawn(move || {
                            let res = download_asset(&url, &title, &format, &dest_dir)
                                .map_err(|e| format!("{e:#}"));
                            let _ = tx.send(DownloadOutcome { title, result: res });
                        });
                        self.pending_download_rx = Some(rx);
                        self.downloading_title = Some(item.title.clone());
                        self.addons_status = format!("Downloading '{}'…", item.title);
                    } else {
                        self.addons_status = format!("No direct download URL for '{}'", item.title);
                    }
                    self.force_redraw(RefreshMode::PartialGray);
                }
            }
        }
        Ok(AppSignal::Continue)
    }

    fn open_book_in_reader(&mut self, book: BookRecord, db: &LibraryDb) -> Result<()> {
        let mut session = BookSession::open(
            &book,
            self.device_info.width,
            self.device_info.height,
            self.reader_prefs,
            self.manga_opts,
            &mut self.atlas,
        )?;
        let rendered = session.render_current_page(&mut self.atlas)?;
        let _ = db.touch_opened(book.id, rendered.page as u32, rendered.total_pages as u32);
        self.next_volume_book = db.next_volume_in_series(&book).unwrap_or(None);
        if matches!(self.screen, Screen::Home | Screen::Library) {
            self.reader_return_screen = self.screen;
        }
        self.reader_page = Some(rendered);
        self.reader = Some(session);
        self.toc_show_bookmarks = false;
        self.reset_reading_session_filter();
        self.page_entered_at = Instant::now();
        self.reading_stats = db.reading_stats_today(Some(book.id)).unwrap_or_default();
        self.reload_reader_extras(db);
        self.turns_since_flash = 0;
        self.screen = Screen::Reader;
        self.overlay = Overlay::None;
        self.force_redraw(RefreshMode::FullClear);
        Ok(())
    }

    fn reset_reading_session_filter(&mut self) {
        self.session_counted_pages.clear();
        self.session_pending_turns.clear();
        self.session_qualified_secs = 0;
        self.session_committed = false;
    }

    /// Anti-flick reading filter:
    /// - Requires format-aware minimum dwell time (`>= 8s` prose, `>= 3s` manga)
    /// - Deduplicates pages within a session so bouncing back/forth never double-counts
    /// - Buffers turns until a real sit-down threshold (`>= 3` qualified pages OR `>= 60s`
    ///   verified dwell time) before committing to SQLite, so opening and glancing never
    ///   triggers false reading days.
    fn record_qualified_page_dwell(
        &mut self,
        book_id: i64,
        page: usize,
        is_manga: bool,
        elapsed_secs: u64,
        db: &LibraryDb,
    ) -> bool {
        let min_dwell = if is_manga { 3 } else { 8 };
        if elapsed_secs < min_dwell {
            return false;
        }
        if !self.session_counted_pages.insert(page) {
            return false;
        }
        let clamped = elapsed_secs.min(180);
        self.session_qualified_secs = self.session_qualified_secs.saturating_add(clamped);

        if self.session_committed {
            self.commit_single_reading_turn(book_id, clamped, db);
            return true;
        }

        self.session_pending_turns.push(PendingReadingTurn {
            book_id,
            elapsed_secs: clamped,
        });
        if self.session_pending_turns.len() >= 3 || self.session_qualified_secs >= 60 {
            self.session_committed = true;
            let turns = std::mem::take(&mut self.session_pending_turns);
            for turn in turns {
                self.commit_single_reading_turn(turn.book_id, turn.elapsed_secs, db);
            }
            return true;
        }
        false
    }

    fn commit_single_reading_turn(&mut self, book_id: i64, clamped_secs: u64, db: &LibraryDb) {
        let _ = db.record_reading_turn(book_id, clamped_secs);
        self.reading_stats.today_pages = self.reading_stats.today_pages.saturating_add(1);
        self.reading_stats.today_secs = self
            .reading_stats
            .today_secs
            .saturating_add(clamped_secs.clamp(2, 180));
        if self.reading_stats.today_pages >= 2 {
            self.reading_stats.avg_secs_per_page =
                self.reading_stats.today_secs as f32 / self.reading_stats.today_pages as f32;
        }
    }

    /// When closing or locking out of an already-committed reading session, credit the
    /// final page if the reader dwelled long enough on it.
    fn flush_final_reader_page_if_committed(&mut self, db: &LibraryDb) {
        if !self.session_committed {
            return;
        }
        let Some(ref session) = self.reader else {
            return;
        };
        let book_id = session.book_id;
        let page = session.current_page;
        let is_manga = session.kind == ReaderKind::Manga;
        let elapsed = self.page_entered_at.elapsed().as_secs();
        self.page_entered_at = Instant::now();
        self.record_qualified_page_dwell(book_id, page, is_manga, elapsed, db);
    }

    fn step_reader(&mut self, delta: i32, db: &LibraryDb) -> Result<()> {
        let Some(ref mut session) = self.reader else {
            return Ok(());
        };
        let prev_page = session.current_page;
        let target = (prev_page as i32 + delta)
            .clamp(0, session.total_pages().saturating_sub(1) as i32) as usize;
        if target == prev_page {
            return Ok(());
        }
        let is_manga = session.kind == ReaderKind::Manga;
        let book_id = session.book_id;
        // Measure dwell time BEFORE rasterizing the target page so slow image
        // decoding/dithering never inflates dwell time and sneaks rapid flicks past the filter.
        let elapsed = self.page_entered_at.elapsed().as_secs();
        session.go_to_page(target);
        let rendered = session.render_current_page(&mut self.atlas)?;
        self.reader_page = Some(rendered);
        self.page_entered_at = Instant::now();
        // Only forward reading progress counts toward daily reading activity & streaks.
        if delta > 0 {
            self.record_qualified_page_dwell(book_id, prev_page, is_manga, elapsed, db);
        }
        self.persist_reader_progress(db);
        // Only reload stylus annotations for the new page (bookmarks don't change on page turns).
        if let Some(ref session) = self.reader {
            self.reader_page_annotations = self
                .notes_db
                .load_book_annotations(session.book_id, session.current_page as u32)
                .unwrap_or_default();
        }

        self.turns_since_flash += 1;
        let flash_every = if is_manga {
            u32::from(self.settings.manga_flash_every.max(1))
        } else {
            6
        };
        let mode = if self.turns_since_flash >= flash_every {
            self.turns_since_flash = 0;
            RefreshMode::FullClear
        } else {
            RefreshMode::PartialGray
        };
        self.force_redraw(mode);
        Ok(())
    }

    fn refresh_manga_session(&mut self, db: &LibraryDb) -> Result<()> {
        if let Some(ref mut session) = self.reader {
            if session.kind == ReaderKind::Manga {
                session.update_manga_options(self.manga_opts)?;
                self.reader_page = Some(session.render_current_page(&mut self.atlas)?);
                self.persist_reader_progress(db);
                self.force_redraw(RefreshMode::PartialGray);
            }
        }
        Ok(())
    }

    pub fn is_current_page_bookmarked(&self) -> bool {
        let Some(ref session) = self.reader else {
            return false;
        };
        let cur = session.current_page as u32;
        self.reader_bookmarks.iter().any(|b| b.page == cur)
    }

    fn reload_reader_extras(&mut self, db: &LibraryDb) {
        if let Some(ref session) = self.reader {
            self.reader_bookmarks = db.list_bookmarks(session.book_id).unwrap_or_default();
            self.reader_page_annotations = self
                .notes_db
                .load_book_annotations(session.book_id, session.current_page as u32)
                .unwrap_or_default();
        } else {
            self.reader_bookmarks.clear();
            self.reader_page_annotations.clear();
        }
    }

    fn persist_reader_progress(&self, db: &LibraryDb) {
        if let Some(ref session) = self.reader {
            let _ = db.touch_opened(
                session.book_id,
                session.current_page as u32,
                session.total_pages() as u32,
            );
        }
    }
}

/// Group books sharing the same `series: Some(name)` into a stacked `LibraryEntry::Series`
/// when browsing top-level shelves (All / Books / Manga) with >= 2 volumes in the series.
/// Inside a series drill-down, search query, or Reading shelf, every volume is shown flat.
fn build_library_entries(books: &[BookRecord], filter: &LibraryFilter) -> Vec<LibraryEntry> {
    let allow_stacking = filter.series.is_none()
        && filter.query.trim().is_empty()
        && filter.shelf != Some(ShelfKind::Reading);
    if !allow_stacking {
        return (0..books.len()).map(LibraryEntry::Book).collect();
    }

    // Count volumes per series name so single-volume works stay as standalone books.
    let mut series_counts: HashMap<&str, usize> = HashMap::new();
    for b in books {
        if let Some(ref s) = b.series {
            *series_counts.entry(s.as_str()).or_insert(0) += 1;
        }
    }

    let mut entries = Vec::with_capacity(books.len());
    let mut emitted_series: HashMap<&str, usize> = HashMap::new();

    for (idx, b) in books.iter().enumerate() {
        if let Some(ref ser) = b.series {
            if series_counts.get(ser.as_str()).copied().unwrap_or(0) >= 2 {
                if emitted_series.contains_key(ser.as_str()) {
                    continue;
                }
                // Gather all indices belonging to this series.
                let mut members: Vec<usize> = books
                    .iter()
                    .enumerate()
                    .filter_map(|(i, m)| (m.series.as_deref() == Some(ser.as_str())).then_some(i))
                    .collect();
                // Sort members by volume order to pick Vol. 1 cleanly if none opened yet.
                members.sort_by(|&a, &b_i| {
                    let ia = books[a].series_index.unwrap_or(99999.0);
                    let ib = books[b_i].series_index.unwrap_or(99999.0);
                    ia.total_cmp(&ib).then_with(|| books[a].title.cmp(&books[b_i].title))
                });

                let volume_count = members.len();
                let finished_count = members.iter().filter(|&&i| books[i].progress >= 0.99).count();
                // Prefer the most recently opened in-progress volume, otherwise the first unread volume.
                let cover_book_idx = members
                    .iter()
                    .copied()
                    .filter(|&i| books[i].last_opened > 0 && books[i].progress < 0.99)
                    .max_by_key(|&i| books[i].last_opened)
                    .or_else(|| members.iter().copied().find(|&i| books[i].progress < 0.99))
                    .unwrap_or(members[0]);

                let rep = &books[cover_book_idx];
                let active_vol_label = if let Some(vnum) = rep.series_index {
                    if (vnum - vnum.round()).abs() < 0.01 {
                        format!("Vol. {}", vnum.round() as u32)
                    } else {
                        format!("Vol. {vnum:.1}")
                    }
                } else {
                    format!("{volume_count} vols")
                };

                let progress = members.iter().map(|&i| books[i].progress).sum::<f32>()
                    / (volume_count.max(1) as f32);

                let entry_idx = entries.len();
                emitted_series.insert(ser.as_str(), entry_idx);
                entries.push(LibraryEntry::Series(SeriesStack {
                    name: ser.clone(),
                    author: rep.author.clone(),
                    volume_count,
                    finished_count,
                    cover_book_idx,
                    active_vol_label,
                    progress,
                }));
                continue;
            }
        }
        entries.push(LibraryEntry::Book(idx));
    }
    entries
}
