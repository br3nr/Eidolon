use std::collections::HashMap;
use std::path::PathBuf;

use anyhow::Result;
use eidolon_gfx::{color, Canvas, FontAtlas};
use eidolon_hal::{
    Button, DeviceInfo, Display, InputEvent, Rect, RefreshMode, RefreshReport, SystemControl,
    SystemStatus, TouchPhase,
};
use eidolon_library::{
    load_thumbnail, BookRecord, LibraryDb, LibraryFilter, RawThumbnail, ShelfKind, SortOrder,
};
use eidolon_reader::{BookSession, MangaOptions, PageRender, ReaderKind, ReaderPrefs};

use crate::render;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Library,
    Notes,
    Addons,
    Bench,
    Reader,
}

impl Screen {
    pub const ALL: [Screen; 4] = [Screen::Library, Screen::Notes, Screen::Addons, Screen::Bench];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Library => "Library",
            Self::Notes => "Notes",
            Self::Addons => "Addons",
            Self::Bench => "Hardware Bench",
            Self::Reader => "Reader",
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
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    SwitchScreen(Screen),
    ToggleQuickDrawer,
    CloseOverlay,
    SelectShelf(ShelfKind),
    CycleSort,
    ToggleViewMode,
    OpenSearch,
    SearchKey(char),
    SearchBackspace,
    SearchClear,
    PrevPage,
    NextPage,
    OpenBook(usize),
    StartReading(usize),
    CloseReader,
    ToggleReaderHud,
    OpenReaderToc,
    JumpToPage(usize),
    ReaderJumpDelta(i32),
    ReaderFontDelta(i8),
    ReaderCycleMargin,
    MangaToggleCrop,
    MangaToggleSplit,
    MangaToggleRtl,
    MangaToggleDither,
    MangaGammaDelta(i8),
    AdjustBrightness(i8),
    SetBrightness(u8),
    AdjustWarmth(i8),
    SetWarmth(u8),
    ToggleWifi,
    FullRefresh,
    Sleep,
    ExitToNickel,
    BenchRefresh(RefreshMode),
    ClearSketch,
}

#[derive(Debug, Clone)]
pub struct HitTarget {
    pub rect: Rect,
    pub action: Action,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppSignal {
    Continue,
    ExitToNickel,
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

pub struct EidolonApp {
    pub screen: Screen,
    pub view_mode: LibraryViewMode,
    pub overlay: Overlay,
    pub filter: LibraryFilter,
    pub page: usize,
    pub books: Vec<BookRecord>,
    pub device_info: DeviceInfo,
    pub system_status: SystemStatus,
    pub input_probe: Vec<String>,
    pub last_refresh: Option<RefreshReport>,
    pub last_event_text: String,
    pub scanning: bool,
    pub reader: Option<BookSession>,
    pub reader_page: Option<PageRender>,
    pub reader_prefs: ReaderPrefs,
    pub manga_opts: MangaOptions,
    pub turns_since_flash: u32,
    pub bench_counter: u32,
    pub bench_toggle: bool,
    pub sketch_rect: Rect,
    pub sketch_strokes: Vec<StrokeSegment>,
    last_pen_pos: Option<(i32, i32)>,
    pub hits: Vec<HitTarget>,
    thumb_cache: HashMap<PathBuf, Option<RawThumbnail>>,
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
        };
        let books = db.list(&filter)?;
        let canvas = Canvas::new(device_info.width, device_info.height);
        Ok(Self {
            screen: Screen::Library,
            view_mode: LibraryViewMode::Grid,
            overlay: Overlay::None,
            filter,
            page: 0,
            books,
            device_info,
            system_status,
            input_probe,
            last_refresh: None,
            last_event_text: "Ready — tap UI, press page buttons, or draw with stylus".to_string(),
            scanning: false,
            reader: None,
            reader_page: None,
            reader_prefs: ReaderPrefs::default(),
            manga_opts: MangaOptions::default(),
            turns_since_flash: 0,
            bench_counter: 0,
            bench_toggle: false,
            sketch_rect: Rect::new(48, 1280, 1344, 560),
            sketch_strokes: Vec::new(),
            last_pen_pos: None,
            hits: Vec::new(),
            thumb_cache: HashMap::new(),
            atlas: FontAtlas::new(),
            canvas,
            needs_redraw: Some(RefreshMode::FullClear),
        })
    }

    pub fn items_per_page(&self) -> usize {
        match self.view_mode {
            LibraryViewMode::Grid => 6,
            LibraryViewMode::List => 9,
        }
    }

    pub fn total_pages(&self) -> usize {
        let per = self.items_per_page();
        self.books.len().div_ceil(per).max(1)
    }

    pub fn reload_books(&mut self, db: &LibraryDb) -> Result<()> {
        self.books = db.list(&self.filter)?;
        let max_page = self.total_pages().saturating_sub(1);
        if self.page > max_page {
            self.page = max_page;
        }
        Ok(())
    }

    pub fn thumbnail_for(&mut self, book: &BookRecord) -> Option<&RawThumbnail> {
        let path = book.thumb_path.as_ref()?.clone();
        if !self.thumb_cache.contains_key(&path) {
            let loaded = load_thumbnail(&path).ok();
            self.thumb_cache.insert(path.clone(), loaded);
        }
        self.thumb_cache.get(&path).and_then(|o| o.as_ref())
    }

    pub fn force_redraw(&mut self, mode: RefreshMode) {
        self.needs_redraw = Some(match self.needs_redraw {
            Some(existing) => existing.merge(mode),
            None => mode,
        });
    }

    /// Render the current UI into the canvas and flush dirty regions to `display`.
    pub fn render_and_flush(&mut self, display: &mut dyn Display) -> Result<Option<RefreshReport>> {
        if let Some(mode) = self.needs_redraw.take() {
            render::render_app(self, mode);
        }
        let report = self.canvas.flush(display)?;
        if let Some(r) = report {
            self.last_refresh = Some(r);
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
        match event {
            InputEvent::Quit => return Ok(AppSignal::ExitToNickel),
            InputEvent::ButtonDown(btn) => {
                self.last_event_text = format!("ButtonDown({btn:?})");
                return self.handle_button(btn, db, display, sys);
            }
            InputEvent::ButtonUp(btn) => {
                self.last_event_text = format!("ButtonUp({btn:?})");
            }
            InputEvent::Stylus(st) => {
                self.last_event_text = format!(
                    "Stylus {:?} ({}, {}) p={} side={} eraser={}",
                    st.phase, st.x, st.y, st.pressure, st.side_button, st.eraser
                );
                if self.overlay == Overlay::None
                    && matches!(self.screen, Screen::Bench | Screen::Notes)
                    && self.sketch_rect.contains(st.x, st.y)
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
                self.last_event_text = format!("Touch {:?} ({x}, {y})", phase);
                if self.overlay == Overlay::None
                    && matches!(self.screen, Screen::Bench | Screen::Notes)
                    && self.sketch_rect.contains(x, y)
                {
                    self.handle_sketch_point(x, y, phase, 2048, false, display)?;
                    return Ok(AppSignal::Continue);
                }
                if phase == TouchPhase::Up {
                    self.last_pen_pos = None;
                    if let Some(action) = self.hit_test(x, y) {
                        return self.apply_action(action, db, display, sys);
                    } else if self.overlay != Overlay::None {
                        self.overlay = Overlay::None;
                        self.force_redraw(RefreshMode::FastDu);
                    }
                }
            }
        }
        Ok(AppSignal::Continue)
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
        match phase {
            TouchPhase::Down => {
                self.last_pen_pos = Some((x, y));
                let radius = if eraser { 16 } else { (pressure / 900).clamp(2, 6) as i32 };
                let gray = if eraser { color::WHITE } else { color::BLACK };
                self.canvas.fill_circle(x, y, radius, gray);
                let dirty = Rect::new(
                    x - radius - 2,
                    y - radius - 2,
                    ((radius + 2) * 2) as u32,
                    ((radius + 2) * 2) as u32,
                );
                self.canvas.mark_dirty(dirty, RefreshMode::FastA2);
                self.sketch_strokes.push(StrokeSegment {
                    x0: x,
                    y0: y,
                    x1: x,
                    y1: y,
                    width: radius * 2,
                    erase: eraser,
                });
                if let Some(r) = self.canvas.flush(display)? {
                    self.last_refresh = Some(r);
                }
            }
            TouchPhase::Move => {
                let (x0, y0) = self.last_pen_pos.unwrap_or((x, y));
                let width = if eraser { 28 } else { (pressure / 450).clamp(3, 10) as i32 };
                let gray = if eraser { color::WHITE } else { color::BLACK };
                self.canvas.draw_line(x0, y0, x, y, width, gray);
                let pad = width + 4;
                let min_x = x0.min(x) - pad;
                let min_y = y0.min(y) - pad;
                let max_x = x0.max(x) + pad;
                let max_y = y0.max(y) + pad;
                self.canvas.mark_dirty(
                    Rect::new(min_x, min_y, (max_x - min_x) as u32, (max_y - min_y) as u32),
                    RefreshMode::FastA2,
                );
                self.sketch_strokes.push(StrokeSegment {
                    x0,
                    y0,
                    x1: x,
                    y1: y,
                    width,
                    erase: eraser,
                });
                self.last_pen_pos = Some((x, y));
                if let Some(r) = self.canvas.flush(display)? {
                    self.last_refresh = Some(r);
                }
            }
            TouchPhase::Up => {
                self.last_pen_pos = None;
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
            Button::PageNext => self.apply_action(Action::NextPage, db, display, sys),
            Button::PagePrev => self.apply_action(Action::PrevPage, db, display, sys),
            Button::Home => self.apply_action(Action::SwitchScreen(Screen::Library), db, display, sys),
            Button::Back => self.apply_action(Action::CloseOverlay, db, display, sys),
            Button::Power => self.apply_action(Action::Sleep, db, display, sys),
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
            Action::SwitchScreen(s) => {
                self.screen = s;
                self.overlay = Overlay::None;
                self.force_redraw(RefreshMode::FastDu);
            }
            Action::ToggleQuickDrawer => {
                self.overlay = if self.overlay == Overlay::QuickDrawer {
                    Overlay::None
                } else {
                    Overlay::QuickDrawer
                };
                self.force_redraw(RefreshMode::FastDu);
            }
            Action::CloseOverlay => {
                if self.overlay != Overlay::None {
                    self.overlay = Overlay::None;
                    self.force_redraw(RefreshMode::FastDu);
                }
            }
            Action::SelectShelf(shelf) => {
                self.filter.shelf = Some(shelf);
                self.page = 0;
                self.reload_books(db)?;
                self.force_redraw(RefreshMode::FastDu);
            }
            Action::CycleSort => {
                self.filter.sort = self.filter.sort.next();
                self.page = 0;
                self.reload_books(db)?;
                self.force_redraw(RefreshMode::FastDu);
            }
            Action::ToggleViewMode => {
                self.view_mode = match self.view_mode {
                    LibraryViewMode::Grid => LibraryViewMode::List,
                    LibraryViewMode::List => LibraryViewMode::Grid,
                };
                self.page = 0;
                self.force_redraw(RefreshMode::PartialGray);
            }
            Action::OpenSearch => {
                self.overlay = Overlay::Search;
                self.force_redraw(RefreshMode::FastDu);
            }
            Action::SearchKey(ch) => {
                if self.filter.query.len() < 32 {
                    self.filter.query.push(ch);
                    self.page = 0;
                    self.reload_books(db)?;
                    self.force_redraw(RefreshMode::FastA2);
                }
            }
            Action::SearchBackspace => {
                self.filter.query.pop();
                self.page = 0;
                self.reload_books(db)?;
                self.force_redraw(RefreshMode::FastA2);
            }
            Action::SearchClear => {
                self.filter.query.clear();
                self.page = 0;
                self.reload_books(db)?;
                self.force_redraw(RefreshMode::FastDu);
            }
            Action::PrevPage => {
                if self.screen == Screen::Reader {
                    self.step_reader(-1, db)?;
                } else if self.screen == Screen::Library && self.page > 0 {
                    self.page -= 1;
                    self.force_redraw(RefreshMode::PartialGray);
                }
            }
            Action::NextPage => {
                if self.screen == Screen::Reader {
                    self.step_reader(1, db)?;
                } else if self.screen == Screen::Library && self.page + 1 < self.total_pages() {
                    self.page += 1;
                    self.force_redraw(RefreshMode::PartialGray);
                }
            }
            Action::OpenBook(idx) => {
                if idx < self.books.len() {
                    self.overlay = Overlay::BookDetail(idx);
                    self.force_redraw(RefreshMode::PartialGray);
                }
            }
            Action::StartReading(idx) => {
                if let Some(book) = self.books.get(idx).cloned() {
                    let mut session = BookSession::open(
                        &book,
                        self.device_info.width,
                        self.device_info.height,
                        self.reader_prefs,
                        self.manga_opts,
                        &mut self.atlas,
                    )?;
                    let rendered = session.render_current_page(&mut self.atlas)?;
                    let _ = db.touch_opened(
                        book.id,
                        rendered.page as u32,
                        rendered.total_pages as u32,
                    );
                    self.reader_page = Some(rendered);
                    self.reader = Some(session);
                    self.turns_since_flash = 0;
                    self.screen = Screen::Reader;
                    self.overlay = Overlay::None;
                    self.force_redraw(RefreshMode::FullClear);
                }
            }
            Action::CloseReader => {
                self.persist_reader_progress(db);
                self.reader = None;
                self.reader_page = None;
                self.overlay = Overlay::None;
                self.screen = Screen::Library;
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
                    self.force_redraw(RefreshMode::FastDu);
                }
            }
            Action::OpenReaderToc => {
                if self.screen == Screen::Reader {
                    self.overlay = Overlay::ReaderToc;
                    self.force_redraw(RefreshMode::FastDu);
                }
            }
            Action::JumpToPage(page) => {
                if let Some(ref mut session) = self.reader {
                    session.go_to_page(page);
                    let rendered = session.render_current_page(&mut self.atlas)?;
                    self.reader_page = Some(rendered);
                    self.overlay = Overlay::None;
                    self.persist_reader_progress(db);
                    self.force_redraw(RefreshMode::PartialGray);
                }
            }
            Action::ReaderJumpDelta(delta) => {
                self.step_reader(delta, db)?;
            }
            Action::ReaderFontDelta(delta) => {
                let next = (self.reader_prefs.font_size + f32::from(delta)).clamp(24.0, 56.0);
                self.reader_prefs.font_size = next;
                if let Some(ref mut session) = self.reader {
                    session.update_text_prefs(self.reader_prefs, &mut self.atlas);
                    self.reader_page = Some(session.render_current_page(&mut self.atlas)?);
                    self.persist_reader_progress(db);
                    self.force_redraw(RefreshMode::PartialGray);
                }
            }
            Action::ReaderCycleMargin => {
                self.reader_prefs.margin_x = match self.reader_prefs.margin_x {
                    64 => 96,
                    96 => 136,
                    _ => 64,
                };
                if let Some(ref mut session) = self.reader {
                    session.update_text_prefs(self.reader_prefs, &mut self.atlas);
                    self.reader_page = Some(session.render_current_page(&mut self.atlas)?);
                    self.persist_reader_progress(db);
                    self.force_redraw(RefreshMode::PartialGray);
                }
            }
            Action::MangaToggleCrop => {
                self.manga_opts.auto_crop = !self.manga_opts.auto_crop;
                self.refresh_manga_session(db)?;
            }
            Action::MangaToggleSplit => {
                self.manga_opts.split_spreads = !self.manga_opts.split_spreads;
                self.refresh_manga_session(db)?;
            }
            Action::MangaToggleRtl => {
                self.manga_opts.rtl = !self.manga_opts.rtl;
                self.refresh_manga_session(db)?;
            }
            Action::MangaToggleDither => {
                self.manga_opts.dither = self.manga_opts.dither.toggle();
                self.refresh_manga_session(db)?;
            }
            Action::MangaGammaDelta(delta) => {
                self.manga_opts.gamma =
                    (self.manga_opts.gamma + (f32::from(delta) * 0.1)).clamp(0.8, 2.4);
                self.refresh_manga_session(db)?;
            }
            Action::AdjustBrightness(delta) => {
                let next = (i16::from(self.system_status.frontlight_brightness) + i16::from(delta))
                    .clamp(0, 100) as u8;
                sys.set_frontlight(next, self.system_status.frontlight_warmth)?;
                self.system_status = sys.status();
                self.force_redraw(RefreshMode::FastA2);
            }
            Action::SetBrightness(val) => {
                sys.set_frontlight(val.min(100), self.system_status.frontlight_warmth)?;
                self.system_status = sys.status();
                self.force_redraw(RefreshMode::FastA2);
            }
            Action::AdjustWarmth(delta) => {
                let next = (i16::from(self.system_status.frontlight_warmth) + i16::from(delta))
                    .clamp(0, 100) as u8;
                sys.set_frontlight(self.system_status.frontlight_brightness, next)?;
                self.system_status = sys.status();
                self.force_redraw(RefreshMode::FastA2);
            }
            Action::SetWarmth(val) => {
                sys.set_frontlight(self.system_status.frontlight_brightness, val.min(100))?;
                self.system_status = sys.status();
                self.force_redraw(RefreshMode::FastA2);
            }
            Action::ToggleWifi => {
                let next = !self.system_status.wifi_enabled;
                sys.set_wifi(next)?;
                self.system_status = sys.status();
                self.force_redraw(RefreshMode::FastDu);
            }
            Action::FullRefresh => {
                self.overlay = Overlay::None;
                self.force_redraw(RefreshMode::FullClear);
            }
            Action::Sleep => {
                sys.request_sleep()?;
                self.last_event_text = "Sleep requested".to_string();
                self.force_redraw(RefreshMode::FastDu);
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
                self.canvas.mark_dirty(telemetry, RefreshMode::FastA2);
                self.canvas.flush(display)?;
            }
            Action::ClearSketch => {
                self.sketch_strokes.clear();
                self.force_redraw(RefreshMode::FastDu);
            }
        }
        Ok(AppSignal::Continue)
    }

    fn step_reader(&mut self, delta: i32, db: &LibraryDb) -> Result<()> {
        let Some(ref mut session) = self.reader else {
            return Ok(());
        };
        let target = (session.current_page as i32 + delta)
            .clamp(0, session.total_pages().saturating_sub(1) as i32) as usize;
        if target == session.current_page {
            return Ok(());
        }
        session.go_to_page(target);
        let rendered = session.render_current_page(&mut self.atlas)?;
        self.reader_page = Some(rendered);
        self.persist_reader_progress(db);

        self.turns_since_flash += 1;
        let mode = if self.turns_since_flash >= 6 {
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
