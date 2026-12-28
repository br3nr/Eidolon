use eidolon_hal::{
    Button, Display, InputEvent, InputSource, RefreshMode, StylusEvent, SystemControl, TouchPhase,
};
use eidolon_library::{LibraryDb, ShelfKind};
use eidolon_sim::{SimDisplay, SimInput, SimSystem};
use eidolon_ui::{Action, AppSignal, EidolonApp, LibraryViewMode, Overlay, Screen};

fn setup() -> (EidolonApp, LibraryDb, SimDisplay, SimSystem) {
    let db = LibraryDb::open_in_memory().unwrap();
    db.seed_demo_books().unwrap();
    let mut display = SimDisplay::default();
    let input = SimInput::default();
    let mut sys = SimSystem::default();
    let mut app = EidolonApp::new(
        display.device_info(),
        sys.status(),
        input.probe_summary(),
        &db,
    )
    .unwrap();
    // Existing library-focused tests start from Library; dedicated Home tests construct EidolonApp directly.
    app.apply_action(Action::SwitchScreen(Screen::Library), &db, &mut display, &mut sys)
        .unwrap();
    (app, db, display, sys)
}

#[test]
fn shelf_filtering_search_and_physical_buttons_work() {
    let (mut app, db, mut display, mut sys) = setup();
    app.render_and_flush(&mut display).unwrap();
    assert_eq!(app.books.len(), 12);
    assert_eq!(app.page, 0);
    assert_eq!(app.total_pages(), 2);

    // Physical PageNext flips library page
    app.handle_event(InputEvent::ButtonDown(Button::PageNext), &db, &mut display, &mut sys)
        .unwrap();
    app.render_and_flush(&mut display).unwrap();
    assert_eq!(app.page, 1);

    // Filter down to Manga shelf
    app.apply_action(Action::SelectShelf(ShelfKind::Manga), &db, &mut display, &mut sys)
        .unwrap();
    assert_eq!(app.books.len(), 6);
    assert_eq!(app.page, 0);

    // Search keyboard filters live
    app.apply_action(Action::SelectShelf(ShelfKind::All), &db, &mut display, &mut sys)
        .unwrap();
    for ch in ['v', 'a', 'g'] {
        app.apply_action(Action::SearchKey(ch), &db, &mut display, &mut sys)
            .unwrap();
    }
    assert_eq!(app.books.len(), 1);
    assert_eq!(app.books[0].title, "Vagabond Vol. 01");
}

#[test]
fn quick_drawer_controls_and_exit_signal() {
    let (mut app, db, mut display, mut sys) = setup();
    app.apply_action(Action::ToggleQuickDrawer, &db, &mut display, &mut sys)
        .unwrap();
    assert_eq!(app.overlay, Overlay::QuickDrawer);

    let before_b = sys.status().frontlight_brightness;
    app.apply_action(Action::AdjustBrightness(20), &db, &mut display, &mut sys)
        .unwrap();
    assert_eq!(sys.status().frontlight_brightness, (before_b + 20).min(100));

    app.apply_action(Action::ToggleWifi, &db, &mut display, &mut sys)
        .unwrap();
    assert!(sys.status().wifi_enabled);

    let sig = app
        .apply_action(Action::ExitToNickel, &db, &mut display, &mut sys)
        .unwrap();
    assert_eq!(sig, AppSignal::ExitToNickel);
}

#[test]
fn bench_and_stylus_use_partial_fast_a2_refreshes() {
    let (mut app, db, mut display, mut sys) = setup();
    app.apply_action(Action::SwitchScreen(Screen::Bench), &db, &mut display, &mut sys)
        .unwrap();
    app.render_and_flush(&mut display).unwrap();

    let count_before = display.history.len();
    app.apply_action(
        Action::BenchRefresh(RefreshMode::FastA2),
        &db,
        &mut display,
        &mut sys,
    )
    .unwrap();
    let patch_flush = display.history[count_before];
    assert_eq!(patch_flush.mode, RefreshMode::FastA2);
    assert!(patch_flush.region.area() < (1440 * 1920) / 3);

    // Draw a short MPP stylus stroke and verify minimal dirty rect + A2 waveform
    let before_stroke = display.history.len();
    app.handle_event(
        InputEvent::Stylus(StylusEvent {
            x: 300,
            y: 1400,
            pressure: 2000,
            side_button: false,
            eraser: false,
            phase: TouchPhase::Down,
        }),
        &db,
        &mut display,
        &mut sys,
    )
    .unwrap();
    app.handle_event(
        InputEvent::Stylus(StylusEvent {
            x: 360,
            y: 1440,
            pressure: 2400,
            side_button: false,
            eraser: false,
            phase: TouchPhase::Move,
        }),
        &db,
        &mut display,
        &mut sys,
    )
    .unwrap();
    let stroke_flush = *display.history.last().unwrap();
    assert!(display.history.len() > before_stroke);
    assert_eq!(stroke_flush.mode, RefreshMode::FastA2);
    assert!(stroke_flush.region.w < 120 && stroke_flush.region.h < 120);
}

#[test]
fn view_mode_toggle_switches_grid_and_list() {
    let (mut app, db, mut display, mut sys) = setup();
    assert_eq!(app.view_mode, LibraryViewMode::Grid);
    app.apply_action(Action::ToggleViewMode, &db, &mut display, &mut sys)
        .unwrap();
    assert_eq!(app.view_mode, LibraryViewMode::List);
    assert_eq!(app.items_per_page(), 10);
}

#[test]
fn sleep_screen_enters_and_wakes_cleanly() {
    let (mut app, db, mut display, mut sys) = setup();
    let initial_brightness = app.system_status.frontlight_brightness;
    // Enable Wi-Fi first to confirm sleep automatically powers down the radio.
    app.apply_action(Action::ToggleWifi, &db, &mut display, &mut sys)
        .unwrap();
    assert!(app.system_status.wifi_enabled);

    app.apply_action(Action::Sleep, &db, &mut display, &mut sys)
        .unwrap();
    assert_eq!(app.screen, Screen::Sleep);
    // Kernel suspend is deferred by a 1.2s non-blocking grace window so swift
    // lock -> unlock cancels suspend immediately with zero delay.
    assert!(app.pending_suspend_delay().is_some());
    assert_eq!(sys.sleep_requests, 0);
    assert!(!app.system_status.wifi_enabled);
    assert_eq!(app.system_status.frontlight_brightness, 0);

    // Accidental screen taps must NOT wake a locked e-reader
    app.handle_event(
        InputEvent::Touch {
            x: 500,
            y: 500,
            phase: TouchPhase::Up,
        },
        &db,
        &mut display,
        &mut sys,
    )
    .unwrap();
    assert_eq!(app.screen, Screen::Sleep);

    // Pressing power button wakes back to Library and restores frontlight brightness
    app.handle_event(
        InputEvent::ButtonDown(Button::Power),
        &db,
        &mut display,
        &mut sys,
    )
    .unwrap();
    assert_eq!(app.screen, Screen::Library);
    assert_eq!(app.system_status.frontlight_brightness, initial_brightness);
}

#[test]
fn reader_bookmarks_and_inline_stylus_margin_annotations_persist() {
    let (mut app, db, mut display, mut sys) = setup();
    app.apply_action(Action::StartReading(0), &db, &mut display, &mut sys)
        .unwrap();
    app.apply_action(Action::JumpToPage(1), &db, &mut display, &mut sys)
        .unwrap();
    app.render_and_flush(&mut display).unwrap();

    // Toggle bookmark on page 1
    assert!(!app.is_current_page_bookmarked());
    app.apply_action(Action::ToggleBookmark, &db, &mut display, &mut sys)
        .unwrap();
    assert!(app.is_current_page_bookmarked());
    assert_eq!(app.reader_bookmarks.len(), 1);

    // Draw inline stylus margin stroke directly on the reader page
    for (x, y, phase) in [
        (64, 300, TouchPhase::Down),
        (64, 420, TouchPhase::Move),
        (72, 460, TouchPhase::Up),
    ] {
        app.handle_event(
            InputEvent::Stylus(StylusEvent {
                x,
                y,
                pressure: 2200,
                side_button: false,
                eraser: false,
                phase,
            }),
            &db,
            &mut display,
            &mut sys,
        )
        .unwrap();
    }
    assert_eq!(app.reader_page_annotations.len(), 1);

    // Turn away and jump back — annotation and bookmark must reload from SQLite
    app.apply_action(Action::JumpToPage(0), &db, &mut display, &mut sys)
        .unwrap();
    assert!(app.reader_page_annotations.is_empty());
    app.apply_action(Action::JumpToPage(1), &db, &mut display, &mut sys)
        .unwrap();
    assert_eq!(app.reader_page_annotations.len(), 1);
    assert!(app.is_current_page_bookmarked());

    // Clear ink removes annotations on this page
    app.apply_action(Action::ClearReaderAnnotations, &db, &mut display, &mut sys)
        .unwrap();
    assert!(app.reader_page_annotations.is_empty());
}

#[test]
fn notes_notebook_picker_creates_and_switches_notebooks() {
    let (mut app, db, mut display, mut sys) = setup();
    app.apply_action(Action::SwitchScreen(Screen::Notes), &db, &mut display, &mut sys)
        .unwrap();
    let initial = app.notebooks.len();
    app.apply_action(Action::OpenNotebookPicker, &db, &mut display, &mut sys)
        .unwrap();
    assert_eq!(app.overlay, Overlay::NotebookPicker);
    app.render_and_flush(&mut display).unwrap();

    app.apply_action(Action::NotesNewNotebook, &db, &mut display, &mut sys)
        .unwrap();
    assert_eq!(app.notebooks.len(), initial + 1);
    assert_eq!(app.overlay, Overlay::None);
}

#[test]
fn reader_opens_epub_turns_pages_with_cache_and_handles_manga_options() {
    let (mut app, db, mut display, mut sys) = setup();

    // Open EPUB (index 0: The Way of Kings)
    app.apply_action(Action::StartReading(0), &db, &mut display, &mut sys)
        .unwrap();
    assert_eq!(app.screen, Screen::Reader);
    app.render_and_flush(&mut display).unwrap();

    // Jump to page 0 then turn forward via physical PageNext
    app.apply_action(Action::JumpToPage(0), &db, &mut display, &mut sys)
        .unwrap();
    app.handle_event(
        InputEvent::ButtonDown(Button::PageNext),
        &db,
        &mut display,
        &mut sys,
    )
    .unwrap();
    assert_eq!(app.reader.as_ref().unwrap().current_page, 1);
    assert!(app.reader_page.as_ref().unwrap().cache_hit);

    // Open HUD & TOC, then close reader back to Library
    app.apply_action(Action::ToggleReaderHud, &db, &mut display, &mut sys)
        .unwrap();
    assert_eq!(app.overlay, Overlay::ReaderHud);
    app.apply_action(Action::OpenReaderToc, &db, &mut display, &mut sys)
        .unwrap();
    assert_eq!(app.overlay, Overlay::ReaderToc);
    app.apply_action(Action::CloseReader, &db, &mut display, &mut sys)
        .unwrap();
    assert_eq!(app.screen, Screen::Library);

    // Open CBZ Manga (index 1: Vagabond Vol. 01) and toggle KCC options
    app.apply_action(Action::StartReading(1), &db, &mut display, &mut sys)
        .unwrap();
    app.apply_action(Action::MangaToggleDither, &db, &mut display, &mut sys)
        .unwrap();
    app.render_and_flush(&mut display).unwrap();
    assert_eq!(app.screen, Screen::Reader);
}

#[test]
fn tab_navigation_uses_grayscale_and_live_ink_polishes_on_pen_up() {
    let (mut app, db, mut display, mut sys) = setup();
    // Flush the initial boot FullClear frame first.
    app.render_and_flush(&mut display).unwrap();

    // Switching tabs and turning Cover Grid pages must use FullClear (16-level flashing
    // GC16), never 1-bit DU/A2 or non-flashing PartialGray, so dark covers never ghost
    // behind the next page or tab on Kobo Sage's Sunxi EPDC.
    app.apply_action(Action::NextPage, &db, &mut display, &mut sys)
        .unwrap();
    let page2_flush = app.render_and_flush(&mut display).unwrap().unwrap();
    assert_eq!(page2_flush.mode, RefreshMode::FullClear);

    app.apply_action(Action::SwitchScreen(Screen::Notes), &db, &mut display, &mut sys)
        .unwrap();
    let notes_flush = app.render_and_flush(&mut display).unwrap().unwrap();
    assert_eq!(notes_flush.mode, RefreshMode::FullClear);

    // Rapid finger stroke on Notes: coalesces fast moves, then polishes the stroke
    // bounding box with PartialGray on pen-up so Sunxi never leaves 2mm ink gaps.
    let before = display.history.len();
    for (x, y, phase) in [
        (300, 500, TouchPhase::Down),
        (340, 510, TouchPhase::Move),
        (380, 520, TouchPhase::Move),
        (420, 530, TouchPhase::Move),
        (460, 540, TouchPhase::Up),
    ] {
        app.handle_event(
            InputEvent::Touch { x, y, phase },
            &db,
            &mut display,
            &mut sys,
        )
        .unwrap();
    }
    let flushes = &display.history[before..];
    // Down flushed immediately with FastA2; rapid Moves coalesced; Up polished with PartialGray.
    assert!(flushes.iter().any(|r| r.mode == RefreshMode::FastA2));
    assert!(flushes.iter().any(|r| r.mode == RefreshMode::PartialGray));
    assert!(flushes.len() < 5, "rapid moves should coalesce instead of flooding EPDC");

    // Returning to Library must use FullClear so all book covers render cleanly with zero ghosting.
    app.apply_action(Action::SwitchScreen(Screen::Library), &db, &mut display, &mut sys)
        .unwrap();
    let lib_flush = app.render_and_flush(&mut display).unwrap().unwrap();
    assert_eq!(lib_flush.mode, RefreshMode::FullClear);
}

#[test]
fn usb_plugin_triggers_prompt_and_connect_signals_usb_mode() {
    let (mut app, db, mut display, mut sys) = setup();
    app.render_and_flush(&mut display).unwrap();

    // Plugging in USB cable automatically shows the "Computer Detected" prompt
    sys.set_usb_connected(true);
    assert!(app.poll_usb_change(&sys));
    assert_eq!(app.overlay, Overlay::UsbPrompt);
    app.render_and_flush(&mut display).unwrap();

    // Cancelling dismisses the prompt until cable is unplugged and replugged
    app.apply_action(Action::DismissUsbPrompt, &db, &mut display, &mut sys)
        .unwrap();
    assert_eq!(app.overlay, Overlay::None);
    assert!(!app.poll_usb_change(&sys));

    // Unplug + replug re-shows the prompt
    sys.set_usb_connected(false);
    app.poll_usb_change(&sys);
    sys.set_usb_connected(true);
    assert!(app.poll_usb_change(&sys));
    assert_eq!(app.overlay, Overlay::UsbPrompt);

    // Accepting "Connect" switches to Screen::UsbConnected and returns EnterUsbMode
    let sig = app
        .apply_action(Action::StartUsbMode, &db, &mut display, &mut sys)
        .unwrap();
    assert_eq!(sig, AppSignal::EnterUsbMode);
    assert_eq!(app.screen, Screen::UsbConnected);
}

#[test]
fn modal_popups_absorb_taps_and_never_click_through() {
    let (mut app, db, mut display, mut sys) = setup();
    app.render_and_flush(&mut display).unwrap();

    // Open Device Controls over the Library book grid
    app.apply_action(Action::ToggleQuickDrawer, &db, &mut display, &mut sys)
        .unwrap();
    app.render_and_flush(&mut display).unwrap();
    assert_eq!(app.overlay, Overlay::QuickDrawer);

    // Tap blank paper INSIDE the Controls sheet (right over where Book 0 lives underneath)
    app.handle_event(
        InputEvent::Touch {
            x: 300,
            y: 500,
            phase: TouchPhase::Up,
        },
        &db,
        &mut display,
        &mut sys,
    )
    .unwrap();
    // Must stay on QuickDrawer and NOT open Book 0 behind it!
    assert_eq!(app.overlay, Overlay::QuickDrawer);
    assert_eq!(app.screen, Screen::Library);

    // Tap OUTSIDE the Controls sheet (over Book 3 on the lower half)
    app.handle_event(
        InputEvent::Touch {
            x: 260,
            y: 1300,
            phase: TouchPhase::Up,
        },
        &db,
        &mut display,
        &mut sys,
    )
    .unwrap();
    // Must cleanly dismiss QuickDrawer without opening Book 3 underneath!
    assert_eq!(app.overlay, Overlay::None);
    assert_eq!(app.screen, Screen::Library);
}

#[test]
fn reader_font_cycle_swap_buttons_and_catalog_search_work() {
    let (mut app, db, mut display, mut sys) = setup();
    app.render_and_flush(&mut display).unwrap();

    // 1. Reader live font cycle (Newsreader -> Atkinson -> Newsreader) + reading stats tracking
    app.apply_action(Action::StartReading(0), &db, &mut display, &mut sys)
        .unwrap();
    app.apply_action(Action::JumpToPage(0), &db, &mut display, &mut sys)
        .unwrap();
    assert_eq!(app.atlas.font_display_name(app.reader_prefs.font_family), "Newsreader");
    app.apply_action(Action::ReaderCycleFont, &db, &mut display, &mut sys)
        .unwrap();
    assert_eq!(app.atlas.font_display_name(app.reader_prefs.font_family), "Atkinson");

    // 2. Physical page button swap reverses PageNext / PagePrev (instant flick stays filtered!)
    app.apply_action(Action::NextPage, &db, &mut display, &mut sys)
        .unwrap();
    assert_eq!(app.reader.as_ref().unwrap().current_page, 1);
    assert_eq!(app.reading_stats.today_pages, 0);
    app.apply_action(Action::ToggleSwapButtons, &db, &mut display, &mut sys)
        .unwrap();
    assert!(app.settings.swap_page_buttons);
    // With buttons swapped, Button::PageNext steps backward to page 0!
    app.handle_event(
        InputEvent::ButtonDown(Button::PageNext),
        &db,
        &mut display,
        &mut sys,
    )
    .unwrap();
    assert_eq!(app.reader.as_ref().unwrap().current_page, 0);

    // 3. Catalog live search filters demo catalog cleanly
    app.apply_action(Action::CloseReader, &db, &mut display, &mut sys)
        .unwrap();
    app.apply_action(Action::SwitchScreen(Screen::Addons), &db, &mut display, &mut sys)
        .unwrap();
    app.apply_action(Action::AddonsLoadDemoCatalog, &db, &mut display, &mut sys)
        .unwrap();
    assert_eq!(app.catalog_items.len(), 3);
    app.apply_action(Action::OpenSearch, &db, &mut display, &mut sys)
        .unwrap();
    for ch in ['f', 'r', 'a', 'n', 'k'] {
        app.apply_action(Action::SearchKey(ch), &db, &mut display, &mut sys)
            .unwrap();
    }
    app.apply_action(Action::AddonsSearchCatalog, &db, &mut display, &mut sys)
        .unwrap();
    assert_eq!(app.catalog_items.len(), 1);
    assert_eq!(app.catalog_items[0].title, "Frankenstein");
}

#[test]
fn edge_swipes_adjust_brightness_and_warmth_without_turning_pages() {
    let (mut app, db, mut display, mut sys) = setup();
    app.render_and_flush(&mut display).unwrap();

    // Open EPUB on page 0
    app.apply_action(Action::StartReading(0), &db, &mut display, &mut sys)
        .unwrap();
    app.apply_action(Action::JumpToPage(0), &db, &mut display, &mut sys)
        .unwrap();
    app.render_and_flush(&mut display).unwrap();

    let start_b = app.system_status.frontlight_brightness;
    let start_w = app.system_status.frontlight_warmth;

    // 1. Swipe UP on left edge (x = 60) -> increases Brightness without turning page
    for (y, phase) in [
        (1200, TouchPhase::Down),
        (1000, TouchPhase::Move),
        (760, TouchPhase::Move),
        (760, TouchPhase::Up),
    ] {
        app.handle_event(
            InputEvent::Touch { x: 60, y, phase },
            &db,
            &mut display,
            &mut sys,
        )
        .unwrap();
    }
    assert!(app.system_status.frontlight_brightness > start_b);
    assert_eq!(app.reader.as_ref().unwrap().current_page, 0);

    // 2. Swipe UP on right edge (x = 1380) -> increases Warmth without turning page
    for (y, phase) in [
        (1200, TouchPhase::Down),
        (950, TouchPhase::Move),
        (650, TouchPhase::Move),
        (650, TouchPhase::Up),
    ] {
        app.handle_event(
            InputEvent::Touch { x: 1380, y, phase },
            &db,
            &mut display,
            &mut sys,
        )
        .unwrap();
    }
    assert!(app.system_status.frontlight_warmth > start_w);
    assert_eq!(app.reader.as_ref().unwrap().current_page, 0);

    // 3. Normal quick tap on right edge STILL turns forward to page 1!
    app.render_and_flush(&mut display).unwrap();
    app.handle_event(
        InputEvent::Touch {
            x: 1380,
            y: 900,
            phase: TouchPhase::Down,
        },
        &db,
        &mut display,
        &mut sys,
    )
    .unwrap();
    app.handle_event(
        InputEvent::Touch {
            x: 1380,
            y: 900,
            phase: TouchPhase::Up,
        },
        &db,
        &mut display,
        &mut sys,
    )
    .unwrap();
    assert_eq!(app.reader.as_ref().unwrap().current_page, 1);
}

#[test]
fn notes_palm_rejection_and_undo_redo_stack_work() {
    let (mut app, db, mut display, mut sys) = setup();
    app.render_and_flush(&mut display).unwrap();

    app.apply_action(Action::SwitchScreen(Screen::Notes), &db, &mut display, &mut sys)
        .unwrap();
    app.render_and_flush(&mut display).unwrap();

    // 1. Draw one stroke with the MPP stylus
    for (x, y, phase) in [
        (400, 600, TouchPhase::Down),
        (520, 640, TouchPhase::Move),
        (640, 620, TouchPhase::Up),
    ] {
        app.handle_event(
            InputEvent::Stylus(StylusEvent {
                x,
                y,
                pressure: 2200,
                side_button: false,
                eraser: false,
                phase,
            }),
            &db,
            &mut display,
            &mut sys,
        )
        .unwrap();
    }
    assert_eq!(app.active_note_strokes.len(), 1);

    // 2. Immediate stray palm touch inside the paper canvas must be rejected
    for (x, y, phase) in [
        (700, 900, TouchPhase::Down),
        (760, 930, TouchPhase::Move),
        (800, 950, TouchPhase::Up),
    ] {
        app.handle_event(
            InputEvent::Touch { x, y, phase },
            &db,
            &mut display,
            &mut sys,
        )
        .unwrap();
    }
    assert_eq!(
        app.active_note_strokes.len(),
        1,
        "stray palm contact right after stylus input must be ignored"
    );

    // 3. Undo pushes stroke to redo stack, Redo restores it to DB & canvas
    app.apply_action(Action::NotesUndo, &db, &mut display, &mut sys)
        .unwrap();
    assert_eq!(app.active_note_strokes.len(), 0);
    assert_eq!(app.notes_redo_stack.len(), 1);

    app.apply_action(Action::NotesRedo, &db, &mut display, &mut sys)
        .unwrap();
    assert_eq!(app.active_note_strokes.len(), 1);
    assert_eq!(app.notes_redo_stack.len(), 0);
    let nb_id = app.active_notebook().unwrap().id;
    assert_eq!(app.notes_db.load_strokes(nb_id, 0).unwrap().len(), 1);
}

#[test]
fn night_mode_and_horizontal_swipe_page_turns_work() {
    let (mut app, db, mut display, mut sys) = setup();
    app.render_and_flush(&mut display).unwrap();

    // Open EPUB on page 0
    app.apply_action(Action::StartReading(0), &db, &mut display, &mut sys)
        .unwrap();
    app.apply_action(Action::JumpToPage(0), &db, &mut display, &mut sys)
        .unwrap();
    app.render_and_flush(&mut display).unwrap();

    // Toggle Night Mode -> FullClear redraw and dark paper background (pixel at 0,0 is near black)
    app.apply_action(Action::ToggleNightMode, &db, &mut display, &mut sys)
        .unwrap();
    assert!(app.settings.night_mode);
    let report = app.render_and_flush(&mut display).unwrap().unwrap();
    assert_eq!(report.mode, RefreshMode::FullClear);
    assert!(
        app.canvas.pixels()[0] < 32,
        "night mode should invert white paper to black ink background"
    );

    // Horizontal swipe left -> NextPage in LTR EPUB
    app.handle_event(
        InputEvent::Touch {
            x: 900,
            y: 900,
            phase: TouchPhase::Down,
        },
        &db,
        &mut display,
        &mut sys,
    )
    .unwrap();
    app.handle_event(
        InputEvent::Touch {
            x: 650,
            y: 910,
            phase: TouchPhase::Up,
        },
        &db,
        &mut display,
        &mut sys,
    )
    .unwrap();
    assert_eq!(app.reader.as_ref().unwrap().current_page, 1);

    // Horizontal swipe right -> PrevPage back to 0
    app.handle_event(
        InputEvent::Touch {
            x: 500,
            y: 900,
            phase: TouchPhase::Down,
        },
        &db,
        &mut display,
        &mut sys,
    )
    .unwrap();
    app.handle_event(
        InputEvent::Touch {
            x: 780,
            y: 915,
            phase: TouchPhase::Up,
        },
        &db,
        &mut display,
        &mut sys,
    )
    .unwrap();
    assert_eq!(app.reader.as_ref().unwrap().current_page, 0);
}

#[test]
fn book_detail_mark_finished_and_reset_progress_persist() {
    let (mut app, db, mut display, mut sys) = setup();
    app.render_and_flush(&mut display).unwrap();

    app.apply_action(Action::OpenBook(0), &db, &mut display, &mut sys)
        .unwrap();
    assert_eq!(app.overlay, Overlay::BookDetail(0));

    // Mark Finished -> progress = 1.0
    app.apply_action(Action::BookMarkFinished(0), &db, &mut display, &mut sys)
        .unwrap();
    assert!((app.books[0].progress - 1.0).abs() < 0.001);

    // Reset Progress -> progress = 0.0, current_page = 0
    app.apply_action(Action::BookResetProgress(0), &db, &mut display, &mut sys)
        .unwrap();
    assert_eq!(app.books[0].progress, 0.0);
    assert_eq!(app.books[0].current_page, 0);
}

#[test]
fn empty_library_out_of_bounds_actions_and_corrupt_epub_never_panic() {
    let mut display = SimDisplay::default();
    let input = SimInput::default();
    let mut sys = SimSystem::default();
    let db = LibraryDb::open_in_memory().unwrap(); // 0 books!

    let mut app = EidolonApp::new(
        display.device_info(),
        sys.status(),
        input.probe_summary(),
        &db,
    )
    .unwrap();
    assert_eq!(app.books.len(), 0);
    assert_eq!(app.total_pages(), 1);
    app.render_and_flush(&mut display).unwrap();

    // Out-of-bounds book actions, pagination, and sleep on empty library must all be safe.
    app.apply_action(Action::OpenBook(0), &db, &mut display, &mut sys)
        .unwrap();
    app.apply_action(Action::StartReading(0), &db, &mut display, &mut sys)
        .unwrap();
    app.apply_action(Action::BookMarkFinished(99), &db, &mut display, &mut sys)
        .unwrap();
    app.apply_action(Action::NextPage, &db, &mut display, &mut sys)
        .unwrap();
    app.apply_action(Action::PrevPage, &db, &mut display, &mut sys)
        .unwrap();
    app.apply_action(Action::Sleep, &db, &mut display, &mut sys)
        .unwrap();
    assert_eq!(app.screen, Screen::Sleep);
    app.wake_from_sleep(&mut sys);
    app.render_and_flush(&mut display).unwrap();

    // Corrupt/truncated EPUB file on disk should fall back cleanly rather than panicking.
    let bad_epub = std::env::temp_dir().join(format!("eidolon_corrupt_{}.epub", std::process::id()));
    std::fs::write(&bad_epub, b"not a valid zip file at all").unwrap();
    db.upsert_book(&eidolon_library::BookRecord {
        id: 0,
        path: bad_epub.clone(),
        title: "Corrupt Book".to_string(),
        author: "Unknown".to_string(),
        format: eidolon_library::BookFormat::Epub,
        shelf: "books".to_string(),
        series: None,
        series_index: None,
        file_size: 27,
        mtime: 0,
        progress: 0.0,
        current_page: 0,
        total_pages: 0,
        last_opened: 0,
        thumb_path: None,
    })
    .unwrap();
    app.reload_books(&db).unwrap();
    app.apply_action(Action::StartReading(0), &db, &mut display, &mut sys)
        .unwrap();
    app.render_and_flush(&mut display).unwrap();
    assert_eq!(app.screen, Screen::Reader);
    // Out-of-bounds page jump clamps safely to last valid page.
    app.apply_action(Action::JumpToPage(99_999), &db, &mut display, &mut sys)
        .unwrap();
    assert!(app.reader.as_ref().unwrap().current_page < app.reader.as_ref().unwrap().total_pages());
    let _ = std::fs::remove_file(&bad_epub);
}

#[test]
fn series_stacking_volume_drilldown_next_volume_and_sleep_styles_work() {
    use eidolon_library::{BookFormat, BookRecord};
    use eidolon_ui::{LibraryEntry, SleepStyle};

    let db = LibraryDb::open_in_memory().unwrap();
    for v in 1..=3 {
        db.upsert_book(&BookRecord {
            id: 0,
            path: std::path::PathBuf::from(format!("/mnt/onboard/One Piece/vol_{v:03}.kepub.epub")),
            title: format!("One Piece, Vol. {v:03}: Arc {v}"),
            author: "Eiichiro Oda".to_string(),
            format: BookFormat::Epub,
            shelf: "manga".to_string(),
            series: Some("One Piece".to_string()),
            series_index: Some(v as f32),
            file_size: 80_000_000,
            mtime: 100 + v as i64,
            progress: if v == 1 { 0.45 } else { 0.0 },
            current_page: if v == 1 { 90 } else { 0 },
            total_pages: 200,
            last_opened: if v == 1 { 500 } else { 0 },
            thumb_path: None,
        })
        .unwrap();
    }
    // Single-volume standalone manga stays unstacked
    db.upsert_book(&BookRecord {
        id: 0,
        path: std::path::PathBuf::from("/mnt/onboard/Made in Abyss.kepub.epub"),
        title: "Made in Abyss".to_string(),
        author: "Akihito Tsukushi".to_string(),
        format: BookFormat::Epub,
        shelf: "manga".to_string(),
        series: None,
        series_index: None,
        file_size: 50_000_000,
        mtime: 99,
        progress: 0.0,
        current_page: 0,
        total_pages: 0,
        last_opened: 0,
        thumb_path: None,
    })
    .unwrap();

    let mut display = SimDisplay::default();
    let mut sys = SimSystem::default();
    let mut app = EidolonApp::new(display.device_info(), sys.status(), vec![], &db).unwrap();

    // Manga shelf collapses all 3 One Piece volumes into a single SeriesStack + 1 standalone item
    app.apply_action(Action::SelectShelf(ShelfKind::Manga), &db, &mut display, &mut sys)
        .unwrap();
    assert_eq!(app.entries.len(), 2);
    let has_stack = app.entries.iter().any(|e| {
        matches!(e, LibraryEntry::Series(s) if s.name == "One Piece" && s.volume_count == 3)
    });
    assert!(has_stack, "expected One Piece stacked into 1 series card");
    app.render_and_flush(&mut display).unwrap();

    // Drilling into the One Piece stack lists all 3 volumes in natural volume order (1, 2, 3)
    app.apply_action(Action::OpenSeries("One Piece".to_string()), &db, &mut display, &mut sys)
        .unwrap();
    assert_eq!(app.filter.series.as_deref(), Some("One Piece"));
    assert_eq!(app.entries.len(), 3);
    assert_eq!(app.books[0].series_index, Some(1.0));
    assert_eq!(app.books[1].series_index, Some(2.0));
    assert_eq!(app.books[2].series_index, Some(3.0));
    app.render_and_flush(&mut display).unwrap();

    // Opening Vol. 1 populates next_volume_book = Vol. 2, and OpenNextVolume advances cleanly!
    app.apply_action(Action::StartReading(0), &db, &mut display, &mut sys)
        .unwrap();
    assert_eq!(
        app.next_volume_book.as_ref().and_then(|b| b.series_index),
        Some(2.0)
    );
    app.apply_action(Action::OpenNextVolume, &db, &mut display, &mut sys)
        .unwrap();
    assert_eq!(
        app.next_volume_book.as_ref().and_then(|b| b.series_index),
        Some(3.0)
    );

    // Cycle all 3 sleep styles and verify each renders cleanly without panicking
    app.apply_action(Action::CloseReader, &db, &mut display, &mut sys)
        .unwrap();
    for expected in [SleepStyle::FullCover, SleepStyle::Minimal, SleepStyle::FramedCover] {
        app.apply_action(Action::CycleSleepStyle, &db, &mut display, &mut sys)
            .unwrap();
        assert_eq!(app.settings.sleep_style, expected);
        app.apply_action(Action::Sleep, &db, &mut display, &mut sys)
            .unwrap();
        app.render_and_flush(&mut display).unwrap();
        app.wake_from_sleep(&mut sys);
        app.render_and_flush(&mut display).unwrap();
    }

    // Back / CloseSeries exits back to the stacked Manga shelf
    app.apply_action(Action::CloseSeries, &db, &mut display, &mut sys)
        .unwrap();
    assert!(app.filter.series.is_none());
    assert_eq!(app.entries.len(), 2);
}

#[test]
fn home_page_heatmap_streaks_and_anti_flick_filter_work() {
    let db = LibraryDb::open_in_memory().unwrap();
    db.seed_demo_books().unwrap();
    let mut display = SimDisplay::default();
    let mut sys = SimSystem::default();
    let mut app = EidolonApp::new(display.device_info(), sys.status(), vec![], &db).unwrap();

    // 1. Launches directly on Home with populated desk + summary + 6M heatmap default
    assert_eq!(app.screen, Screen::Home);
    assert!(!app.home_recent.is_empty());
    assert_eq!(app.library_summary.books_count, 6);
    assert_eq!(app.library_summary.manga_count, 6);
    assert!(!app.heatmap_full_year);
    app.render_and_flush(&mut display).unwrap();

    // Toggle 6M <-> 1Y cleanly
    app.apply_action(Action::ToggleHeatmapRange, &db, &mut display, &mut sys)
        .unwrap();
    assert!(app.heatmap_full_year);
    app.render_and_flush(&mut display).unwrap();

    // 2. Anti-flick test: opening a prose book and rapidly flicking 5 pages (< 8s) logs 0!
    let first_id = app.home_recent[0].id;
    app.apply_action(Action::StartReadingById(first_id), &db, &mut display, &mut sys)
        .unwrap();
    app.apply_action(Action::JumpToPage(0), &db, &mut display, &mut sys)
        .unwrap();
    for _ in 0..5 {
        app.simulate_page_dwell_secs(2); // rapid flick
        app.apply_action(Action::NextPage, &db, &mut display, &mut sys)
            .unwrap();
    }
    assert_eq!(app.reading_stats.today_pages, 0);

    // 3. Glancing at 2 pages (15s each = 30s < 60s) and closing still logs 0!
    app.simulate_page_dwell_secs(15);
    app.apply_action(Action::NextPage, &db, &mut display, &mut sys)
        .unwrap();
    app.simulate_page_dwell_secs(15);
    app.apply_action(Action::NextPage, &db, &mut display, &mut sys)
        .unwrap();
    app.apply_action(Action::CloseReader, &db, &mut display, &mut sys)
        .unwrap();
    // Returning from Reader goes back to Home where we opened it
    assert_eq!(app.screen, Screen::Home);
    assert_eq!(app.reading_stats.today_pages, 0);
    assert_eq!(app.reading_heatmap.current_streak, 0);

    // 4. Genuine prose session: 2 pages × 35s = 70s (>= 60s sit-down threshold) commits both!
    app.apply_action(Action::StartReadingById(first_id), &db, &mut display, &mut sys)
        .unwrap();
    app.apply_action(Action::JumpToPage(0), &db, &mut display, &mut sys)
        .unwrap();
    for _ in 0..2 {
        app.simulate_page_dwell_secs(35);
        app.apply_action(Action::NextPage, &db, &mut display, &mut sys)
            .unwrap();
    }
    assert_eq!(app.reading_stats.today_pages, 2);
    assert_eq!(app.reading_stats.today_secs, 70);

    // Flipping back & re-flipping an already-counted page NEVER double-counts!
    app.simulate_page_dwell_secs(25);
    app.apply_action(Action::PrevPage, &db, &mut display, &mut sys)
        .unwrap();
    app.simulate_page_dwell_secs(25);
    app.apply_action(Action::NextPage, &db, &mut display, &mut sys)
        .unwrap();
    assert_eq!(app.reading_stats.today_pages, 2);

    // Dwelling on the final page before closing also credits that final page!
    app.simulate_page_dwell_secs(30);
    app.apply_action(Action::CloseReader, &db, &mut display, &mut sys)
        .unwrap();
    assert_eq!(app.screen, Screen::Home);
    assert_eq!(app.reading_heatmap.current_streak, 1);
    assert_eq!(app.reading_heatmap.active_days, 1);
    assert_eq!(app.reading_heatmap.total_pages, 3);
    assert_eq!(app.reading_heatmap.total_secs, 100);
    app.render_and_flush(&mut display).unwrap();

    // 5. Manga 3-page threshold test (min dwell 3s, 3 pages commits even if < 60s)
    let manga_id = app
        .home_recent
        .iter()
        .find(|b| b.shelf == "manga")
        .unwrap()
        .id;
    app.apply_action(Action::StartReadingById(manga_id), &db, &mut display, &mut sys)
        .unwrap();
    app.apply_action(Action::JumpToPage(0), &db, &mut display, &mut sys)
        .unwrap();
    app.simulate_page_dwell_secs(1); // < 3s flick -> ignored
    app.apply_action(Action::NextPage, &db, &mut display, &mut sys)
        .unwrap();
    assert_eq!(app.reading_stats.today_pages, 3);
    for _ in 0..3 {
        app.simulate_page_dwell_secs(5);
        app.apply_action(Action::NextPage, &db, &mut display, &mut sys)
            .unwrap();
    }
    assert_eq!(app.reading_stats.today_pages, 6);
    app.apply_action(Action::CloseReader, &db, &mut display, &mut sys)
        .unwrap();
    assert_eq!(app.reading_heatmap.total_pages, 6);
}
