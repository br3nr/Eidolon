#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod wifi_server;

use std::env;
use std::path::PathBuf;
#[cfg(target_os = "linux")]
use std::sync::mpsc;
#[cfg(target_os = "linux")]
use std::time::{Duration, Instant};

use anyhow::Result;
use eidolon_hal::{
    Display, InputEvent, InputSource, RefreshMode, StylusEvent, SystemControl, TouchPhase,
};
use eidolon_library::{scan_directory, LibraryDb};
use eidolon_sim::{SimDisplay, SimInput, SimSystem};
#[cfg(target_os = "linux")]
use eidolon_ui::AppSignal;
use eidolon_ui::{Action, EidolonApp, Screen};

fn main() -> Result<()> {
    let args: Vec<String> = env::args().collect();

    if let Some(pos) = args.iter().position(|a| a == "--sim-snapshots") {
        let out_dir = args
            .get(pos + 1)
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("out/snapshots"));
        let lib_dir = args
            .iter()
            .position(|a| a == "--library")
            .and_then(|i| args.get(i + 1))
            .map(PathBuf::from);
        return run_sim_snapshots(out_dir, lib_dir);
    }

    #[cfg(target_os = "linux")]
    {
        let exit_code = run_kobo(&args)?;
        if exit_code != 0 {
            std::process::exit(exit_code);
        }
        return Ok(());
    }

    #[cfg(not(target_os = "linux"))]
    {
        eprintln!(
            "Eidolon on macOS runs via simulator. Generating visual snapshots to out/snapshots ..."
        );
        run_sim_snapshots(PathBuf::from("out/snapshots"), None)
    }
}

#[cfg(target_os = "linux")]
fn run_kobo(args: &[String]) -> Result<i32> {
    use eidolon_kobo::{KoboDisplay, KoboInput, KoboSystem};

    let t_boot = Instant::now();
    eprintln!("[eidolon] starting native Kobo Sage runtime...");

    let data_dir = PathBuf::from("/mnt/onboard/.adds/eidolon");
    let db_path = data_dir.join("library.db");
    let thumb_dir = data_dir.join("thumbs");
    let books_root = PathBuf::from("/mnt/onboard");

    let mut display = KoboDisplay::open()?;
    let info = display.device_info();
    eprintln!(
        "[eidolon] display ready in {:.1} ms: {} ({}x{} @ {} DPI, backend={})",
        t_boot.elapsed().as_secs_f64() * 1000.0,
        info.model,
        info.width,
        info.height,
        info.dpi,
        info.backend
    );

    let mut input = KoboInput::discover(info.width, info.height)?;
    for line in input.probe_summary() {
        eprintln!("[eidolon] input: {line}");
    }
    let mut sys = KoboSystem::new();

    let db = LibraryDb::open(&db_path)?;
    if args.iter().any(|a| a == "--demo") {
        db.seed_demo_books()?;
    }

    // Paint the UI IMMEDIATELY from cached SQLite records before scanning onboard storage.
    let mut app = EidolonApp::new(info, sys.status(), input.probe_summary(), &db)?;
    app.attach_settings(data_dir.join("settings.json"));
    let loaded_fonts = app.load_user_fonts(&books_root.join("fonts"));
    if loaded_fonts > 0 {
        eprintln!("[eidolon] loaded {loaded_fonts} custom user font(s) from /mnt/onboard/fonts/");
    }
    let downloads_dir = books_root.join("Downloads/Eidolon");
    let notes_export_dir = books_root.join("EidolonNotes");
    let addons_path = data_dir.join("addons.json");

    let _ = app.attach_notes_storage(&data_dir.join("notes.db"), notes_export_dir.clone());
    let _ = app.attach_addons_storage(&addons_path, downloads_dir.clone(), thumb_dir.clone());
    app.scanning = true;
    if let Some(report) = app.render_and_flush(&mut display)? {
        eprintln!(
            "[eidolon] first frame flushed in {:.1} ms (blit {:.1} ms, mode={})",
            t_boot.elapsed().as_secs_f64() * 1000.0,
            report.duration.as_secs_f64() * 1000.0,
            report.mode.label()
        );
    }

    // Run incremental book & thumbnail scan on a background thread so UI stays interactive.
    let (scan_tx, scan_rx) = mpsc::channel();
    {
        let db_path_bg = db_path.clone();
        let thumb_dir_bg = thumb_dir.clone();
        let books_root_bg = books_root.clone();
        std::thread::spawn(move || {
            let t_scan = Instant::now();
            let res = LibraryDb::open(&db_path_bg)
                .and_then(|bg_db| scan_directory(&books_root_bg, &thumb_dir_bg, &bg_db));
            match &res {
                Ok(stats) => eprintln!(
                    "[eidolon] background scan finished in {:.2} s: indexed={}, skipped={}, pruned={}, failed={}",
                    t_scan.elapsed().as_secs_f64(),
                    stats.indexed,
                    stats.skipped_unchanged,
                    stats.pruned,
                    stats.failed
                ),
                Err(err) => eprintln!("[eidolon] background scan error: {err:#}"),
            }
            let changed = res
                .as_ref()
                .map(|s| s.indexed > 0 || s.pruned > 0)
                .unwrap_or(false);
            let _ = scan_tx.send(changed);
        });
    }

    let (wifi_tx, wifi_rx) = mpsc::channel();
    let mut wifi_srv: Option<wifi_server::WifiServerHandle> = None;

    let mut last_activity = Instant::now();
    loop {
        if let Ok(changed) = scan_rx.try_recv() {
            app.scanning = false;
            let _ = app.reload_books(&db);
            let mode = if changed {
                RefreshMode::FullClear
            } else {
                RefreshMode::PartialGray
            };
            app.force_redraw(mode);
            let _ = app.render_and_flush(&mut display);
        }

        if app.poll_background_tasks(&db) {
            last_activity = Instant::now();
            let _ = app.render_and_flush(&mut display);
        }

        while let Ok(wev) = wifi_rx.try_recv() {
            last_activity = Instant::now();
            match wev {
                wifi_server::WifiServerEvent::BookUploaded(path) => {
                    eprintln!("[eidolon] wireless book received: {}", path.display());
                    let _ = scan_directory(&downloads_dir, &thumb_dir, &db);
                    let _ = app.reload_books(&db);
                    app.force_redraw(RefreshMode::PartialGray);
                    let _ = app.render_and_flush(&mut display);
                }
                wifi_server::WifiServerEvent::AddonsUpdated => {
                    eprintln!("[eidolon] addons.json updated via Wi-Fi Drop");
                    let _ = app.attach_addons_storage(
                        &addons_path,
                        downloads_dir.clone(),
                        thumb_dir.clone(),
                    );
                    app.force_redraw(RefreshMode::PartialGray);
                    let _ = app.render_and_flush(&mut display);
                }
                wifi_server::WifiServerEvent::ApplyOtaUpdate => {
                    eprintln!("[eidolon] wireless OTA update staged — exiting with code 43.");
                    if let Some(srv) = wifi_srv.take() {
                        srv.stop();
                    }
                    return Ok(43);
                }
            }
        }

        // Fire deferred kernel suspend if the 1.2s post-lock grace window has already elapsed.
        if app.poll_pending_sleep(&mut display, &mut sys)? {
            last_activity = Instant::now();
            continue;
        }

        // Keep CPU asleep in kernel `poll(2)` when idle so Cortex-A7 cores drop into
        // low-power WFI; `poll(2)` still wakes in <0.1 ms on any touch, stylus, or button.
        // During the 1.2s post-lock grace window, cap `poll(2)` to the remaining grace
        // delay so a swift unlock cancels suspend immediately while real sleep fires on time.
        let poll_wait = if let Some(rem) = app.pending_suspend_delay() {
            rem.max(Duration::from_millis(20))
        } else if app.is_drawing_active() {
            Duration::from_millis(25)
        } else if app.downloading_title.is_some() || wifi_srv.is_some() {
            Duration::from_millis(400)
        } else if app.screen == Screen::Sleep {
            Duration::from_secs(30)
        } else {
            Duration::from_millis(2500)
        };
        if let Some(ev) = input.poll_event(poll_wait)? {
            last_activity = Instant::now();
            let sig = match app.handle_event(ev, &db, &mut display, &mut sys) {
                Ok(s) => s,
                Err(err) => {
                    eprintln!("[eidolon] recoverable input/action error: {err:#}");
                    app.force_redraw(RefreshMode::PartialGray);
                    AppSignal::Continue
                }
            };
            match sig {
                AppSignal::ExitToNickel => {
                    eprintln!("[eidolon] ExitToNickel requested, shutting down cleanly.");
                    if let Some(srv) = wifi_srv.take() {
                        srv.stop();
                    }
                    return Ok(0);
                }
                AppSignal::EnterUsbMode => {
                    eprintln!("[eidolon] USB Mass Storage requested, exiting with code 42.");
                    if let Some(srv) = wifi_srv.take() {
                        srv.stop();
                    }
                    return Ok(42);
                }
                AppSignal::ToggleWifiServer => {
                    if app.wifi_server_active {
                        if wifi_srv.is_none() {
                            let pin = wifi_server::generate_session_pin();
                            let cfg = wifi_server::WifiServerConfig {
                                bind_addr: "0.0.0.0:8080".to_string(),
                                pin: pin.clone(),
                                data_dir: data_dir.clone(),
                                downloads_dir: downloads_dir.clone(),
                                notes_dir: notes_export_dir.clone(),
                                addons_path: addons_path.clone(),
                            };
                            match wifi_server::WifiServerHandle::start(cfg, wifi_tx.clone()) {
                                Ok(srv) => {
                                    let ip_str = sys
                                        .local_ip()
                                        .map(|ip| format!("http://{ip}:{}", srv.port))
                                        .unwrap_or_else(|| "Connecting Wi-Fi…".to_string());
                                    app.wifi_server_info = Some(format!("{ip_str} · PIN {}", srv.pin));
                                    wifi_srv = Some(srv);
                                }
                                Err(err) => {
                                    eprintln!("[eidolon] Wi-Fi server error: {err:#}");
                                    app.wifi_server_active = false;
                                    app.wifi_server_info = Some("Wi-Fi server failed to bind".to_string());
                                }
                            }
                        }
                    } else if let Some(srv) = wifi_srv.take() {
                        srv.stop();
                        app.wifi_server_info = None;
                    }
                    app.force_redraw(RefreshMode::PartialGray);
                }
                AppSignal::Continue => {}
            }
            // If user turned Wi-Fi off directly while server was running, stop server cleanly.
            if !app.wifi_server_active && wifi_srv.is_some() {
                if let Some(srv) = wifi_srv.take() {
                    srv.stop();
                }
            }
            app.render_and_flush(&mut display)?;
        } else {
            // Fire deferred kernel deep suspend once the 1.2s post-lock grace window expires.
            if app.poll_pending_sleep(&mut display, &mut sys)? {
                last_activity = Instant::now();
                continue;
            }
            // Flush any coalesced tail ink if finger/stylus paused mid-stroke.
            if app.is_drawing_active() {
                app.render_and_flush(&mut display)?;
            } else if app.poll_usb_change(&sys) {
                last_activity = Instant::now();
                app.render_and_flush(&mut display)?;
            }
            // Update displayed LAN IP once DHCP finishes after enabling Wi-Fi Drop.
            if let Some(ref srv) = wifi_srv {
                if let Some(ip) = sys.local_ip() {
                    let expected = format!("http://{ip}:{} · PIN {}", srv.port, srv.pin);
                    if app.wifi_server_info.as_deref() != Some(expected.as_str()) {
                        app.wifi_server_info = Some(expected);
                        app.force_redraw(RefreshMode::PartialGray);
                        let _ = app.render_and_flush(&mut display);
                    }
                }
            }
            // Battery hygiene: auto-disable idle Wi-Fi after 5 minutes when not browsing Catalogs, downloading, or running Wi-Fi Drop.
            if app.system_status.wifi_enabled
                && wifi_srv.is_none()
                && app.downloading_title.is_none()
                && app.screen != Screen::Addons
                && last_activity.elapsed() >= Duration::from_secs(5 * 60)
            {
                eprintln!("[eidolon] Wi-Fi auto-sleep triggered after 5 min idle");
                let _ = sys.set_wifi(false);
                app.system_status = sys.status();
            }
            if app.settings.auto_sleep_mins > 0
                && wifi_srv.is_none()
                && app.downloading_title.is_none()
                && app.screen != Screen::Sleep
                && last_activity.elapsed()
                    >= Duration::from_secs(u64::from(app.settings.auto_sleep_mins) * 60)
            {
                eprintln!(
                    "[eidolon] auto-sleep triggered after {} min idle",
                    app.settings.auto_sleep_mins
                );
                let _ = app.enter_sleep(&mut display, &mut sys);
                last_activity = Instant::now();
            }
        }
    }
}

fn run_sim_snapshots(out_dir: PathBuf, lib_dir: Option<PathBuf>) -> Result<()> {
    let mut display = SimDisplay::default();
    let input = SimInput::default();
    let mut sys = SimSystem::default();

    let db = LibraryDb::open_in_memory()?;
    if let Some(ref root) = lib_dir {
        let thumb_dir = out_dir.join("thumbs");
        let stats = scan_directory(root, &thumb_dir, &db)?;
        println!(
            "Scanned {}: indexed={}, skipped={}, failed={}",
            root.display(),
            stats.indexed,
            stats.skipped_unchanged,
            stats.failed
        );
    }
    if db.count()? == 0 {
        db.seed_demo_books()?;
    }

    // Seed realistic 6-month reading activity so the Home GitHub-style heatmap showcases
    // all 5 grayscale ink levels, streaks, and month headers in the simulator snapshots.
    if let Ok(books) = db.list(&eidolon_library::LibraryFilter::default()) {
        if let Some(first_book) = books.first() {
            let today = eidolon_library::current_day_key();
            for offset in 0..175i64 {
                // Deterministic organic reading pattern with a lively 11-day active streak
                let mins: u64 = if offset <= 10 {
                    match offset % 4 {
                        0 => 42,
                        1 => 18,
                        2 => 68,
                        _ => 26,
                    }
                } else {
                    let h = ((offset * 37 + 13) % 19) as u64;
                    if h < 6 {
                        0
                    } else if h < 10 {
                        10
                    } else if h < 14 {
                        24
                    } else if h < 17 {
                        44
                    } else {
                        75
                    }
                };
                if mins > 0 {
                    let pages = ((mins * 3) / 2).max(4) as u32;
                    let _ = db.record_reading_day_totals(first_book.id, today - offset, pages, mins * 60);
                }
            }
        }
    }

    let mut app = EidolonApp::new(
        display.device_info(),
        sys.status(),
        input.probe_summary(),
        &db,
    )?;

    // 0. Editorial Home Page (6-Month & 1-Year Verified Reading Heatmap)
    app.render_and_flush(&mut display)?;
    display.save_png(&out_dir.join("00_home_6m.png"))?;
    app.apply_action(Action::ToggleHeatmapRange, &db, &mut display, &mut sys)?;
    app.render_and_flush(&mut display)?;
    display.save_png(&out_dir.join("00b_home_1y.png"))?;

    // 1. Library Grid View
    app.apply_action(Action::SwitchScreen(Screen::Library), &db, &mut display, &mut sys)?;
    app.render_and_flush(&mut display)?;
    display.save_png(&out_dir.join("01_library_grid.png"))?;

    // 2. Library List View
    app.apply_action(Action::ToggleViewMode, &db, &mut display, &mut sys)?;
    app.render_and_flush(&mut display)?;
    display.save_png(&out_dir.join("02_library_list.png"))?;

    // Back to Grid + open Quick Controls Drawer
    app.apply_action(Action::ToggleViewMode, &db, &mut display, &mut sys)?;
    app.apply_action(Action::ToggleQuickDrawer, &db, &mut display, &mut sys)?;
    app.render_and_flush(&mut display)?;
    display.save_png(&out_dir.join("03_quick_drawer.png"))?;

    // 4. Book Detail Modal
    app.apply_action(Action::CloseOverlay, &db, &mut display, &mut sys)?;
    app.apply_action(Action::OpenBook(0), &db, &mut display, &mut sys)?;
    app.render_and_flush(&mut display)?;
    display.save_png(&out_dir.join("04_book_detail.png"))?;

    // 5. Search Keyboard Overlay
    app.apply_action(Action::CloseOverlay, &db, &mut display, &mut sys)?;
    app.apply_action(Action::OpenSearch, &db, &mut display, &mut sys)?;
    for ch in ['d', 'u', 'n'] {
        app.apply_action(Action::SearchKey(ch), &db, &mut display, &mut sys)?;
    }
    app.render_and_flush(&mut display)?;
    display.save_png(&out_dir.join("05_search_keyboard.png"))?;
    app.apply_action(Action::SearchClear, &db, &mut display, &mut sys)?;
    app.apply_action(Action::CloseOverlay, &db, &mut display, &mut sys)?;

    // 6. Hardware Probe & Refresh Speed Benchmark + simulated MPP Stylus stroke
    app.apply_action(Action::SwitchScreen(Screen::Bench), &db, &mut display, &mut sys)?;
    app.render_and_flush(&mut display)?;
    app.apply_action(
        Action::BenchRefresh(RefreshMode::FastA2),
        &db,
        &mut display,
        &mut sys,
    )?;
    let stroke_pts = [
        (160, 1480, TouchPhase::Down),
        (320, 1390, TouchPhase::Move),
        (520, 1520, TouchPhase::Move),
        (760, 1410, TouchPhase::Move),
        (1040, 1560, TouchPhase::Move),
        (1220, 1440, TouchPhase::Up),
    ];
    for (x, y, phase) in stroke_pts {
        app.handle_event(
            InputEvent::Stylus(StylusEvent {
                x,
                y,
                pressure: 2400,
                side_button: false,
                eraser: false,
                phase,
            }),
            &db,
            &mut display,
            &mut sys,
        )?;
    }
    display.save_png(&out_dir.join("06_hardware_bench.png"))?;

    // 7. Notes Studio (Cornell template + live stylus strokes + vector persistence)
    app.apply_action(Action::SwitchScreen(Screen::Notes), &db, &mut display, &mut sys)?;
    app.render_and_flush(&mut display)?;
    let note_pts = [
        (460, 560, TouchPhase::Down),
        (600, 520, TouchPhase::Move),
        (760, 580, TouchPhase::Move),
        (960, 530, TouchPhase::Move),
        (1140, 570, TouchPhase::Up),
    ];
    for (x, y, phase) in note_pts {
        app.handle_event(
            InputEvent::Stylus(StylusEvent {
                x,
                y,
                pressure: 2600,
                side_button: false,
                eraser: false,
                phase,
            }),
            &db,
            &mut display,
            &mut sys,
        )?;
    }
    app.render_and_flush(&mut display)?;
    display.save_png(&out_dir.join("07_notes_preview.png"))?;

    // 7b. Notes Studio Day-Log Almanac Template
    app.apply_action(Action::NotesCycleTemplate, &db, &mut display, &mut sys)?;
    app.render_and_flush(&mut display)?;
    display.save_png(&out_dir.join("07b_notes_daylog.png"))?;

    // 8. Addons Providers & Demo Catalog Browser
    app.apply_action(Action::SwitchScreen(Screen::Addons), &db, &mut display, &mut sys)?;
    app.render_and_flush(&mut display)?;
    display.save_png(&out_dir.join("08_addons_providers.png"))?;
    app.apply_action(Action::AddonsLoadDemoCatalog, &db, &mut display, &mut sys)?;
    app.render_and_flush(&mut display)?;
    display.save_png(&out_dir.join("08b_addons_catalog.png"))?;

    // 9. EPUB Reader (Page 1, distraction-free)
    app.apply_action(Action::SwitchScreen(Screen::Library), &db, &mut display, &mut sys)?;
    app.apply_action(Action::StartReading(0), &db, &mut display, &mut sys)?;
    app.apply_action(Action::JumpToPage(0), &db, &mut display, &mut sys)?;
    app.render_and_flush(&mut display)?;
    display.save_png(&out_dir.join("09_reader_epub.png"))?;

    // 10. EPUB Reader with Paper & Ink HUD overlay + Bookmark + inline stylus margin note
    app.apply_action(Action::NextPage, &db, &mut display, &mut sys)?;
    app.apply_action(Action::ToggleBookmark, &db, &mut display, &mut sys)?;
    app.render_and_flush(&mut display)?;
    // Draw a subtle inline stylus margin bracket right on the book page
    for (x, y, phase) in [
        (68, 310, TouchPhase::Down),
        (56, 360, TouchPhase::Move),
        (56, 470, TouchPhase::Move),
        (68, 520, TouchPhase::Up),
    ] {
        app.handle_event(
            InputEvent::Stylus(StylusEvent {
                x,
                y,
                pressure: 2100,
                side_button: false,
                eraser: false,
                phase,
            }),
            &db,
            &mut display,
            &mut sys,
        )?;
    }
    app.apply_action(Action::ToggleReaderHud, &db, &mut display, &mut sys)?;
    app.render_and_flush(&mut display)?;
    display.save_png(&out_dir.join("10_reader_hud.png"))?;

    // 11. Reader Contents & Bookmarks Drawer
    app.apply_action(Action::OpenReaderToc, &db, &mut display, &mut sys)?;
    app.render_and_flush(&mut display)?;
    display.save_png(&out_dir.join("11_reader_toc.png"))?;

    // 12. KCC Manga Reader + Manga HUD
    app.apply_action(Action::CloseReader, &db, &mut display, &mut sys)?;
    app.apply_action(Action::StartReading(1), &db, &mut display, &mut sys)?;
    app.apply_action(Action::JumpToPage(0), &db, &mut display, &mut sys)?;
    app.apply_action(Action::ToggleReaderHud, &db, &mut display, &mut sys)?;
    app.render_and_flush(&mut display)?;
    display.save_png(&out_dir.join("12_reader_manga_kcc.png"))?;

    // 13. Book-Cover Sleep Screen (Phase 5)
    app.apply_action(Action::CloseReader, &db, &mut display, &mut sys)?;
    app.apply_action(Action::Sleep, &db, &mut display, &mut sys)?;
    display.save_png(&out_dir.join("13_sleep_screen.png"))?;

    // 14. USB Computer Detected Prompt
    app.handle_event(
        InputEvent::ButtonDown(eidolon_hal::Button::Power),
        &db,
        &mut display,
        &mut sys,
    )?;
    app.render_and_flush(&mut display)?;
    sys.set_usb_connected(true);
    app.poll_usb_change(&sys);
    app.render_and_flush(&mut display)?;
    display.save_png(&out_dir.join("14_usb_prompt.png"))?;

    // 15. Manga Series Stacking (Grid) & 16. Series Drill-Down
    app.apply_action(Action::CloseOverlay, &db, &mut display, &mut sys)?;
    for vol in 1..=3 {
        db.upsert_book(&eidolon_library::BookRecord {
            id: 0,
            path: std::path::PathBuf::from(format!("/demo/one_piece_v{vol:03}.kepub.epub")),
            title: format!("One Piece, Vol. {vol:03}"),
            author: "Eiichiro Oda".to_string(),
            format: eidolon_library::BookFormat::Epub,
            shelf: "manga".to_string(),
            series: Some("One Piece".to_string()),
            series_index: Some(vol as f32),
            file_size: 42_000_000,
            mtime: 100 + vol,
            progress: if vol == 1 { 0.45 } else { 0.0 },
            current_page: if vol == 1 { 90 } else { 0 },
            total_pages: 200,
            last_opened: if vol == 1 { 1_900_000_000 } else { 0 },
            thumb_path: None,
        })?;
    }
    app.apply_action(
        Action::SelectShelf(eidolon_library::ShelfKind::Manga),
        &db,
        &mut display,
        &mut sys,
    )?;
    app.render_and_flush(&mut display)?;
    display.save_png(&out_dir.join("15_series_stack.png"))?;

    app.apply_action(
        Action::OpenSeries("One Piece".to_string()),
        &db,
        &mut display,
        &mut sys,
    )?;
    app.render_and_flush(&mut display)?;
    display.save_png(&out_dir.join("16_series_drilldown.png"))?;

    // 17. Minimal Typography Sleep Screen
    app.apply_action(Action::CycleSleepStyle, &db, &mut display, &mut sys)?;
    app.apply_action(Action::CycleSleepStyle, &db, &mut display, &mut sys)?;
    app.apply_action(Action::Sleep, &db, &mut display, &mut sys)?;
    display.save_png(&out_dir.join("17_sleep_minimal.png"))?;

    println!(
        "Generated 17 snapshots in {} ({} total display flushes recorded).",
        out_dir.display(),
        display.history.len()
    );
    Ok(())
}
