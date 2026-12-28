//! Paper & Ink editorial stationery renderer for Eidolon (`1440×1920`, 300 PPI).
//!
//! Designed around generous paper whitespace, 1px graphite hairlines, fine
//! stationery grids, Newsreader serif titles & prose, Atkinson Hyperlegible
//! calm UI controls, and quiet tabular numerals.

use eidolon_gfx::{FontWeight, TextAlign};
use eidolon_hal::{Rect, RefreshMode};
use eidolon_library::{
    civil_from_days, weekday_from_day_key, BookFormat, BookRecord, ReadingDay, ShelfKind,
};
use eidolon_notes::{draw_template, render_stroke, PageTemplate, PenTool};
use eidolon_reader::ReaderKind;

use crate::components::{
    self as ui,
    theme::{self, NUM, SANS, SERIF},
    ButtonStyle,
};
use crate::settings::SleepStyle;
use crate::state::{
    Action, EdgeSwipeKind, EidolonApp, HitTarget, LibraryEntry, LibraryViewMode, Overlay, Screen,
};

const MARGIN_X: i32 = 56;
const HEADER_H: i32 = 108;
const FOOTER_H: i32 = 104;

pub fn render_app(app: &mut EidolonApp, mode: RefreshMode) {
    app.hits.clear();
    let w = app.canvas.width() as i32;
    let h = app.canvas.height() as i32;

    // Skip redundant 2.76 MB paper fill when Reader immediately blits a full-screen page.
    if !(app.screen == Screen::Reader && app.reader_page.is_some()) {
        app.canvas
            .fill_rect(Rect::new(0, 0, w as u32, h as u32), theme::PAPER);
    }

    match app.screen {
        Screen::Reader => draw_reader_screen(app),
        Screen::Sleep => draw_sleep_screen(app),
        Screen::UsbConnected => draw_usb_connected_screen(app),
        _ => {
            draw_folio_header(app);
            match app.screen {
                Screen::Home => draw_home(app),
                Screen::Library => draw_library(app),
                Screen::Notes => draw_notes_studio(app),
                Screen::Addons => draw_catalogs(app),
                Screen::Bench => draw_tools_screen(app),
                Screen::Reader | Screen::Sleep | Screen::UsbConnected => unreachable!(),
            }
        }
    }

    let overlay = app.overlay.clone();
    // Modal overlays clear underlying screen hit targets so taps inside or outside
    // a popup can NEVER click through to items behind it. (Search keeps the filtered
    // Library results above the keyboard clickable while shielding the keyboard rect.)
    if !matches!(overlay, Overlay::None | Overlay::Search) {
        app.hits.clear();
        let backdrop_action = if overlay == Overlay::UsbPrompt {
            Action::DismissUsbPrompt
        } else {
            Action::CloseOverlay
        };
        app.hits.push(HitTarget {
            rect: Rect::new(0, 0, w as u32, h as u32),
            action: backdrop_action,
        });
    }

    match overlay {
        Overlay::None => {}
        Overlay::QuickDrawer => draw_controls_sheet(app),
        Overlay::BookDetail(idx) => draw_book_detail(app, idx),
        Overlay::Search => draw_search_sheet(app),
        Overlay::ReaderHud => draw_reader_hud(app),
        Overlay::ReaderToc => draw_reader_toc(app),
        Overlay::NotebookPicker => draw_notebook_picker(app),
        Overlay::UsbPrompt => draw_usb_prompt(app),
    }

    app.canvas.mark_full_dirty(mode);
}

/// Calm single-row editorial folio header with quiet masthead, inline section
/// links, and hushed status/controls on the right.
fn draw_folio_header(app: &mut EidolonApp) {
    let w = app.canvas.width() as i32;

    // Quiet serif masthead — optically centered on the same y=54.5 axis as the
    // nav links, clock, battery, and Controls trigger.
    app.atlas.draw_text_ex(
        &mut app.canvas,
        "Eidolon",
        MARGIN_X,
        38,
        SERIF,
        FontWeight::Bold,
        44.0,
        theme::INK,
        TextAlign::Left,
    );

    if app.scanning {
        app.atlas.draw_text_ex(
            &mut app.canvas,
            "indexing…",
            MARGIN_X + 186,
            48,
            SERIF,
            FontWeight::Italic,
            23.0,
            theme::SLATE,
            TextAlign::Left,
        );
    }

    // Far right: battery + Controls trigger
    let ctrl_r = Rect::new(w - MARGIN_X - 134, 24, 134, 62);
    ui::nav_item(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        ctrl_r,
        "Controls",
        app.overlay == Overlay::QuickDrawer,
        25.0,
        Action::ToggleQuickDrawer,
    );

    let bat_x = ctrl_r.x - 16;
    app.canvas.draw_vline(bat_x, 38, 34, 1, theme::HAIRLINE);
    let clock = local_time_hhmm();
    let pct_str = format!(
        "{}%{}",
        app.system_status.battery_percent,
        if app.system_status.charging { "+" } else { "" }
    );
    let pct_w = app.atlas.draw_text_ex(
        &mut app.canvas,
        &pct_str,
        bat_x - 16,
        44,
        NUM,
        FontWeight::Regular,
        20.0,
        theme::SLATE,
        TextAlign::Right,
    );
    let batt_icon_x = bat_x - 16 - pct_w - 38;
    ui::battery_glyph(
        &mut app.canvas,
        batt_icon_x,
        49,
        app.system_status.battery_percent,
        app.system_status.charging,
    );

    let mut status_left = batt_icon_x - 16;
    if app.system_status.wifi_enabled || app.wifi_server_active {
        ui::wifi_glyph(&mut app.canvas, status_left - 16, 48, true);
        status_left -= 28;
    }

    let clock_w = app.atlas.draw_text_ex(
        &mut app.canvas,
        &clock,
        status_left,
        44,
        NUM,
        FontWeight::Regular,
        20.0,
        theme::SLATE,
        TextAlign::Right,
    );
    let status_edge = status_left - clock_w - 24;

    // Inline section navigation (Home · Library · Notes · Catalogs · Tools)
    let nav_items = [
        (Screen::Home, 96),
        (Screen::Library, 118),
        (Screen::Notes, 96),
        (Screen::Addons, 124),
        (Screen::Bench, 88),
    ];
    let total_nav_w: i32 = nav_items.iter().map(|(_, nw)| *nw).sum::<i32>() + 4 * 12;
    let mut nx = (status_edge - total_nav_w).max(MARGIN_X + 204);
    for (screen, nw) in nav_items {
        let r = Rect::new(nx, 24, nw as u32, 62);
        ui::nav_item(
            &mut app.canvas,
            &mut app.atlas,
            &mut app.hits,
            r,
            screen.label(),
            app.screen == screen,
            25.0,
            Action::SwitchScreen(screen),
        );
        nx += nw + 12;
    }

    ui::double_rule(
        &mut app.canvas,
        MARGIN_X,
        HEADER_H - 5,
        (w - MARGIN_X * 2) as u32,
    );
}

fn draw_library(app: &mut EidolonApp) {
    let w = app.canvas.width() as i32;
    let h = app.canvas.height() as i32;

    // Quiet shelf & view strip directly on open paper — or series breadcrumb when
    // drilled into a stacked multi-volume series (e.g. One Piece · 115 vols).
    let bar_y = HEADER_H + 16;
    let bar_h = 56u32;

    if let Some(ref series_name) = app.filter.series.clone() {
        ui::button(
            &mut app.canvas,
            &mut app.atlas,
            &mut app.hits,
            Rect::new(MARGIN_X, bar_y + 4, 134, 48),
            "‹ Back",
            ButtonStyle::Hairline,
            22.0,
            Action::CloseSeries,
        );
        let title_x = MARGIN_X + 154;
        let max_tw = (w - MARGIN_X - 460 - title_x).max(200);
        let measured_tw = app
            .atlas
            .measure_width_ex(series_name, SERIF, FontWeight::Bold, 34.0)
            .min(max_tw);
        app.atlas.draw_text_ellipsis_ex(
            &mut app.canvas,
            series_name,
            title_x,
            bar_y + 8,
            max_tw,
            SERIF,
            FontWeight::Bold,
            34.0,
            theme::INK,
        );
        let vol_lbl = format!("{} vols", app.books.len());
        app.atlas.draw_text_ex(
            &mut app.canvas,
            &vol_lbl,
            title_x + measured_tw + 18,
            bar_y + 18,
            NUM,
            FontWeight::Regular,
            20.0,
            theme::GRAPHITE,
            TextAlign::Left,
        );
    } else {
        let shelves = [
            (ShelfKind::All, 84),
            (ShelfKind::Reading, 136),
            (ShelfKind::Books, 114),
            (ShelfKind::Manga, 122),
        ];
        let mut sx = MARGIN_X;
        for (shelf, sw) in shelves {
            let r = Rect::new(sx, bar_y, sw as u32, bar_h);
            let active = app.filter.shelf.unwrap_or(ShelfKind::All) == shelf;
            ui::marker_item(
                &mut app.canvas,
                &mut app.atlas,
                &mut app.hits,
                r,
                shelf.label(),
                active,
                25.0,
                Action::SelectShelf(shelf),
            );
            sx += sw + 18;
        }
    }

    // Right quiet actions: View toggle, Sort toggle, Search
    let view_label = match app.view_mode {
        LibraryViewMode::Grid => "Index",
        LibraryViewMode::List => "Covers",
    };
    let view_r = Rect::new(w - MARGIN_X - 118, bar_y + 4, 118, 48);
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        view_r,
        view_label,
        ButtonStyle::Hairline,
        22.0,
        Action::ToggleViewMode,
    );

    let sort_label = format!("By {}", app.filter.sort.label());
    let sort_r = Rect::new(view_r.x - 14 - 154, bar_y + 4, 154, 48);
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        sort_r,
        &sort_label,
        ButtonStyle::Hairline,
        22.0,
        Action::CycleSort,
    );

    let search_label = if app.filter.query.is_empty() {
        "Search".to_string()
    } else {
        format!("“{}”", app.filter.query)
    };
    let search_r = Rect::new(sort_r.x - 14 - 156, bar_y + 4, 156, 48);
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        search_r,
        &search_label,
        if app.filter.query.is_empty() {
            ButtonStyle::Hairline
        } else {
            ButtonStyle::Ink
        },
        22.0,
        Action::OpenSearch,
    );

    let body_top = bar_y + bar_h as i32 + 22;
    let footer_y = h - FOOTER_H;

    let per_page = app.items_per_page();
    let start = app.page * per_page;
    let end = (start + per_page).min(app.entries.len());

    if app.entries.is_empty() {
        let body_h = (footer_y - body_top - 16).max(200);
        let mid_y = body_top + body_h / 3;
        app.atlas.draw_text_ex(
            &mut app.canvas,
            "Your shelf is quiet",
            w / 2,
            mid_y,
            SERIF,
            FontWeight::Bold,
            38.0,
            theme::INK,
            TextAlign::Center,
        );
        app.atlas.draw_text_ex(
            &mut app.canvas,
            "Place EPUB, CBZ, or PDF volumes on your reader, or adjust your search.",
            w / 2,
            mid_y + 58,
            SERIF,
            FontWeight::Italic,
            26.0,
            theme::SLATE,
            TextAlign::Center,
        );
    } else {
        let body_h = (footer_y - body_top - 16).max(200);
        match app.view_mode {
            LibraryViewMode::Grid => draw_book_grid(app, start, end, body_top, body_h),
            LibraryViewMode::List => draw_book_index(app, start, end, body_top, body_h),
        }
    }

    draw_pagination_footer(app, footer_y);
}

/// Editorial Home Desk: Daily Almanac header, Currently Reading + Cross-Shelf Desk,
/// full-width GitHub-style verified Reading Activity heatmap, Up Next row, and Studio Quick Jump.
fn draw_home(app: &mut EidolonApp) {
    let w = app.canvas.width() as i32;
    let h = app.canvas.height() as i32;
    let usable_w = (w - MARGIN_X * 2) as u32;

    // ── 1. Daily Almanac Header (y = 132..262) ─────────────────────────────────
    let date = local_almanac_date();
    let header_top = HEADER_H + 24;

    let day_str = format!("{:02}", date.day);
    app.atlas.draw_text_ex(
        &mut app.canvas,
        &day_str,
        MARGIN_X,
        header_top - 4,
        NUM,
        FontWeight::Bold,
        82.0,
        theme::INK,
        TextAlign::Left,
    );

    let meta_x = MARGIN_X + 128;
    let mon_yr = format!("{}  {}", date.month_short, date.year);
    app.atlas.draw_text_ex(
        &mut app.canvas,
        &mon_yr,
        meta_x,
        header_top + 12,
        NUM,
        FontWeight::Regular,
        20.0,
        theme::GRAPHITE,
        TextAlign::Left,
    );
    app.atlas.draw_text_ex(
        &mut app.canvas,
        date.weekday_full,
        meta_x,
        header_top + 44,
        SERIF,
        FontWeight::Italic,
        34.0,
        theme::INK,
        TextAlign::Left,
    );

    // Right inline KPI trio: Streak | Today | Library
    let hm = app.reading_heatmap.clone();
    let summary = app.library_summary;
    let streak_val = if hm.current_streak == 1 {
        "1 day".to_string()
    } else if hm.current_streak > 1 {
        format!("{} days", hm.current_streak)
    } else {
        "0 days".to_string()
    };
    let today_mins = app.reading_stats.today_secs / 60;
    let today_val = if app.reading_stats.today_pages > 0 {
        format!("{}m · {} p.", today_mins.max(1), app.reading_stats.today_pages)
    } else {
        "Quiet".to_string()
    };
    let total_titles = summary.books_count + summary.manga_count;
    let lib_val = format!("{total_titles} titles");

    let kpi_blocks = [
        ("STREAK", streak_val.as_str(), 170),
        ("TODAY", today_val.as_str(), 210),
        ("LIBRARY", lib_val.as_str(), 184),
    ];
    let mut rx = w - MARGIN_X;
    for (idx, (lbl, val, bw)) in kpi_blocks.iter().rev().enumerate() {
        app.atlas.draw_text_ex(
            &mut app.canvas,
            lbl,
            rx,
            header_top + 14,
            NUM,
            FontWeight::Regular,
            16.0,
            theme::GRAPHITE,
            TextAlign::Right,
        );
        app.atlas.draw_text_ex(
            &mut app.canvas,
            val,
            rx,
            header_top + 44,
            SERIF,
            FontWeight::Bold,
            29.0,
            theme::INK,
            TextAlign::Right,
        );
        rx -= bw;
        if idx + 1 < kpi_blocks.len() {
            app.canvas
                .draw_vline(rx + 18, header_top + 16, 66, 1, theme::HAIRLINE);
        }
    }

    let sec1_rule_y = header_top + 124;
    ui::rule(&mut app.canvas, MARGIN_X, sec1_rule_y, usable_w);

    // ── 2. At Your Desk: Hero Book + Also on Your Desk (y = 282..682) ──────────
    let sec1_y = sec1_rule_y + 24;
    let split_x = MARGIN_X + 804;

    // Pick Hero: most recent in-progress book, or most recent book overall
    let recent = app.home_recent.clone();
    let hero_idx = recent
        .iter()
        .position(|b| b.progress > 0.0 && b.progress < 0.99)
        .or(if recent.is_empty() { None } else { Some(0) });

    let mut used_ids: Vec<i64> = Vec::new();
    if let Some(hi) = hero_idx {
        let hero = recent[hi].clone();
        used_ids.push(hero.id);

        app.atlas.draw_text_ex(
            &mut app.canvas,
            "AT YOUR DESK",
            MARGIN_X,
            sec1_y,
            NUM,
            FontWeight::Regular,
            17.0,
            theme::GRAPHITE,
            TextAlign::Left,
        );

        let cover_r = Rect::new(MARGIN_X, sec1_y + 34, 224, 318);
        draw_book_cover(app, &hero, cover_r);

        let tx = cover_r.right() + 30;
        let tw = (split_x - 28 - tx).max(240);

        let title_lines = app
            .atlas
            .wrap_lines(&hero.title, tw, SERIF, FontWeight::Bold, 36.0);
        let mut ty = sec1_y + 36;
        for line in title_lines.iter().take(2) {
            app.atlas.draw_text_ellipsis_ex(
                &mut app.canvas,
                line,
                tx,
                ty,
                tw,
                SERIF,
                FontWeight::Bold,
                36.0,
                theme::INK,
            );
            ty += 44;
        }
        app.atlas.draw_text_ellipsis_ex(
            &mut app.canvas,
            &hero.author,
            tx,
            ty + 4,
            tw,
            SERIF,
            FontWeight::Italic,
            25.0,
            theme::SLATE,
        );

        let shelf_tag = if hero.shelf == "manga" {
            hero.series
                .as_deref()
                .map(|s| format!("MANGA · {s}"))
                .unwrap_or_else(|| "MANGA".to_string())
        } else {
            format!("BOOK · {}", hero.format.as_str())
        };
        app.atlas.draw_text_ellipsis_ex(
            &mut app.canvas,
            &shelf_tag,
            tx,
            ty + 46,
            tw,
            NUM,
            FontWeight::Regular,
            17.0,
            theme::GRAPHITE,
        );

        let prog_y = sec1_y + 216;
        ui::progress_thread(&mut app.canvas, Rect::new(tx, prog_y, (tw.min(460)) as u32, 4), hero.progress);

        let pct = (hero.progress * 100.0).round() as u32;
        let prog_line = if hero.total_pages > 0 {
            format!("{pct}%  ·  p. {} of {}", hero.current_page, hero.total_pages)
        } else {
            format!("{pct}%  ·  ready to read")
        };
        app.atlas.draw_text_ellipsis_ex(
            &mut app.canvas,
            &prog_line,
            tx,
            prog_y + 18,
            tw,
            NUM,
            FontWeight::Regular,
            19.0,
            theme::GRAPHITE,
        );

        // Tap cover/metadata to resume directly
        app.hits.push(HitTarget {
            rect: Rect::new(
                MARGIN_X,
                sec1_y + 30,
                (split_x - MARGIN_X - 24).max(200) as u32,
                250,
            ),
            action: Action::StartReadingById(hero.id),
        });

        // Action buttons
        let btn_y = cover_r.bottom() - 56;
        ui::button(
            &mut app.canvas,
            &mut app.atlas,
            &mut app.hits,
            Rect::new(tx, btn_y, 260, 56),
            if hero.progress > 0.0 {
                "Continue Reading ›"
            } else {
                "Start Reading ›"
            },
            ButtonStyle::Ink,
            22.0,
            Action::StartReadingById(hero.id),
        );
        ui::button(
            &mut app.canvas,
            &mut app.atlas,
            &mut app.hits,
            Rect::new(tx + 276, btn_y, 188, 56),
            "Library ›",
            ButtonStyle::Hairline,
            22.0,
            Action::SwitchScreen(Screen::Library),
        );
    } else {
        app.atlas.draw_text_ex(
            &mut app.canvas,
            "Your reading desk is open",
            MARGIN_X,
            sec1_y + 120,
            SERIF,
            FontWeight::Bold,
            36.0,
            theme::INK,
            TextAlign::Left,
        );
        app.atlas.draw_text_ex(
            &mut app.canvas,
            "Add EPUB, CBZ, or PDF titles over USB or Wi-Fi Drop to begin.",
            MARGIN_X,
            sec1_y + 174,
            SERIF,
            FontWeight::Italic,
            24.0,
            theme::SLATE,
            TextAlign::Left,
        );
    }

    // Vertical divider
    app.canvas
        .draw_vline(split_x, sec1_y + 4, 350, 1, theme::HAIRLINE);

    // Right column: Also on Your Desk (up to 2 complementary reads, preferring the opposite shelf)
    let side_x = split_x + 28;
    let side_w = w - MARGIN_X - side_x;
    app.atlas.draw_text_ex(
        &mut app.canvas,
        "ALSO ON YOUR DESK",
        side_x,
        sec1_y,
        NUM,
        FontWeight::Regular,
        17.0,
        theme::GRAPHITE,
        TextAlign::Left,
    );

    let hero_shelf = hero_idx
        .and_then(|i| recent.get(i))
        .map(|b| b.shelf.as_str())
        .unwrap_or("books");
    let mut side_picks: Vec<BookRecord> = Vec::new();
    // Slot 1: prefer an active/recent book from the opposite shelf (e.g., Manga beside Philosophy!)
    if let Some(other) = recent
        .iter()
        .find(|b| !used_ids.contains(&b.id) && b.shelf != hero_shelf)
    {
        used_ids.push(other.id);
        side_picks.push(other.clone());
    }
    for b in &recent {
        if side_picks.len() >= 2 {
            break;
        }
        if !used_ids.contains(&b.id) {
            used_ids.push(b.id);
            side_picks.push(b.clone());
        }
    }

    for (i, book) in side_picks.iter().enumerate() {
        let row_y = sec1_y + 34 + (i as i32) * 168;
        let mini_r = Rect::new(side_x, row_y, 100, 142);
        draw_book_cover(app, book, mini_r);

        let btx = mini_r.right() + 20;
        let btw = (side_x + side_w - btx).max(160);
        let tag = if book.shelf == "manga" { "MANGA" } else { "BOOK" };
        app.atlas.draw_text_ex(
            &mut app.canvas,
            tag,
            btx,
            row_y + 4,
            NUM,
            FontWeight::Regular,
            15.0,
            theme::GRAPHITE,
            TextAlign::Left,
        );
        app.atlas.draw_text_ellipsis_ex(
            &mut app.canvas,
            &book.title,
            btx,
            row_y + 28,
            btw,
            SERIF,
            FontWeight::Bold,
            24.0,
            theme::INK,
        );
        app.atlas.draw_text_ellipsis_ex(
            &mut app.canvas,
            &book.author,
            btx,
            row_y + 62,
            btw,
            SERIF,
            FontWeight::Italic,
            20.0,
            theme::SLATE,
        );
        ui::progress_thread(
            &mut app.canvas,
            Rect::new(btx, row_y + 104, btw.min(310) as u32, 3),
            book.progress,
        );
        let pct = (book.progress * 100.0).round() as u32;
        app.atlas.draw_text_ex(
            &mut app.canvas,
            &format!("{pct}% read"),
            btx,
            row_y + 116,
            NUM,
            FontWeight::Regular,
            16.0,
            theme::GRAPHITE,
            TextAlign::Left,
        );
        app.hits.push(HitTarget {
            rect: Rect::new(side_x, row_y, side_w as u32, 146),
            action: Action::StartReadingById(book.id),
        });
        if i == 0 && side_picks.len() > 1 {
            ui::rule(&mut app.canvas, side_x, row_y + 156, side_w as u32);
        }
    }

    // ── 3. GitHub-Style Verified Reading Activity Heatmap (y = 696..1234) ──────
    let sec2_rule_y = sec1_y + 382;
    ui::double_rule(&mut app.canvas, MARGIN_X, sec2_rule_y, usable_w);
    let sec3_rule_y = draw_reading_heatmap(app, sec2_rule_y + 26, usable_w);
    ui::rule(&mut app.canvas, MARGIN_X, sec3_rule_y, usable_w);

    // ── 4. Bottom Desk Band: Up Next + Studio & Quick Jump (y = ~1268..1780) ───
    let sec3_y = sec3_rule_y + 26;
    app.atlas.draw_text_ex(
        &mut app.canvas,
        "UP NEXT ON YOUR SHELF",
        MARGIN_X,
        sec3_y,
        NUM,
        FontWeight::Regular,
        17.0,
        theme::GRAPHITE,
        TextAlign::Left,
    );

    let up_next: Vec<BookRecord> = recent
        .iter()
        .filter(|b| !used_ids.contains(&b.id))
        .take(3)
        .cloned()
        .collect();

    if up_next.is_empty() {
        app.atlas.draw_text_ex(
            &mut app.canvas,
            "Open Library to explore all shelves and series.",
            MARGIN_X,
            sec3_y + 72,
            SERIF,
            FontWeight::Italic,
            24.0,
            theme::SLATE,
            TextAlign::Left,
        );
    } else {
        let card_gap = 28i32;
        let card_w = ((split_x - 28 - MARGIN_X) - card_gap * 2) / 3;
        let cover_h = 330u32;
        for (idx, book) in up_next.iter().enumerate() {
            let cx = MARGIN_X + (idx as i32) * (card_w + card_gap);
            let cy = sec3_y + 34;
            let cr = Rect::new(cx, cy, card_w as u32, cover_h);
            draw_book_cover(app, book, cr);
            app.atlas.draw_text_ellipsis_ex(
                &mut app.canvas,
                &book.title,
                cx,
                cr.bottom() + 14,
                card_w,
                SERIF,
                FontWeight::Bold,
                22.0,
                theme::INK,
            );
            app.atlas.draw_text_ellipsis_ex(
                &mut app.canvas,
                &book.author,
                cx,
                cr.bottom() + 46,
                card_w,
                SERIF,
                FontWeight::Italic,
                19.0,
                theme::SLATE,
            );
            app.hits.push(HitTarget {
                rect: Rect::new(cx, cy, card_w as u32, cover_h + 84),
                action: Action::StartReadingById(book.id),
            });
        }
    }

    // Vertical divider for bottom band
    app.canvas
        .draw_vline(split_x, sec3_y + 4, 430, 1, theme::HAIRLINE);

    // Right bottom block: Notebook Card + Quick Shelf Tiles + Quick Actions
    app.atlas.draw_text_ex(
        &mut app.canvas,
        "STUDIO & QUICK JUMP",
        side_x,
        sec3_y,
        NUM,
        FontWeight::Regular,
        17.0,
        theme::GRAPHITE,
        TextAlign::Left,
    );

    // Active Notebook card
    let nb_r = Rect::new(side_x, sec3_y + 34, side_w as u32, 146);
    app.canvas.fill_rect(nb_r, theme::PAPER_TINT);
    app.canvas.stroke_rect(nb_r, 1, theme::HAIRLINE);
    let nb_title = app
        .active_notebook()
        .map(|n| n.title.clone())
        .unwrap_or_else(|| "Daily Almanac".to_string());
    let nb_meta = app
        .active_notebook()
        .map(|n| {
            format!(
                "{}  ·  Page {} of {}",
                n.template.label(),
                app.active_note_page + 1,
                n.page_count
            )
        })
        .unwrap_or_else(|| "Stylus notebook ready".to_string());
    app.atlas.draw_text_ex(
        &mut app.canvas,
        "NOTEBOOK",
        nb_r.x + 22,
        nb_r.y + 18,
        NUM,
        FontWeight::Regular,
        15.0,
        theme::GRAPHITE,
        TextAlign::Left,
    );
    app.atlas.draw_text_ellipsis_ex(
        &mut app.canvas,
        &nb_title,
        nb_r.x + 22,
        nb_r.y + 44,
        nb_r.w as i32 - 44,
        SERIF,
        FontWeight::Bold,
        28.0,
        theme::INK,
    );
    app.atlas.draw_text_ellipsis_ex(
        &mut app.canvas,
        &nb_meta,
        nb_r.x + 22,
        nb_r.y + 84,
        nb_r.w as i32 - 170,
        SERIF,
        FontWeight::Italic,
        21.0,
        theme::SLATE,
    );
    app.atlas.draw_text_ex(
        &mut app.canvas,
        "Open Notes ›",
        nb_r.right() - 22,
        nb_r.y + 88,
        SANS,
        FontWeight::Bold,
        21.0,
        theme::INK,
        TextAlign::Right,
    );
    app.hits.push(HitTarget {
        rect: nb_r,
        action: Action::SwitchScreen(Screen::Notes),
    });

    // Two Shelf Quick-Jump tiles: Books | Manga
    let tile_gap = 16i32;
    let tile_w = ((side_w - tile_gap) / 2) as u32;
    let tile_y = nb_r.bottom() + 20;
    let tile_h = 114u32;

    let books_tile = Rect::new(side_x, tile_y, tile_w, tile_h);
    app.canvas.fill_rect(books_tile, theme::PAPER);
    app.canvas.stroke_rect(books_tile, 1, theme::HAIRLINE);
    app.atlas.draw_text_ex(
        &mut app.canvas,
        "BOOKS",
        books_tile.x + 20,
        books_tile.y + 18,
        NUM,
        FontWeight::Regular,
        16.0,
        theme::GRAPHITE,
        TextAlign::Left,
    );
    app.atlas.draw_text_ex(
        &mut app.canvas,
        &format!("{}", summary.books_count),
        books_tile.x + 20,
        books_tile.y + 46,
        SERIF,
        FontWeight::Bold,
        36.0,
        theme::INK,
        TextAlign::Left,
    );
    app.atlas.draw_text_ex(
        &mut app.canvas,
        "shelf ›",
        books_tile.right() - 20,
        books_tile.y + 62,
        SANS,
        FontWeight::Regular,
        20.0,
        theme::SLATE,
        TextAlign::Right,
    );
    app.hits.push(HitTarget {
        rect: books_tile,
        action: Action::OpenShelfFromHome(ShelfKind::Books),
    });

    let manga_tile = Rect::new(side_x + tile_w as i32 + tile_gap, tile_y, tile_w, tile_h);
    app.canvas.fill_rect(manga_tile, theme::PAPER);
    app.canvas.stroke_rect(manga_tile, 1, theme::HAIRLINE);
    app.atlas.draw_text_ex(
        &mut app.canvas,
        "MANGA",
        manga_tile.x + 20,
        manga_tile.y + 18,
        NUM,
        FontWeight::Regular,
        16.0,
        theme::GRAPHITE,
        TextAlign::Left,
    );
    app.atlas.draw_text_ex(
        &mut app.canvas,
        &format!("{}", summary.manga_count),
        manga_tile.x + 20,
        manga_tile.y + 46,
        SERIF,
        FontWeight::Bold,
        36.0,
        theme::INK,
        TextAlign::Left,
    );
    let manga_sub = if summary.series_count > 0 {
        format!("{} ser. ›", summary.series_count)
    } else {
        "shelf ›".to_string()
    };
    app.atlas.draw_text_ex(
        &mut app.canvas,
        &manga_sub,
        manga_tile.right() - 20,
        manga_tile.y + 62,
        SANS,
        FontWeight::Regular,
        20.0,
        theme::SLATE,
        TextAlign::Right,
    );
    app.hits.push(HitTarget {
        rect: manga_tile,
        action: Action::OpenShelfFromHome(ShelfKind::Manga),
    });

    // Two Quick Action buttons: Wi-Fi Drop | Rest / Sleep
    let act_y = tile_y + tile_h as i32 + 20;
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(side_x, act_y, tile_w, 60),
        if app.wifi_server_active {
            "Wi-Fi Drop: On"
        } else {
            "Wi-Fi Drop"
        },
        if app.wifi_server_active {
            ButtonStyle::Ink
        } else {
            ButtonStyle::Hairline
        },
        21.0,
        Action::ToggleWifiServer,
    );
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(side_x + tile_w as i32 + tile_gap, act_y, tile_w, 60),
        "Rest / Sleep",
        ButtonStyle::Hairline,
        21.0,
        Action::Sleep,
    );

    // ── 5. Quiet Footer Colophon ───────────────────────────────────────────────
    let foot_y = h - 78;
    ui::rule(&mut app.canvas, MARGIN_X, foot_y - 20, usable_w);
    let colophon = format!(
        "Eidolon  ·  {} books  ·  {} manga  ·  verified dwell filter active",
        summary.books_count, summary.manga_count
    );
    app.atlas.draw_text_ex(
        &mut app.canvas,
        &colophon,
        w / 2,
        foot_y + 4,
        SERIF,
        FontWeight::Italic,
        21.0,
        theme::GRAPHITE,
        TextAlign::Center,
    );
}

/// 5-tier e-ink archival ink palette (`(fill, border)`) for Reading Activity cells.
const fn heatmap_cell_colors(level: u8) -> (u8, u8) {
    match level {
        0 => (theme::PAPER, theme::HAIRLINE),
        1 => (0xDD, 0xBC),
        2 => (0xAA, 0x88),
        3 => (0x66, 0x44),
        _ => (theme::INK, theme::INK),
    }
}

/// Draw the full-width GitHub-style verified reading contribution grid (`26w` / `52w`),
/// aligned to Monday–Sunday weeks with month headers, KPI strip, and 5-tone ink legend.
/// Returns the bottom `y` coordinate for the next section rule.
fn draw_reading_heatmap(app: &mut EidolonApp, top_y: i32, usable_w: u32) -> i32 {
    let w = app.canvas.width() as i32;
    let hm = app.reading_heatmap.clone();
    let full_year = app.heatmap_full_year;

    // Header row: Title + Range toggle buttons
    app.atlas.draw_text_ex(
        &mut app.canvas,
        "READING ACTIVITY",
        MARGIN_X,
        top_y + 6,
        NUM,
        FontWeight::Regular,
        18.0,
        theme::INK,
        TextAlign::Left,
    );
    app.atlas.draw_text_ex(
        &mut app.canvas,
        "Darker ink = more verified reading minutes (flicks filtered out)",
        MARGIN_X + 220,
        top_y + 4,
        SERIF,
        FontWeight::Italic,
        21.0,
        theme::GRAPHITE,
        TextAlign::Left,
    );

    let tog_w = 118u32;
    let tog_h = 38u32;
    let r_1y = Rect::new(w - MARGIN_X - tog_w as i32, top_y - 4, tog_w, tog_h);
    let r_6m = Rect::new(r_1y.x - 10 - tog_w as i32, top_y - 4, tog_w, tog_h);
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        r_6m,
        "6 Months",
        if !full_year {
            ButtonStyle::Ink
        } else {
            ButtonStyle::Hairline
        },
        19.0,
        if full_year {
            Action::ToggleHeatmapRange
        } else {
            Action::Noop
        },
    );
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        r_1y,
        "1 Year",
        if full_year {
            ButtonStyle::Ink
        } else {
            ButtonStyle::Hairline
        },
        19.0,
        if !full_year {
            Action::ToggleHeatmapRange
        } else {
            Action::Noop
        },
    );

    let weeks: usize = if full_year { 52 } else { 26 };
    let today_key = hm.today_key;
    let today_wd = weekday_from_day_key(today_key) as i64; // 0 = Mon .. 6 = Sun
    let last_monday = today_key - today_wd;
    let grid_start = last_monday - ((weeks - 1) as i64) * 7;

    let first_stored = hm.days.first().map(|d| d.day_key).unwrap_or(today_key);
    let lookup_day = |dk: i64| -> ReadingDay {
        if dk < first_stored {
            return ReadingDay {
                day_key: dk,
                pages: 0,
                elapsed_secs: 0,
            };
        }
        let idx = (dk - first_stored) as usize;
        hm.days.get(idx).copied().unwrap_or(ReadingDay {
            day_key: dk,
            pages: 0,
            elapsed_secs: 0,
        })
    };

    // Geometry: crisp cell sizing so both 26-week and 52-week grids span cleanly across 1328px
    let axis_w = 56i32;
    let (cell, gap) = if full_year { (19i32, 5i32) } else { (38i32, 9i32) };
    let step = cell + gap;
    let grid_px_w = (weeks as i32) * step - gap;
    let grid_px_h = 7 * step - gap;

    let total_block_w = axis_w + grid_px_w;
    let block_x = MARGIN_X + ((usable_w as i32 - total_block_w) / 2).max(0);
    let grid_x = block_x + axis_w;
    let band_top = top_y + 72;
    let band_h = 330i32; // Fixed calm band so switching 6M <-> 1Y never shifts page layout
    let grid_y = band_top + ((band_h - grid_px_h) / 2).max(0);

    // Month labels above the grid
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let mut prev_month = 0u32;
    let mut last_lbl_x = -1000i32;
    for col in 0..weeks {
        let col_mon = grid_start + (col as i64) * 7;
        let (_, m, _) = civil_from_days(col_mon);
        if m != prev_month {
            let lx = grid_x + (col as i32) * step;
            if lx - last_lbl_x >= 56 {
                let name = MONTHS[(m.saturating_sub(1) as usize).min(11)];
                app.atlas.draw_text_ex(
                    &mut app.canvas,
                    name,
                    lx,
                    grid_y - 28,
                    NUM,
                    FontWeight::Regular,
                    16.0,
                    theme::GRAPHITE,
                    TextAlign::Left,
                );
                last_lbl_x = lx;
            }
            prev_month = m;
        }
    }

    // Weekday axis labels (Mon / Wed / Fri)
    for (row, lbl) in [(0, "Mon"), (2, "Wed"), (4, "Fri")] {
        let ly = grid_y + row * step + (cell - 16) / 2;
        app.atlas.draw_text_ex(
            &mut app.canvas,
            lbl,
            block_x,
            ly,
            NUM,
            FontWeight::Regular,
            15.0,
            theme::GRAPHITE,
            TextAlign::Left,
        );
    }

    // Cells
    for col in 0..weeks {
        let cx = grid_x + (col as i32) * step;
        for row in 0..7 {
            let dk = grid_start + (col as i64) * 7 + row as i64;
            if dk > today_key {
                continue;
            }
            let cy = grid_y + row * step;
            let day = lookup_day(dk);
            let level = day.intensity_level();
            let (fill, border) = heatmap_cell_colors(level);
            let r = Rect::new(cx, cy, cell as u32, cell as u32);
            app.canvas.fill_rect(r, fill);
            if dk == today_key {
                // Crisp double-emphasis outline on today's square
                app.canvas.stroke_rect(r, 2, theme::INK);
                if level >= 4 && cell >= 16 {
                    app.canvas.stroke_rect(
                        Rect::new(cx + 3, cy + 3, (cell - 6) as u32, (cell - 6) as u32),
                        1,
                        theme::PAPER,
                    );
                }
            } else {
                app.canvas.stroke_rect(r, 1, border);
            }
        }
    }

    // Bottom KPI strip + 5-level Ink Legend
    let kpi_y = band_top + band_h + 24;
    let total_mins = hm.total_secs / 60;
    let total_time_str = if total_mins >= 60 {
        format!("{}h {}m", total_mins / 60, total_mins % 60)
    } else {
        format!("{total_mins}m")
    };
    let stats_line = format!(
        "Streak: {}d   ·   Longest: {}d   ·   Active: {} days   ·   Total: {} ({} p.)",
        hm.current_streak, hm.longest_streak, hm.active_days, total_time_str, hm.total_pages
    );
    app.atlas.draw_text_ex(
        &mut app.canvas,
        &stats_line,
        MARGIN_X,
        kpi_y + 4,
        NUM,
        FontWeight::Regular,
        18.0,
        theme::CHARCOAL,
        TextAlign::Left,
    );

    // Legend: Less [0][1][2][3][4] More
    let leg_sq = 18i32;
    let leg_gap = 6i32;
    let mut lx = w - MARGIN_X;
    let more_w = app.atlas.draw_text_ex(
        &mut app.canvas,
        "More",
        lx,
        kpi_y + 4,
        NUM,
        FontWeight::Regular,
        16.0,
        theme::GRAPHITE,
        TextAlign::Right,
    );
    lx -= more_w + 10;
    for level in (0u8..=4).rev() {
        lx -= leg_sq;
        let (fill, border) = heatmap_cell_colors(level);
        let lr = Rect::new(lx, kpi_y + 4, leg_sq as u32, leg_sq as u32);
        app.canvas.fill_rect(lr, fill);
        app.canvas.stroke_rect(lr, 1, border);
        lx -= leg_gap;
    }
    app.atlas.draw_text_ex(
        &mut app.canvas,
        "Less",
        lx - 4,
        kpi_y + 4,
        NUM,
        FontWeight::Regular,
        16.0,
        theme::GRAPHITE,
        TextAlign::Right,
    );

    kpi_y + 52
}

/// Editorial bookshelf grid: covers sit directly on clean white paper without
/// bulky enclosing card chrome, accompanied by serif title, italic author, and
/// a whisper-thin 3px reading thread.
fn draw_book_grid(app: &mut EidolonApp, start: usize, end: usize, body_top: i32, body_h: i32) {
    let w = app.canvas.width() as i32;
    let cols = 3;
    let rows = 2;
    let gap_x = 48;
    let gap_y = 40;
    let usable_w = w - MARGIN_X * 2;
    let col_w = (usable_w - gap_x * (cols - 1)) / cols;
    let row_h = (body_h - gap_y * (rows - 1)) / rows;

    let slice: Vec<LibraryEntry> = app.entries[start..end].to_vec();
    for (slot, entry) in slice.iter().enumerate() {
        let col = (slot as i32) % cols;
        let row = (slot as i32) / cols;
        let x = MARGIN_X + col * (col_w + gap_x);
        let y = body_top + row * (row_h + gap_y);
        let cell = Rect::new(x, y, col_w as u32, row_h as u32);
        let cover_h = (row_h - 168).max(260) as u32;
        let cover_r = Rect::new(x, y, col_w as u32, cover_h);

        match entry {
            LibraryEntry::Book(book_idx) => {
                let Some(book) = app.books.get(*book_idx).cloned() else {
                    continue;
                };
                draw_book_cover(app, &book, cover_r);

                let text_y = cover_r.bottom() + 18;
                app.atlas.draw_text_wrapped_ex(
                    &mut app.canvas,
                    &book.title,
                    x,
                    text_y,
                    col_w,
                    34,
                    2,
                    SERIF,
                    FontWeight::Bold,
                    27.0,
                    theme::INK,
                );
                app.atlas.draw_text_ellipsis_ex(
                    &mut app.canvas,
                    &book.author,
                    x,
                    text_y + 74,
                    col_w - 110,
                    SERIF,
                    FontWeight::Italic,
                    23.0,
                    theme::SLATE,
                );
                let meta_right = format!(
                    "{} · {}%",
                    book.format.as_str().to_ascii_lowercase(),
                    (book.progress * 100.0).round() as u32
                );
                app.atlas.draw_text_ex(
                    &mut app.canvas,
                    &meta_right,
                    cell.right(),
                    text_y + 77,
                    NUM,
                    FontWeight::Regular,
                    18.0,
                    theme::GRAPHITE,
                    TextAlign::Right,
                );
                ui::progress_thread(
                    &mut app.canvas,
                    Rect::new(x, cell.bottom() - 16, col_w as u32, 3),
                    book.progress,
                );
                app.hits.push(HitTarget {
                    rect: cell,
                    action: Action::OpenBook(*book_idx),
                });
            }
            LibraryEntry::Series(stack) => {
                if let Some(rep) = app.books.get(stack.cover_book_idx).cloned() {
                    draw_series_cover(app, &rep, cover_r, stack.volume_count);
                }

                let text_y = cover_r.bottom() + 18;
                app.atlas.draw_text_wrapped_ex(
                    &mut app.canvas,
                    &stack.name,
                    x,
                    text_y,
                    col_w,
                    34,
                    2,
                    SERIF,
                    FontWeight::Bold,
                    27.0,
                    theme::INK,
                );
                app.atlas.draw_text_ellipsis_ex(
                    &mut app.canvas,
                    &stack.author,
                    x,
                    text_y + 74,
                    col_w - 150,
                    SERIF,
                    FontWeight::Italic,
                    23.0,
                    theme::SLATE,
                );
                let meta_right = if stack.finished_count > 0 {
                    format!("{}/{} vols", stack.finished_count, stack.volume_count)
                } else {
                    format!("{} vols", stack.volume_count)
                };
                app.atlas.draw_text_ex(
                    &mut app.canvas,
                    &meta_right,
                    cell.right(),
                    text_y + 77,
                    NUM,
                    FontWeight::Regular,
                    18.0,
                    theme::GRAPHITE,
                    TextAlign::Right,
                );
                ui::progress_thread(
                    &mut app.canvas,
                    Rect::new(x, cell.bottom() - 16, col_w as u32, 3),
                    stack.progress,
                );
                app.hits.push(HitTarget {
                    rect: cell,
                    action: Action::OpenSeries(stack.name.clone()),
                });
            }
        }
    }
}

/// Printed-stationery ledger / table-of-contents index view (10 entries/page).
fn draw_book_index(app: &mut EidolonApp, start: usize, end: usize, body_top: i32, body_h: i32) {
    let w = app.canvas.width() as i32;
    let usable_w = (w - MARGIN_X * 2) as u32;

    // Quiet printed ledger column header above a classic double hairline
    let hdr_h = 34;
    app.atlas.draw_text_ex(
        &mut app.canvas,
        "NO.",
        MARGIN_X + 4,
        body_top + 4,
        NUM,
        FontWeight::Regular,
        16.0,
        theme::GRAPHITE,
        TextAlign::Left,
    );
    app.atlas.draw_text_ex(
        &mut app.canvas,
        "EDITION & AUTHOR",
        MARGIN_X + 68,
        body_top + 4,
        NUM,
        FontWeight::Regular,
        16.0,
        theme::GRAPHITE,
        TextAlign::Left,
    );
    app.atlas.draw_text_ex(
        &mut app.canvas,
        "PROGRESS",
        w - MARGIN_X - 4,
        body_top + 4,
        NUM,
        FontWeight::Regular,
        16.0,
        theme::GRAPHITE,
        TextAlign::Right,
    );
    ui::double_rule(&mut app.canvas, MARGIN_X, body_top + hdr_h, usable_w);

    let list_top = body_top + hdr_h + 8;
    let rows = 10;
    let row_h = ((body_h - hdr_h - 8) / rows).max(96);

    let slice: Vec<LibraryEntry> = app.entries[start..end].to_vec();
    for (slot, entry) in slice.iter().enumerate() {
        let y = list_top + (slot as i32) * row_h;
        let row_r = Rect::new(MARGIN_X, y, usable_w, row_h as u32);

        let (title, sub, progress, right_label, action) = match entry {
            LibraryEntry::Book(book_idx) => {
                let Some(book) = app.books.get(*book_idx) else {
                    continue;
                };
                (
                    book.title.clone(),
                    format!(
                        "{}   ·   {}",
                        book.author,
                        book.format.as_str().to_ascii_lowercase()
                    ),
                    book.progress,
                    format!("{}%", (book.progress * 100.0).round() as u32),
                    Action::OpenBook(*book_idx),
                )
            }
            LibraryEntry::Series(stack) => (
                stack.name.clone(),
                format!(
                    "{}   ·   Series ({} vols · {})",
                    stack.author, stack.volume_count, stack.active_vol_label
                ),
                stack.progress,
                format!("{} vols ›", stack.volume_count),
                Action::OpenSeries(stack.name.clone()),
            ),
        };

        // Left ledger index number + subtle status mark (filled square for reading, double tick for finished)
        let idx_str = format!("{:02}", start + slot + 1);
        app.atlas.draw_text_ex(
            &mut app.canvas,
            &idx_str,
            row_r.x + 4,
            row_r.y + 28,
            NUM,
            FontWeight::Regular,
            21.0,
            theme::GRAPHITE,
            TextAlign::Left,
        );
        if progress >= 0.99 {
            app.canvas
                .fill_rect(Rect::new(row_r.x + 42, row_r.y + 37, 8, 2), theme::INK);
            app.canvas
                .fill_rect(Rect::new(row_r.x + 42, row_r.y + 41, 8, 2), theme::INK);
        } else if progress > 0.0 {
            app.canvas
                .fill_rect(Rect::new(row_r.x + 43, row_r.y + 37, 6, 6), theme::INK);
        }

        let tx = row_r.x + 68;
        let max_tw = (row_r.right() - 250 - tx).max(200);
        app.atlas.draw_text_ellipsis_ex(
            &mut app.canvas,
            &title,
            tx,
            row_r.y + 22,
            max_tw,
            SERIF,
            FontWeight::Bold,
            30.0,
            theme::INK,
        );
        app.atlas.draw_text_ellipsis_ex(
            &mut app.canvas,
            &sub,
            tx,
            row_r.y + 68,
            max_tw,
            SERIF,
            FontWeight::Italic,
            23.0,
            theme::SLATE,
        );

        app.atlas.draw_text_ex(
            &mut app.canvas,
            &right_label,
            row_r.right() - 4,
            row_r.y + 26,
            NUM,
            FontWeight::Regular,
            22.0,
            theme::INK,
            TextAlign::Right,
        );
        ui::progress_thread(
            &mut app.canvas,
            Rect::new(row_r.right() - 184, row_r.y + 72, 180, 3),
            progress,
        );

        ui::dotted_rule(&mut app.canvas, MARGIN_X, row_r.bottom() - 1, usable_w);

        app.hits.push(HitTarget {
            rect: row_r,
            action,
        });
    }
}

/// Draw a tactile 3-volume stacked manga/series cover: two offset crisp paper
/// silhouettes peek out behind the top volume cover, plus a quiet volume-count tag.
fn draw_series_cover(app: &mut EidolonApp, book: &BookRecord, rect: Rect, volume_count: usize) {
    let inset = 14u32;
    let front_r = Rect::new(
        rect.x,
        rect.y + inset as i32,
        rect.w.saturating_sub(inset),
        rect.h.saturating_sub(inset),
    );
    // Compute exact fitted rect of the front cover so back stack layers match its aspect ratio.
    let fit = if let Some(thumb) = app.thumbnail_for(book) {
        let scale_w = front_r.w as f32 / thumb.width.max(1) as f32;
        let scale_h = front_r.h as f32 / thumb.height.max(1) as f32;
        let scale = scale_w.min(scale_h);
        let draw_w = ((thumb.width as f32 * scale).round() as u32).clamp(1, front_r.w);
        let draw_h = ((thumb.height as f32 * scale).round() as u32).clamp(1, front_r.h);
        let ox = front_r.x + ((front_r.w as i32 - draw_w as i32) / 2);
        let oy = front_r.y + ((front_r.h as i32 - draw_h as i32) / 2);
        Rect::new(ox, oy, draw_w, draw_h)
    } else {
        front_r
    };

    // Two crisp stacked volume silhouettes behind the top cover (top-right offset)
    for (dx, dy, fill) in [(12, -12, theme::PAPER_TINT), (6, -6, theme::PAPER)] {
        let back = Rect::new(fit.x + dx, fit.y + dy, fit.w, fit.h);
        app.canvas.fill_rect(back, fill);
        app.canvas.stroke_rect(back, 1, theme::GRAPHITE);
    }

    draw_book_cover(app, book, fit);

    // Quiet paper-and-ink volume count stamp anchored at bottom-right of cover
    let badge = format!("{volume_count} VOLS");
    let bw = (app.atlas.measure_width_ex(&badge, NUM, FontWeight::Bold, 16.0) + 22).max(80) as u32;
    let bh = 30u32;
    let br = Rect::new(fit.right() - bw as i32 - 10, fit.bottom() - bh as i32 - 10, bw, bh);
    app.canvas.fill_rect(br, theme::PAPER);
    app.canvas.stroke_rect(br, 1, theme::INK);
    app.atlas.draw_text_ex(
        &mut app.canvas,
        &badge,
        br.x + (br.w as i32) / 2,
        br.y + 6,
        NUM,
        FontWeight::Bold,
        16.0,
        theme::INK,
        TextAlign::Center,
    );
}

/// Draw embedded pre-dithered cover art or a refined cloth-bound typographic
/// edition cover with tactile printed book-block edges (zero loud corner badges).
fn draw_book_cover(app: &mut EidolonApp, book: &BookRecord, rect: Rect) {
    if let Some(thumb) = app.thumbnail_for(book) {
        // Aspect-fit thumbnail strictly inside `rect` and hug both the tactile
        // book-block shadow and 1px ink border directly to the fitted cover rect
        // so there is never overflow or uneven letterbox framing in any view
        // (Library grid, Page 1 desk spotlight, or Book Detail preview modal).
        let scale_w = rect.w as f32 / thumb.width.max(1) as f32;
        let scale_h = rect.h as f32 / thumb.height.max(1) as f32;
        let scale = scale_w.min(scale_h);
        let draw_w = ((thumb.width as f32 * scale).round() as u32).clamp(1, rect.w);
        let draw_h = ((thumb.height as f32 * scale).round() as u32).clamp(1, rect.h);
        let ox = rect.x + ((rect.w as i32 - draw_w as i32) / 2);
        let oy = rect.y + ((rect.h as i32 - draw_h as i32) / 2);
        let fit = Rect::new(ox, oy, draw_w, draw_h);
        ui::book_edge_shadow(&mut app.canvas, fit);
        app.canvas
            .blit_gray8_scaled(fit, thumb.width, thumb.height, &thumb.pixels);
        app.canvas.stroke_rect(fit, 1, theme::CHARCOAL);
        return;
    }

    ui::book_edge_shadow(&mut app.canvas, rect);

    // Quiet cloth-bound edition cover
    let is_dark = book.format == BookFormat::Cbz;
    let bg = if is_dark {
        theme::CHARCOAL
    } else {
        theme::PAPER_TINT
    };
    let fg = if is_dark { theme::PAPER } else { theme::INK };
    let accent = if is_dark {
        theme::HAIRLINE
    } else {
        theme::GRAPHITE
    };

    app.canvas.fill_rect(rect, bg);
    app.canvas.stroke_rect(rect, 1, theme::INK);

    // Compact mini covers (e.g. desk spotlight) get a tailored minimal stamp layout
    if rect.w < 160 {
        app.canvas.draw_vline(rect.x + 10, rect.y + 1, rect.h - 2, 1, accent);
        app.atlas.draw_text_wrapped_ex(
            &mut app.canvas,
            &book.title,
            rect.x + 18,
            rect.y + 16,
            rect.w as i32 - 26,
            20,
            4,
            SERIF,
            FontWeight::Bold,
            16.0,
            fg,
        );
        app.atlas.draw_text_ex(
            &mut app.canvas,
            &book.format.as_str().to_ascii_lowercase(),
            rect.x + 18,
            rect.bottom() - 24,
            NUM,
            FontWeight::Regular,
            13.0,
            accent,
            TextAlign::Left,
        );
        return;
    }

    // Subtle bookbinding spine crease
    let compact = rect.w < 290;
    let spine_off = if compact { 16 } else { 22 };
    app.canvas
        .draw_vline(rect.x + spine_off, rect.y + 1, rect.h - 2, 1, accent);

    // Classic ruled publisher cartouche
    let inner = if compact {
        Rect::new(rect.x + 28, rect.y + 22, rect.w - 42, rect.h - 44)
    } else {
        Rect::new(rect.x + 42, rect.y + 38, rect.w - 64, rect.h - 76)
    };
    app.canvas.stroke_rect(inner, 1, accent);

    let pad = if compact { 14 } else { 22 };
    let title_sz = if compact { 23.0 } else { 32.0 };
    let line_h = if compact { 29 } else { 40 };
    let text_w = (inner.w as i32 - pad * 2).max(40);
    let title_lines = app
        .atlas
        .wrap_lines(&book.title, text_w, SERIF, FontWeight::Bold, title_sz);
    let mut ty = inner.y + if compact { 22 } else { 36 };
    for line in title_lines.iter().take(4) {
        app.atlas.draw_text_ellipsis_ex(
            &mut app.canvas,
            line,
            inner.x + pad,
            ty,
            text_w,
            SERIF,
            FontWeight::Bold,
            title_sz,
            fg,
        );
        ty += line_h;
    }

    let rule_y = inner.bottom() - if compact { 76 } else { 104 };
    app.canvas
        .draw_hline(inner.x + pad, rule_y, if compact { 40 } else { 56 }, 1, accent);

    app.atlas.draw_text_ellipsis_ex(
        &mut app.canvas,
        &book.author,
        inner.x + pad,
        rule_y + if compact { 14 } else { 20 },
        text_w,
        SERIF,
        FontWeight::Italic,
        if compact { 19.0 } else { 24.0 },
        fg,
    );
    app.atlas.draw_text_ex(
        &mut app.canvas,
        &book.format.as_str().to_ascii_lowercase(),
        inner.x + pad,
        inner.bottom() - if compact { 28 } else { 36 },
        NUM,
        FontWeight::Regular,
        if compact { 15.0 } else { 17.0 },
        accent,
        TextAlign::Left,
    );
}

fn draw_pagination_footer(app: &mut EidolonApp, footer_y: i32) {
    let w = app.canvas.width() as i32;
    ui::rule(
        &mut app.canvas,
        MARGIN_X,
        footer_y,
        (w - MARGIN_X * 2) as u32,
    );

    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(MARGIN_X, footer_y + 20, 180, 62),
        "‹ Previous",
        ButtonStyle::Quiet,
        24.0,
        Action::PrevPage,
    );
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(w - MARGIN_X - 180, footer_y + 20, 180, 62),
        "Next ›",
        ButtonStyle::Quiet,
        24.0,
        Action::NextPage,
    );

    let total = app.total_pages();
    let page_label = format!("{}  /  {}", app.page + 1, total);
    let label_y = if app.reading_stats.today_pages > 0 {
        footer_y + 24
    } else {
        footer_y + 38
    };
    app.atlas.draw_text_ex(
        &mut app.canvas,
        &page_label,
        w / 2,
        label_y,
        NUM,
        FontWeight::Regular,
        22.0,
        theme::SLATE,
        TextAlign::Center,
    );
    if app.reading_stats.today_pages > 0 {
        let mins = (app.reading_stats.today_secs / 60).max(1);
        let colophon = format!(
            "Today · {} min · {} p.",
            mins, app.reading_stats.today_pages
        );
        app.atlas.draw_text_ex(
            &mut app.canvas,
            &colophon,
            w / 2,
            footer_y + 56,
            SERIF,
            FontWeight::Italic,
            19.0,
            theme::GRAPHITE,
            TextAlign::Center,
        );
    }
}

/// Calm double-hairline Controls vellum sheet.
fn draw_controls_sheet(app: &mut EidolonApp) {
    let w = app.canvas.width() as i32;
    let sheet = Rect::new(MARGIN_X, HEADER_H + 14, (w - MARGIN_X * 2) as u32, 774);
    ui::paper_sheet(&mut app.canvas, sheet);
    app.hits.push(HitTarget {
        rect: sheet,
        action: Action::Noop,
    });

    let pad = 44;
    app.atlas.draw_text_ex(
        &mut app.canvas,
        "Device Controls",
        sheet.x + pad,
        sheet.y + 34,
        SERIF,
        FontWeight::Bold,
        36.0,
        theme::INK,
        TextAlign::Left,
    );
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(sheet.right() - pad - 120, sheet.y + 28, 120, 50),
        "Done",
        ButtonStyle::Hairline,
        23.0,
        Action::CloseOverlay,
    );

    ui::rule(
        &mut app.canvas,
        sheet.x + pad,
        sheet.y + 98,
        sheet.w - (pad * 2) as u32,
    );

    ui::slider_row(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        sheet.x + pad,
        sheet.y + 124,
        sheet.w as i32 - pad * 2,
        "Frontlight",
        app.system_status.frontlight_brightness,
        Action::AdjustBrightness(-10),
        Action::AdjustBrightness(10),
    );

    ui::slider_row(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        sheet.x + pad,
        sheet.y + 258,
        sheet.w as i32 - pad * 2,
        "Warmth",
        app.system_status.frontlight_warmth,
        Action::AdjustWarmth(-10),
        Action::AdjustWarmth(10),
    );

    ui::rule(
        &mut app.canvas,
        sheet.x + pad,
        sheet.y + 392,
        sheet.w - (pad * 2) as u32,
    );

    let row1_y = sheet.y + 422;
    let gap = 16;
    let bw = ((sheet.w as i32 - pad * 2 - gap * 2) / 3) as u32;
    let bh = 68u32;
    let row2_y = row1_y + bh as i32 + 14;

    let wifi_label = if app.system_status.wifi_enabled {
        "Wi-Fi: On"
    } else {
        "Wi-Fi: Off"
    };
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(sheet.x + pad, row1_y, bw, bh),
        wifi_label,
        if app.system_status.wifi_enabled {
            ButtonStyle::Ink
        } else {
            ButtonStyle::Hairline
        },
        21.0,
        Action::ToggleWifi,
    );

    let auto_sleep = format!("Auto-Sleep: {}", app.settings.auto_sleep_label());
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(sheet.x + pad + (bw as i32 + gap), row1_y, bw, bh),
        &auto_sleep,
        ButtonStyle::Hairline,
        21.0,
        Action::CycleAutoSleep,
    );

    let sleep_style_lbl = format!("Sleep: {}", app.settings.sleep_style.label());
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(sheet.x + pad + (bw as i32 + gap) * 2, row1_y, bw, bh),
        &sleep_style_lbl,
        ButtonStyle::Hairline,
        21.0,
        Action::CycleSleepStyle,
    );

    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(sheet.x + pad, row2_y, bw, bh),
        if app.settings.swap_page_buttons {
            "Keys: Swapped"
        } else {
            "Keys: Normal"
        },
        if app.settings.swap_page_buttons {
            ButtonStyle::Ink
        } else {
            ButtonStyle::Hairline
        },
        21.0,
        Action::ToggleSwapButtons,
    );

    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(sheet.x + pad + (bw as i32 + gap), row2_y, bw, bh),
        "Clear screen",
        ButtonStyle::Hairline,
        21.0,
        Action::FullRefresh,
    );

    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(sheet.x + pad + (bw as i32 + gap) * 2, row2_y, bw, bh),
        "Rest / Sleep",
        ButtonStyle::Ink,
        21.0,
        Action::Sleep,
    );

    // Subtle bottom row: wireless drop info / device colophon + Wi-Fi Drop + USB + Return to Nickel
    let foot_y = sheet.bottom() - 102;
    let nickel_r = Rect::new(sheet.right() - pad - 208, foot_y + 4, 208, 56);
    let usb_r = Rect::new(nickel_r.x - 14 - 172, foot_y + 4, 172, 56);
    let drop_r = Rect::new(usb_r.x - 14 - 188, foot_y + 4, 188, 56);

    let left_line = if let Some(ref info) = app.wifi_server_info {
        info.clone()
    } else {
        format!(
            "{}  ·  {}×{}",
            app.device_info.model, app.device_info.width, app.device_info.height
        )
    };
    app.atlas.draw_text_ellipsis_ex(
        &mut app.canvas,
        &left_line,
        sheet.x + pad,
        foot_y + 20,
        (drop_r.x - 16 - (sheet.x + pad)).max(160),
        if app.wifi_server_info.is_some() { NUM } else { SERIF },
        if app.wifi_server_info.is_some() {
            FontWeight::Bold
        } else {
            FontWeight::Italic
        },
        20.0,
        if app.wifi_server_info.is_some() {
            theme::INK
        } else {
            theme::SLATE
        },
    );
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        drop_r,
        if app.wifi_server_active {
            "Wi-Fi Drop: On"
        } else {
            "Wi-Fi Drop"
        },
        if app.wifi_server_active {
            ButtonStyle::Ink
        } else {
            ButtonStyle::Hairline
        },
        20.0,
        Action::ToggleWifiServer,
    );
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        usb_r,
        "Connect USB",
        if app.system_status.usb_connected {
            ButtonStyle::Ink
        } else {
            ButtonStyle::Hairline
        },
        20.0,
        Action::StartUsbMode,
    );
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        nickel_r,
        "Return to Nickel",
        ButtonStyle::Tinted,
        20.0,
        Action::ExitToNickel,
    );
}

/// Editorial book colophon detail sheet.
fn draw_book_detail(app: &mut EidolonApp, idx: usize) {
    let Some(book) = app.books.get(idx).cloned() else {
        return;
    };
    let w = app.canvas.width() as i32;
    let h = app.canvas.height() as i32;
    let modal = Rect::new(136, 400, (w - 272) as u32, (h - 860).min(860) as u32);
    ui::paper_sheet(&mut app.canvas, modal);
    app.hits.push(HitTarget {
        rect: modal,
        action: Action::Noop,
    });

    let pad = 48;
    let cover_r = Rect::new(modal.x + pad, modal.y + pad, 340, 490);
    draw_book_cover(app, &book, cover_r);

    let tx = cover_r.right() + 44;
    let tw = modal.right() - pad - tx;
    let title_h = app
        .atlas
        .draw_text_wrapped_ex(
            &mut app.canvas,
            &book.title,
            tx,
            modal.y + pad + 4,
            tw,
            48,
            3,
            SERIF,
            FontWeight::Bold,
            40.0,
            theme::INK,
        )
        .max(48);
    let author_y = modal.y + pad + 14 + title_h;
    app.atlas.draw_text_ellipsis_ex(
        &mut app.canvas,
        &book.author,
        tx,
        author_y,
        tw,
        SERIF,
        FontWeight::Italic,
        30.0,
        theme::SLATE,
    );

    let rule_y = author_y + 54;
    ui::double_rule(&mut app.canvas, tx, rule_y, tw as u32);

    let details = [
        ("Format", book.format.as_str().to_ascii_lowercase()),
        ("Shelf", book.shelf.clone()),
        (
            "Progress",
            format!(
                "{}% ({} of {} pages)",
                (book.progress * 100.0).round() as u32,
                book.current_page,
                book.total_pages
            ),
        ),
        (
            "File size",
            format!("{:.1} MB", book.file_size as f64 / (1024.0 * 1024.0)),
        ),
    ];
    for (i, (k, v)) in details.iter().enumerate() {
        let ry = rule_y + 30 + (i as i32) * 50;
        app.atlas.draw_text_ex(
            &mut app.canvas,
            k,
            tx,
            ry,
            SANS,
            FontWeight::Regular,
            23.0,
            theme::SLATE,
            TextAlign::Left,
        );
        app.atlas.draw_text_ellipsis_ex(
            &mut app.canvas,
            v,
            tx + 148,
            ry,
            tw - 148,
            SANS,
            FontWeight::Regular,
            23.0,
            theme::INK,
        );
        if i + 1 < details.len() {
            ui::dotted_rule(&mut app.canvas, tx, ry + 38, tw as u32);
        }
    }

    let path_str = book.path.to_string_lossy();
    app.atlas.draw_text_ellipsis_ex(
        &mut app.canvas,
        &path_str,
        modal.x + pad,
        cover_r.bottom() + 40,
        modal.w as i32 - pad * 2,
        NUM,
        FontWeight::Regular,
        19.0,
        theme::GRAPHITE,
    );

    let btn_y = modal.bottom() - 116;
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(modal.x + pad, btn_y, 232, 68),
        "Open Book",
        ButtonStyle::Ink,
        25.0,
        Action::StartReading(idx),
    );
    if book.progress >= 0.99 {
        ui::button(
            &mut app.canvas,
            &mut app.atlas,
            &mut app.hits,
            Rect::new(modal.x + pad + 248, btn_y, 224, 68),
            "Mark Unread",
            ButtonStyle::Hairline,
            23.0,
            Action::BookResetProgress(idx),
        );
    } else {
        ui::button(
            &mut app.canvas,
            &mut app.atlas,
            &mut app.hits,
            Rect::new(modal.x + pad + 248, btn_y, 234, 68),
            "Mark Finished",
            ButtonStyle::Hairline,
            23.0,
            Action::BookMarkFinished(idx),
        );
        if book.progress > 0.0 {
            ui::button(
                &mut app.canvas,
                &mut app.atlas,
                &mut app.hits,
                Rect::new(modal.x + pad + 498, btn_y, 136, 68),
                "Reset",
                ButtonStyle::Hairline,
                22.0,
                Action::BookResetProgress(idx),
            );
        }
    }
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(modal.right() - pad - 168, btn_y, 168, 68),
        "Close",
        ButtonStyle::Hairline,
        24.0,
        Action::CloseOverlay,
    );
}

/// Clean paper keyboard sheet for live library search.
fn draw_search_sheet(app: &mut EidolonApp) {
    let w = app.canvas.width() as i32;
    let h = app.canvas.height() as i32;
    app.canvas
        .fill_rect(Rect::new(0, h - 756, w as u32, 756), theme::PAPER);
    let sheet = Rect::new(36, h - 736, (w - 72) as u32, 704);
    ui::paper_sheet(&mut app.canvas, sheet);
    app.hits.push(HitTarget {
        rect: Rect::new(0, h - 756, w as u32, 756),
        action: Action::Noop,
    });

    let input_r = Rect::new(sheet.x + 36, sheet.y + 30, sheet.w - 364, 68);
    app.canvas.fill_rect(input_r, theme::PAPER_TINT);
    app.canvas.draw_hline(
        input_r.x,
        input_r.bottom() - 2,
        input_r.w,
        2,
        theme::INK,
    );
    let in_catalog = app.screen == Screen::Addons;
    let active_q = if in_catalog {
        &app.catalog_query
    } else {
        &app.filter.query
    };
    let shown = if active_q.is_empty() {
        if in_catalog {
            "Search this catalog…".to_string()
        } else {
            "Search by title or author…".to_string()
        }
    } else {
        format!("{active_q}|")
    };
    let is_empty = active_q.is_empty();
    app.atlas.draw_text_ellipsis_ex(
        &mut app.canvas,
        &shown,
        input_r.x + 20,
        input_r.y + 18,
        input_r.w as i32 - 40,
        SERIF,
        if is_empty {
            FontWeight::Italic
        } else {
            FontWeight::Regular
        },
        30.0,
        if is_empty { theme::SLATE } else { theme::INK },
    );

    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(input_r.right() + 16, sheet.y + 30, 128, 68),
        "Clear",
        ButtonStyle::Hairline,
        22.0,
        Action::SearchClear,
    );
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(sheet.right() - 164, sheet.y + 30, 128, 68),
        if in_catalog { "Go" } else { "Done" },
        ButtonStyle::Ink,
        22.0,
        if in_catalog {
            Action::AddonsSearchCatalog
        } else {
            Action::CloseOverlay
        },
    );

    let rows = ["qwertyuiop", "asdfghjkl", "zxcvbnm"];
    let mut ky = sheet.y + 132;
    for (r_idx, keys) in rows.iter().enumerate() {
        let key_w = 114;
        let gap = 10;
        let row_w = (keys.len() as i32) * key_w + ((keys.len() as i32) - 1) * gap;
        let mut kx = sheet.x + (sheet.w as i32 - row_w) / 2;
        for ch in keys.chars() {
            let kr = Rect::new(kx, ky, key_w as u32, 102);
            let label = ch.to_string();
            ui::button(
                &mut app.canvas,
                &mut app.atlas,
                &mut app.hits,
                kr,
                &label,
                ButtonStyle::Hairline,
                28.0,
                Action::SearchKey(ch),
            );
            kx += key_w + gap;
        }
        if r_idx == 2 {
            ui::button(
                &mut app.canvas,
                &mut app.atlas,
                &mut app.hits,
                Rect::new(kx + 8, ky, 154, 102),
                "Delete",
                ButtonStyle::Tinted,
                23.0,
                Action::SearchBackspace,
            );
        }
        ky += 120;
    }

    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(sheet.x + 320, ky + 6, sheet.w - 640, 88),
        "Space",
        ButtonStyle::Hairline,
        24.0,
        Action::SearchKey(' '),
    );
}

/// Fine graph-paper journal Notes Studio: slim single-line page folio & pen tray
/// leaving ~86% of the 1440×1920 screen as uninterrupted stationery paper.
fn draw_notes_studio(app: &mut EidolonApp) {
    let w = app.canvas.width() as i32;
    let h = app.canvas.height() as i32;
    let bar_y = HEADER_H + 14;
    let bar_h = 56u32;

    // Left: big quiet tabular page number + active notebook serif title + switchers
    let page_num = format!("{:02}", app.active_note_page + 1);
    app.atlas.draw_text_ex(
        &mut app.canvas,
        &page_num,
        MARGIN_X,
        bar_y + 4,
        NUM,
        FontWeight::Bold,
        42.0,
        theme::INK,
        TextAlign::Left,
    );

    let nb_title = app
        .active_notebook()
        .map(|n| n.title.clone())
        .unwrap_or_else(|| "Daily Notes".to_string());
    let title_r = Rect::new(MARGIN_X + 68, bar_y, 210, bar_h);
    app.atlas.draw_text_ellipsis_ex(
        &mut app.canvas,
        &nb_title,
        title_r.x,
        bar_y + 10,
        title_r.w as i32,
        SERIF,
        FontWeight::Bold,
        32.0,
        theme::INK,
    );
    app.hits.push(HitTarget {
        rect: title_r,
        action: Action::OpenNotebookPicker,
    });

    // Subtle page & notebook controls
    let total_pages = app.active_notebook().map(|n| n.page_count).unwrap_or(1);
    let mut px = title_r.right() + 10;
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(px, bar_y + 6, 44, 44),
        "‹",
        ButtonStyle::Hairline,
        24.0,
        Action::NotesPrevPage,
    );
    px += 50;
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(px, bar_y + 6, 44, 44),
        "›",
        ButtonStyle::Hairline,
        24.0,
        Action::NotesNextPage,
    );
    px += 50;
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(px, bar_y + 6, 64, 44),
        &format!("+/{total_pages}"),
        ButtonStyle::Hairline,
        19.0,
        Action::NotesAddPage,
    );

    // Right: quiet ink tool markers + template + Undo / Redo / Clear / SVG
    let svg_r = Rect::new(w - MARGIN_X - 68, bar_y + 6, 68, 44);
    let clr_r = Rect::new(svg_r.x - 6 - 72, bar_y + 6, 72, 44);
    let redo_r = Rect::new(clr_r.x - 6 - 70, bar_y + 6, 70, 44);
    let undo_r = Rect::new(redo_r.x - 6 - 70, bar_y + 6, 70, 44);
    let tmpl = app
        .active_notebook()
        .map(|n| n.template)
        .unwrap_or(PageTemplate::Grid);
    let tmpl_r = Rect::new(undo_r.x - 10 - 94, bar_y + 6, 94, 44);

    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        tmpl_r,
        tmpl.label(),
        ButtonStyle::Tinted,
        20.0,
        Action::NotesCycleTemplate,
    );
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        undo_r,
        "Undo",
        ButtonStyle::Hairline,
        19.0,
        Action::NotesUndo,
    );
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        redo_r,
        "Redo",
        if app.notes_redo_stack.is_empty() {
            ButtonStyle::Tinted
        } else {
            ButtonStyle::Hairline
        },
        19.0,
        Action::NotesRedo,
    );
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        clr_r,
        "Clear",
        ButtonStyle::Hairline,
        19.0,
        Action::NotesClearPage,
    );
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        svg_r,
        "SVG",
        ButtonStyle::Hairline,
        19.0,
        Action::NotesExportSvg,
    );

    let mut tx = tmpl_r.x - 14;
    for tool in PenTool::ALL.into_iter().rev() {
        let tw = 80;
        tx -= tw;
        ui::marker_item(
            &mut app.canvas,
            &mut app.atlas,
            &mut app.hits,
            Rect::new(tx, bar_y + 4, tw as u32, 48),
            tool.label(),
            app.active_pen_tool == tool,
            20.0,
            Action::NotesSelectTool(tool),
        );
    }

    // Open fine-stationery paper surface
    let pad_y = bar_y + bar_h as i32 + 16;
    let pad_h = (h - pad_y - 54).max(400) as u32;
    let pad_r = Rect::new(MARGIN_X, pad_y, (w - MARGIN_X * 2) as u32, pad_h);
    app.sketch_rect = pad_r;

    draw_template(&mut app.canvas, pad_r, tmpl);
    if tmpl == PageTemplate::DayLog {
        draw_daylog_annotations(&mut app.canvas, &mut app.atlas, pad_r);
    }
    for stroke in &app.active_note_strokes {
        render_stroke(&mut app.canvas, pad_r, stroke);
    }

    draw_notes_footer(app);
}

/// Quiet typographic hour markers (`06 .. 22`) and section whispers for the Day-Log sheet.
fn draw_daylog_annotations(canvas: &mut eidolon_gfx::Canvas, atlas: &mut eidolon_gfx::FontAtlas, rect: Rect) {
    let step = 44;
    let gutter_x = rect.x + step * 3;
    let focus_y = rect.y + step * 3;
    let footer_y = rect.bottom() - step * 4;
    let date = local_almanac_date();

    let header_stamp = format!(
        "{}, {} {} {}",
        date.weekday_full, date.day, date.month_short, date.year
    );
    atlas.draw_text_ex(
        canvas,
        &header_stamp,
        rect.x + 22,
        rect.y + 18,
        SERIF,
        FontWeight::Italic,
        22.0,
        theme::SLATE,
        TextAlign::Left,
    );
    atlas.draw_text_ex(
        canvas,
        "FOCUS",
        rect.right() - 22,
        rect.y + 22,
        NUM,
        FontWeight::Regular,
        15.0,
        theme::GRAPHITE,
        TextAlign::Right,
    );

    let mut hour = 6u32;
    let mut ty = focus_y + step * 2;
    while ty < footer_y - step && hour <= 24 {
        let lbl = format!("{hour:02}:00");
        atlas.draw_text_ex(
            canvas,
            &lbl,
            gutter_x - 16,
            ty - 10,
            NUM,
            FontWeight::Regular,
            16.0,
            theme::GRAPHITE,
            TextAlign::Right,
        );
        ty += step * 3;
        hour += 2;
    }

    atlas.draw_text_ex(
        canvas,
        "NOTES & REFLECTION",
        rect.x + 22,
        footer_y + 14,
        NUM,
        FontWeight::Regular,
        15.0,
        theme::GRAPHITE,
        TextAlign::Left,
    );
}

/// Redraw only the quiet 42px bottom colophon strip in Notes Studio so pen-up
/// updates the stroke counter without disturbing the graph paper.
pub fn draw_notes_footer(app: &mut EidolonApp) -> Rect {
    let w = app.canvas.width() as i32;
    let h = app.canvas.height() as i32;
    let footer_r = Rect::new(MARGIN_X, h - 44, (w - MARGIN_X * 2) as u32, 40);
    app.canvas.fill_rect(footer_r, theme::PAPER);
    let n = app.active_note_strokes.len();
    let noun = if n == 1 { "stroke" } else { "strokes" };
    let date = local_almanac_date();
    let status = format!(
        "{} {:02} {}  ·  {}  ·  {} {}",
        date.weekday_short, date.day, date.month_short, app.notes_status, n, noun
    );
    app.atlas.draw_text_ellipsis_ex(
        &mut app.canvas,
        &status,
        MARGIN_X,
        h - 40,
        w - MARGIN_X * 2,
        SERIF,
        FontWeight::Italic,
        20.0,
        theme::SLATE,
    );
    footer_r
}

/// Printed bookshop ledger for OPDS 1.2 & Stremio-style manifest catalogs.
fn draw_catalogs(app: &mut EidolonApp) {
    let w = app.canvas.width() as i32;
    let h = app.canvas.height() as i32;
    let y0 = HEADER_H + 24;
    let usable_w = (w - MARGIN_X * 2) as u32;

    if let Some(feed_title) = app.active_catalog_title.clone() {
        ui::button(
            &mut app.canvas,
            &mut app.atlas,
            &mut app.hits,
            Rect::new(MARGIN_X, y0, 170, 50),
            "‹ Sources",
            ButtonStyle::Hairline,
            22.0,
            Action::AddonsBackToProviders,
        );
        let search_r = Rect::new(w - MARGIN_X - 156, y0, 156, 50);
        ui::button(
            &mut app.canvas,
            &mut app.atlas,
            &mut app.hits,
            search_r,
            if app.catalog_query.is_empty() {
                "Search"
            } else {
                "Search *"
            },
            if app.catalog_query.is_empty() {
                ButtonStyle::Hairline
            } else {
                ButtonStyle::Ink
            },
            21.0,
            Action::OpenSearch,
        );
        app.atlas.draw_text_ellipsis_ex(
            &mut app.canvas,
            &feed_title,
            MARGIN_X + 194,
            y0 + 6,
            (search_r.x - 16 - (MARGIN_X + 194)).max(200),
            SERIF,
            FontWeight::Bold,
            34.0,
            theme::INK,
        );

        let list_top = y0 + 80;
        ui::rule(&mut app.canvas, MARGIN_X, list_top, usable_w);

        let items = app.catalog_items.clone();
        let mut cy = list_top;
        for (idx, item) in items.iter().take(7).enumerate() {
            let row_h = 204;
            let r = Rect::new(MARGIN_X, cy, usable_w, row_h as u32);

            app.atlas.draw_text_ellipsis_ex(
                &mut app.canvas,
                &item.title,
                r.x,
                r.y + 24,
                r.w as i32 - 220,
                SERIF,
                FontWeight::Bold,
                32.0,
                theme::INK,
            );
            let byline = format!(
                "{}  ·  {}",
                item.author,
                item.format.to_ascii_lowercase()
            );
            app.atlas.draw_text_ellipsis_ex(
                &mut app.canvas,
                &byline,
                r.x,
                r.y + 70,
                r.w as i32 - 220,
                SERIF,
                FontWeight::Italic,
                24.0,
                theme::SLATE,
            );
            app.atlas.draw_text_wrapped_ex(
                &mut app.canvas,
                &item.summary,
                r.x,
                r.y + 112,
                r.w as i32 - 230,
                32,
                2,
                SANS,
                FontWeight::Regular,
                22.0,
                theme::CHARCOAL,
            );

            let has_dl = item.download_url.is_some();
            let has_nav = item.nav_url.is_some();
            let (btn_lbl, btn_style, btn_act) = if has_dl {
                ("Download", ButtonStyle::Ink, Action::AddonsDownloadItem(idx))
            } else if has_nav {
                (
                    "Volumes ›",
                    ButtonStyle::Hairline,
                    Action::AddonsOpenSubCatalog(idx),
                )
            } else {
                (
                    "Unavailable",
                    ButtonStyle::Tinted,
                    Action::AddonsDownloadItem(idx),
                )
            };
            ui::button(
                &mut app.canvas,
                &mut app.atlas,
                &mut app.hits,
                Rect::new(r.right() - 172, r.y + 66, 172, 60),
                btn_lbl,
                btn_style,
                22.0,
                btn_act,
            );
            ui::rule(&mut app.canvas, MARGIN_X, r.bottom() - 1, usable_w);
            cy += row_h;
        }
    } else {
        app.atlas.draw_text_ex(
            &mut app.canvas,
            "Catalog Sources",
            MARGIN_X,
            y0,
            SERIF,
            FontWeight::Bold,
            36.0,
            theme::INK,
            TextAlign::Left,
        );
        ui::button(
            &mut app.canvas,
            &mut app.atlas,
            &mut app.hits,
            Rect::new(w - MARGIN_X - 210, y0, 210, 50),
            "Sample Catalog",
            ButtonStyle::Hairline,
            22.0,
            Action::AddonsLoadDemoCatalog,
        );
        app.atlas.draw_text_ex(
            &mut app.canvas,
            "OPDS 1.2 feeds and custom manifest.json endpoints configured in addons.json.",
            MARGIN_X,
            y0 + 54,
            SERIF,
            FontWeight::Italic,
            25.0,
            theme::SLATE,
            TextAlign::Left,
        );

        let list_top = y0 + 110;
        ui::rule(&mut app.canvas, MARGIN_X, list_top, usable_w);

        let providers = app.addons_registry.providers.clone();
        let mut cy = list_top;
        for (idx, p) in providers.iter().take(6).enumerate() {
            let row_h = 212;
            let r = Rect::new(MARGIN_X, cy, usable_w, row_h as u32);

            app.atlas.draw_text_ellipsis_ex(
                &mut app.canvas,
                &p.name,
                r.x,
                r.y + 26,
                r.w as i32 - 220,
                SERIF,
                FontWeight::Bold,
                32.0,
                theme::INK,
            );
            let tag = format!("{}  ·  {}", p.kind.label().to_ascii_lowercase(), p.url);
            app.atlas.draw_text_ellipsis_ex(
                &mut app.canvas,
                &tag,
                r.x,
                r.y + 74,
                r.w as i32 - 220,
                NUM,
                FontWeight::Regular,
                19.0,
                theme::GRAPHITE,
            );
            app.atlas.draw_text_wrapped_ex(
                &mut app.canvas,
                &p.description,
                r.x,
                r.y + 114,
                r.w as i32 - 220,
                34,
                2,
                SANS,
                FontWeight::Regular,
                23.0,
                theme::CHARCOAL,
            );

            ui::button(
                &mut app.canvas,
                &mut app.atlas,
                &mut app.hits,
                Rect::new(r.right() - 168, r.y + 74, 168, 60),
                "Browse",
                ButtonStyle::Hairline,
                23.0,
                Action::AddonsBrowseProvider(idx),
            );
            ui::rule(&mut app.canvas, MARGIN_X, r.bottom() - 1, usable_w);
            cy += row_h;
        }
    }

    app.atlas.draw_text_ellipsis_ex(
        &mut app.canvas,
        &app.addons_status,
        MARGIN_X,
        h - 46,
        w - MARGIN_X * 2,
        SERIF,
        FontWeight::Italic,
        21.0,
        theme::SLATE,
    );
}

/// Calm editorial hardware diagnostics, waveform specimen & touch crosshair check.
fn draw_tools_screen(app: &mut EidolonApp) {
    let w = app.canvas.width() as i32;
    let y0 = HEADER_H + 24;
    let usable_w = (w - MARGIN_X * 2) as u32;

    app.atlas.draw_text_ex(
        &mut app.canvas,
        "Display & Input Specimen",
        MARGIN_X,
        y0,
        SERIF,
        FontWeight::Bold,
        36.0,
        theme::INK,
        TextAlign::Left,
    );

    let info_y = y0 + 58;
    let mut lines = vec![format!(
        "{}  ·  {}×{} at {} dpi  ·  {}",
        app.device_info.model,
        app.device_info.width,
        app.device_info.height,
        app.device_info.dpi,
        app.device_info.backend
    )];
    if app.input_probe.is_empty() {
        lines.push("Input: virtual simulator touch, buttons, and stylus".to_string());
    } else {
        for dev in app.input_probe.iter().take(4) {
            lines.push(dev.clone());
        }
    }
    for (i, line) in lines.iter().enumerate() {
        app.atlas.draw_text_ellipsis_ex(
            &mut app.canvas,
            line,
            MARGIN_X,
            info_y + (i as i32) * 36,
            usable_w as i32,
            NUM,
            FontWeight::Regular,
            19.0,
            theme::SLATE,
        );
    }

    // Waveform trigger row
    let btn_y = info_y + 196;
    let gap = 16;
    let bw = ((usable_w as i32 - gap * 3) / 4) as u32;
    let modes = [
        ("A2 Fast", RefreshMode::FastA2),
        ("DU Mono", RefreshMode::FastDu),
        ("GL16 Gray", RefreshMode::PartialGray),
        ("GC16 Flash", RefreshMode::FullClear),
    ];
    for (i, (label, mode)) in modes.into_iter().enumerate() {
        ui::button(
            &mut app.canvas,
            &mut app.atlas,
            &mut app.hits,
            Rect::new(MARGIN_X + (i as i32) * (bw as i32 + gap), btn_y, bw, 64),
            label,
            ButtonStyle::Hairline,
            23.0,
            Action::BenchRefresh(mode),
        );
    }

    render_bench_patch(app);
    render_bench_telemetry(app);

    app.sketch_rect = Rect::new(MARGIN_X, 1210, usable_w, 640);
    draw_calibration_pad(app);
}

pub fn render_bench_patch(app: &mut EidolonApp) -> Rect {
    let w = app.canvas.width() as i32;
    let patch = Rect::new(MARGIN_X, 650, (w - MARGIN_X * 2) as u32, 310);
    let bg = if app.bench_toggle {
        theme::CHARCOAL
    } else {
        theme::PAPER
    };
    let fg = if app.bench_toggle {
        theme::PAPER
    } else {
        theme::INK
    };
    app.canvas.fill_rect(patch, bg);
    app.canvas.stroke_rect(patch, 1, theme::INK);

    let title = format!("Waveform specimen · pass {}", app.bench_counter);
    app.atlas.draw_text_ex(
        &mut app.canvas,
        &title,
        patch.x + 28,
        patch.y + 28,
        SERIF,
        FontWeight::Bold,
        32.0,
        fg,
        TextAlign::Left,
    );
    app.atlas.draw_text_ex(
        &mut app.canvas,
        "Tap any waveform above to compare refresh speed and 16-level tonal clarity.",
        patch.x + 28,
        patch.y + 76,
        SERIF,
        FontWeight::Italic,
        24.0,
        fg,
        TextAlign::Left,
    );

    let ramp_y = patch.y + 144;
    let ramp_w = (patch.w as i32 - 56) / 16;
    for i in 0..16 {
        let level = ((i as u8) << 4) | (i as u8);
        let sw = Rect::new(patch.x + 28 + i * ramp_w, ramp_y, ramp_w as u32, 124);
        app.canvas.fill_rect(sw, level);
        app.canvas.stroke_rect(sw, 1, theme::HAIRLINE);
    }
    patch
}

pub fn render_bench_telemetry(app: &mut EidolonApp) -> Rect {
    let w = app.canvas.width() as i32;
    let bar = Rect::new(MARGIN_X, 992, (w - MARGIN_X * 2) as u32, 92);
    app.canvas.fill_rect(bar, theme::PAPER_TINT);
    app.canvas.stroke_rect(bar, 1, theme::HAIRLINE);
    app.atlas.draw_text_ellipsis_ex(
        &mut app.canvas,
        &app.last_event_text,
        bar.x + 22,
        bar.y + 16,
        bar.w as i32 - 44,
        SANS,
        FontWeight::Bold,
        23.0,
        theme::INK,
    );
    let refresh_line = match app.last_refresh {
        Some(r) => format!(
            "Last flush: {}  ({}×{} at {},{})  {:.1} ms",
            r.mode.label(),
            r.region.w,
            r.region.h,
            r.region.x,
            r.region.y,
            r.duration.as_secs_f64() * 1000.0
        ),
        None => "Last flush: initial frame".to_string(),
    };
    app.atlas.draw_text_ellipsis_ex(
        &mut app.canvas,
        &refresh_line,
        bar.x + 22,
        bar.y + 52,
        bar.w as i32 - 44,
        NUM,
        FontWeight::Regular,
        19.0,
        theme::SLATE,
    );
    bar
}

fn draw_calibration_pad(app: &mut EidolonApp) {
    let r = app.sketch_rect;
    app.atlas.draw_text_ex(
        &mut app.canvas,
        "Touch & Stylus Accuracy Pad",
        r.x,
        r.y - 54,
        SERIF,
        FontWeight::Bold,
        28.0,
        theme::INK,
        TextAlign::Left,
    );
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(r.right() - 140, r.y - 62, 140, 48),
        "Clear",
        ButtonStyle::Hairline,
        21.0,
        Action::ClearSketch,
    );

    draw_template(&mut app.canvas, r, PageTemplate::Grid);

    for seg in &app.sketch_strokes {
        let gray = if seg.erase { theme::PAPER } else { theme::INK };
        app.canvas
            .draw_line(seg.x0, seg.y0, seg.x1, seg.y1, seg.width, gray);
    }

    // Crisp calibration crosshair at last touch coordinate inside pad
    if let Some((lx, ly)) = app.last_touch_pos {
        if r.contains(lx, ly) {
            app.canvas.draw_hline(lx - 24, ly, 49, 2, theme::INK);
            app.canvas.draw_vline(lx, ly - 24, 49, 2, theme::INK);
        }
    }
}

/// Desk-worthy printed-almanac Book-Cover Sleep Screen.
fn draw_sleep_screen(app: &mut EidolonApp) {
    let w = app.canvas.width() as i32;
    let h = app.canvas.height() as i32;
    let date = local_almanac_date();
    let style = app.settings.sleep_style;

    // Full-bleed high-resolution 300 PPI book cover mode with a quiet bottom colophon card
    if style == SleepStyle::FullCover {
        if let Some(book) = app.sleep_cover_book() {
            if let Some(hd) = app.sleep_hd_cover_for(&book, w as u32, h as u32) {
                app.canvas.blit_gray8_scaled(
                    Rect::new(0, 0, w as u32, h as u32),
                    hd.width,
                    hd.height,
                    &hd.pixels,
                );
                // Crisp floating paper colophon pill anchored at the bottom
                let card_w = (w - 160).min(1120) as u32;
                let card_h = 158u32;
                let card = Rect::new((w - card_w as i32) / 2, h - card_h as i32 - 56, card_w, card_h);
                ui::paper_sheet(&mut app.canvas, card);
                app.atlas.draw_text_ellipsis_ex(
                    &mut app.canvas,
                    &book.title,
                    card.x + 36,
                    card.y + 24,
                    card.w as i32 - 72,
                    SERIF,
                    FontWeight::Bold,
                    34.0,
                    theme::INK,
                );
                let pct = (book.progress * 100.0).round() as u32;
                let sub = format!("{}  ·  {}% read", book.author, pct);
                app.atlas.draw_text_ellipsis_ex(
                    &mut app.canvas,
                    &sub,
                    card.x + 36,
                    card.y + 72,
                    card.w as i32 - 220,
                    SERIF,
                    FontWeight::Italic,
                    24.0,
                    theme::SLATE,
                );
                app.atlas.draw_text_ex(
                    &mut app.canvas,
                    "ASLEEP",
                    card.right() - 36,
                    card.y + 76,
                    NUM,
                    FontWeight::Regular,
                    18.0,
                    theme::GRAPHITE,
                    TextAlign::Right,
                );
                ui::progress_thread(
                    &mut app.canvas,
                    Rect::new(card.x + 36, card.bottom() - 28, card.w - 72, 3),
                    book.progress,
                );
                return;
            }
        }
    }

    // Open printmaker corner registration ticks (quiet breathing frame)
    ui::corner_ticks(
        &mut app.canvas,
        Rect::new(48, 48, (w - 96) as u32, (h - 96) as u32),
        36,
        theme::GRAPHITE,
    );

    // Top almanac date header
    let top_date = format!(
        "{}  ·  {:02} {} {}",
        date.weekday_full.to_ascii_uppercase(),
        date.day,
        date.month_short,
        date.year
    );
    app.atlas.draw_text_ex(
        &mut app.canvas,
        &top_date,
        w / 2,
        102,
        NUM,
        FontWeight::Regular,
        20.0,
        theme::GRAPHITE,
        TextAlign::Center,
    );
    ui::rule(&mut app.canvas, w / 2 - 90, 140, 180);

    if style == SleepStyle::FramedCover {
        if let Some(book) = app.sleep_cover_book() {
            let cw = 680u32;
            let ch = 960u32;
            let cover_r = Rect::new((w - cw as i32) / 2, 212, cw, ch);
            if let Some(hd) = app.sleep_hd_cover_for(&book, cw, ch) {
                ui::book_edge_shadow(&mut app.canvas, cover_r);
                app.canvas
                    .blit_gray8_scaled(cover_r, hd.width, hd.height, &hd.pixels);
                app.canvas.stroke_rect(cover_r, 1, theme::CHARCOAL);
            } else {
                draw_book_cover(app, &book, cover_r);
            }

            let title_max = (w - 180).max(600);
            let title_w = app
                .atlas
                .measure_width_ex(&book.title, SERIF, FontWeight::Bold, 44.0)
                .min(title_max);
            app.atlas.draw_text_ellipsis_ex(
                &mut app.canvas,
                &book.title,
                (w - title_w) / 2,
                cover_r.bottom() + 56,
                title_max,
                SERIF,
                FontWeight::Bold,
                44.0,
                theme::INK,
            );
            app.atlas.draw_text_ex(
                &mut app.canvas,
                &book.author,
                w / 2,
                cover_r.bottom() + 118,
                SERIF,
                FontWeight::Italic,
                30.0,
                theme::SLATE,
                TextAlign::Center,
            );

            let bar_w = 340u32;
            ui::progress_thread(
                &mut app.canvas,
                Rect::new((w - bar_w as i32) / 2, cover_r.bottom() + 184, bar_w, 3),
                book.progress,
            );

            let prog = format!("{}% read", (book.progress * 100.0).round() as u32);
            app.atlas.draw_text_ex(
                &mut app.canvas,
                &prog,
                w / 2,
                cover_r.bottom() + 204,
                NUM,
                FontWeight::Regular,
                21.0,
                theme::GRAPHITE,
                TextAlign::Center,
            );
            draw_sleep_rest_footer(app, w, h);
            return;
        }
    }

    // Minimal typography almanac card (or fallback when library is empty)
    let day_str = format!("{:02}", date.day);
    app.atlas.draw_text_ex(
        &mut app.canvas,
        &day_str,
        w / 2,
        h / 2 - 220,
        NUM,
        FontWeight::Bold,
        148.0,
        theme::INK,
        TextAlign::Center,
    );
    ui::double_rule(&mut app.canvas, w / 2 - 140, h / 2 - 42, 280);
    if let Some(book) = app.sleep_cover_book() {
        let title_max = (w - 220).max(600);
        let title_w = app
            .atlas
            .measure_width_ex(&book.title, SERIF, FontWeight::Bold, 42.0)
            .min(title_max);
        app.atlas.draw_text_ellipsis_ex(
            &mut app.canvas,
            &book.title,
            (w - title_w) / 2,
            h / 2 + 8,
            title_max,
            SERIF,
            FontWeight::Bold,
            42.0,
            theme::INK,
        );
        app.atlas.draw_text_ex(
            &mut app.canvas,
            &book.author,
            w / 2,
            h / 2 + 68,
            SERIF,
            FontWeight::Italic,
            28.0,
            theme::SLATE,
            TextAlign::Center,
        );
        let bar_w = 260u32;
        ui::progress_thread(
            &mut app.canvas,
            Rect::new((w - bar_w as i32) / 2, h / 2 + 124, bar_w, 3),
            book.progress,
        );
        let pct = (book.progress * 100.0).round() as u32;
        app.atlas.draw_text_ex(
            &mut app.canvas,
            &format!("{pct}% read"),
            w / 2,
            h / 2 + 144,
            NUM,
            FontWeight::Regular,
            20.0,
            theme::GRAPHITE,
            TextAlign::Center,
        );
    } else {
        app.atlas.draw_text_ex(
            &mut app.canvas,
            "Eidolon",
            w / 2,
            h / 2 + 16,
            SERIF,
            FontWeight::Bold,
            56.0,
            theme::INK,
            TextAlign::Center,
        );
    }
    draw_sleep_rest_footer(app, w, h);
}

fn draw_sleep_rest_footer(app: &mut EidolonApp, w: i32, h: i32) {
    let rest_line = format!(
        "Resting  ·  {}  ·  press power to wake",
        local_time_hhmm()
    );
    app.atlas.draw_text_ex(
        &mut app.canvas,
        &rest_line,
        w / 2,
        h - 116,
        SERIF,
        FontWeight::Italic,
        24.0,
        theme::GRAPHITE,
        TextAlign::Center,
    );
}

fn draw_reader_screen(app: &mut EidolonApp) {
    let w = app.canvas.width();
    let h = app.canvas.height();

    if let Some(ref page) = app.reader_page {
        app.canvas.blit_gray8(0, 0, w, h, &page.pixels);
    }

    // Replay persisted inline stylus margin annotations directly on top of the page.
    let full_page = Rect::new(0, 0, w, h);
    for stroke in &app.reader_page_annotations {
        render_stroke(&mut app.canvas, full_page, stroke);
    }

    // Subtle paper-ribbon bookmark marker in top-right corner when bookmarked.
    if app.is_current_page_bookmarked() && app.overlay == Overlay::None {
        let rx = w as i32 - 96;
        let rw = 26i32;
        let rh = 48i32;
        app.canvas.fill_rect(Rect::new(rx, 0, rw as u32, rh as u32), theme::INK);
        // Crisp V-notch at ribbon base
        for dy in 0..12 {
            let inset = 12 - dy;
            let nx = rx + inset;
            let nw = (rw - inset * 2).max(0) as u32;
            if nw > 0 {
                app.canvas
                    .fill_rect(Rect::new(nx, rh - 1 - dy, nw, 1), theme::PAPER);
            }
        }
    }

    // True Night Reading Mode: invert page into calm deep-black paper with crisp silver-white ink.
    if app.settings.night_mode {
        app.canvas.invert_rect(full_page);
    }

    let is_manga_rtl = app
        .reader
        .as_ref()
        .map(|s| s.kind == ReaderKind::Manga && s.manga_options().rtl)
        .unwrap_or(false);

    let third = w / 3;
    let left_action = if is_manga_rtl {
        Action::NextPage
    } else {
        Action::PrevPage
    };
    let right_action = if is_manga_rtl {
        Action::PrevPage
    } else {
        Action::NextPage
    };

    app.hits.push(HitTarget {
        rect: Rect::new(0, 0, third, h),
        action: left_action,
    });
    app.hits.push(HitTarget {
        rect: Rect::new(third as i32, 0, third, h),
        action: Action::ToggleReaderHud,
    });
    app.hits.push(HitTarget {
        rect: Rect::new((third * 2) as i32, 0, w - third * 2, h),
        action: right_action,
    });
}

fn draw_reader_hud(app: &mut EidolonApp) {
    let Some(ref session) = app.reader else {
        return;
    };
    let w = app.canvas.width() as i32;
    let h = app.canvas.height() as i32;
    let kind = session.kind;
    let title = session.title.clone();
    let chapter = app
        .reader_page
        .as_ref()
        .map(|p| p.chapter_label.clone())
        .unwrap_or_default();
    let cur_page = session.current_page;
    let total_pages = session.total_pages().max(1);

    // Slim top paper strip
    let top_r = Rect::new(0, 0, w as u32, 112);
    app.canvas.fill_rect(top_r, theme::PAPER);
    ui::ink_rule(&mut app.canvas, 0, top_r.bottom() - 2, w as u32);
    app.hits.push(HitTarget {
        rect: top_r,
        action: Action::Noop,
    });

    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(36, 24, 168, 60),
        "‹ Library",
        ButtonStyle::Hairline,
        23.0,
        Action::CloseReader,
    );
    let is_bookmarked = app.is_current_page_bookmarked();
    let flash_r = Rect::new(w - 36 - 118, 24, 118, 60);
    let toc_r = Rect::new(flash_r.x - 12 - 144, 24, 144, 60);
    let bm_r = Rect::new(toc_r.x - 12 - 144, 24, 144, 60);

    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        flash_r,
        "Flash",
        ButtonStyle::Hairline,
        22.0,
        Action::FullRefresh,
    );
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        toc_r,
        "Contents",
        ButtonStyle::Ink,
        22.0,
        Action::OpenReaderToc,
    );
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        bm_r,
        if is_bookmarked { "Saved" } else { "Bookmark" },
        if is_bookmarked {
            ButtonStyle::Tinted
        } else {
            ButtonStyle::Hairline
        },
        22.0,
        Action::ToggleBookmark,
    );

    let title_x = 228;
    let title_max = (bm_r.x - 20 - title_x).max(160);
    app.atlas.draw_text_ellipsis_ex(
        &mut app.canvas,
        &title,
        title_x,
        22,
        title_max,
        SERIF,
        FontWeight::Bold,
        30.0,
        theme::INK,
    );
    app.atlas.draw_text_ellipsis_ex(
        &mut app.canvas,
        &chapter,
        title_x,
        62,
        title_max,
        SERIF,
        FontWeight::Italic,
        22.0,
        theme::SLATE,
    );

    // Slim bottom stationery controls strip
    let bot_h = 310u32;
    let bot_r = Rect::new(0, h - bot_h as i32, w as u32, bot_h);
    app.canvas.fill_rect(bot_r, theme::PAPER);
    app.hits.push(HitTarget {
        rect: bot_r,
        action: Action::Noop,
    });
    ui::ink_rule(&mut app.canvas, 0, bot_r.y, w as u32);

    let pct = (((cur_page + 1) as f32 / total_pages as f32) * 100.0).round() as u32;
    let remaining_pages = total_pages.saturating_sub(cur_page + 1);
    let secs_per_page = if app.reading_stats.avg_secs_per_page > 1.0 {
        app.reading_stats.avg_secs_per_page
    } else if kind == ReaderKind::Manga {
        12.0
    } else {
        40.0
    };
    let eta_mins = ((remaining_pages as f32 * secs_per_page) / 60.0).round() as u32;
    let eta_str = if remaining_pages == 0 {
        "final page".to_string()
    } else if eta_mins < 1 {
        "<1 min left".to_string()
    } else if eta_mins < 60 {
        format!("~{eta_mins} min left")
    } else {
        format!("~{}h {}m left", eta_mins / 60, eta_mins % 60)
    };
    let pg_label = format!(
        "Page {} of {}  ·  {}%  ·  {}  ·  {}",
        cur_page + 1,
        total_pages,
        pct,
        eta_str,
        local_time_hhmm()
    );
    app.atlas.draw_text_ex(
        &mut app.canvas,
        &pg_label,
        MARGIN_X,
        bot_r.y + 26,
        NUM,
        FontWeight::Regular,
        22.0,
        theme::INK,
        TextAlign::Left,
    );
    let has_ink = !app.reader_page_annotations.is_empty();
    let hide_r = Rect::new(w - MARGIN_X - 110, bot_r.y + 18, 110, 44);
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        hide_r,
        "Hide",
        ButtonStyle::Quiet,
        22.0,
        Action::CloseOverlay,
    );
    let mut right_edge = hide_r.x;
    if app.next_volume_book.is_some() {
        let nv_w = 152u32;
        let nv_r = Rect::new(right_edge - 14 - nv_w as i32, bot_r.y + 18, nv_w, 44);
        ui::button(
            &mut app.canvas,
            &mut app.atlas,
            &mut app.hits,
            nv_r,
            "Next Vol ›",
            if remaining_pages == 0 {
                ButtonStyle::Ink
            } else {
                ButtonStyle::Hairline
            },
            21.0,
            Action::OpenNextVolume,
        );
        right_edge = nv_r.x;
    }
    if has_ink {
        ui::button(
            &mut app.canvas,
            &mut app.atlas,
            &mut app.hits,
            Rect::new(right_edge - 14 - 146, bot_r.y + 18, 146, 44),
            "Clear Ink",
            ButtonStyle::Hairline,
            21.0,
            Action::ClearReaderAnnotations,
        );
    }

    let nav_y = bot_r.y + 80;
    let btn_w = 112u32;
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(MARGIN_X, nav_y, btn_w, 56),
        "−10",
        ButtonStyle::Hairline,
        22.0,
        Action::ReaderJumpDelta(-10),
    );
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(MARGIN_X + btn_w as i32 + 12, nav_y, btn_w, 56),
        "‹ Prev",
        ButtonStyle::Hairline,
        22.0,
        Action::PrevPage,
    );
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(w - MARGIN_X - btn_w as i32, nav_y, btn_w, 56),
        "+10",
        ButtonStyle::Hairline,
        22.0,
        Action::ReaderJumpDelta(10),
    );
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(w - MARGIN_X - (btn_w as i32) * 2 - 12, nav_y, btn_w, 56),
        "Next ›",
        ButtonStyle::Hairline,
        22.0,
        Action::NextPage,
    );
    let track_x = MARGIN_X + (btn_w as i32) * 2 + 32;
    let track_w = (w - MARGIN_X - (btn_w as i32) * 2 - 32 - track_x).max(120) as u32;
    ui::progress_thread(
        &mut app.canvas,
        Rect::new(track_x, nav_y + 26, track_w, 4),
        (cur_page + 1) as f32 / total_pages as f32,
    );

    ui::rule(
        &mut app.canvas,
        MARGIN_X,
        nav_y + 78,
        (w - MARGIN_X * 2) as u32,
    );

    let ctrl_y = nav_y + 100;
    match kind {
        ReaderKind::Text => {
            let font_sz = app.reader_prefs.font_size.round() as i32;
            let margin = app.reader_prefs.margin_x;
            let font_name = app.atlas.font_display_name(app.reader_prefs.font_family);
            ui::button(
                &mut app.canvas,
                &mut app.atlas,
                &mut app.hits,
                Rect::new(MARGIN_X, ctrl_y, 110, 62),
                "A−",
                ButtonStyle::Hairline,
                25.0,
                Action::ReaderFontDelta(-4),
            );
            app.atlas.draw_text_ex(
                &mut app.canvas,
                &format!("{font_sz}pt"),
                MARGIN_X + 162,
                ctrl_y + 18,
                NUM,
                FontWeight::Regular,
                21.0,
                theme::SLATE,
                TextAlign::Center,
            );
            ui::button(
                &mut app.canvas,
                &mut app.atlas,
                &mut app.hits,
                Rect::new(MARGIN_X + 214, ctrl_y, 110, 62),
                "A+",
                ButtonStyle::Hairline,
                25.0,
                Action::ReaderFontDelta(4),
            );
            ui::button(
                &mut app.canvas,
                &mut app.atlas,
                &mut app.hits,
                Rect::new(MARGIN_X + 344, ctrl_y, 260, 62),
                &format!("Font: {font_name}"),
                ButtonStyle::Hairline,
                21.0,
                Action::ReaderCycleFont,
            );
            ui::button(
                &mut app.canvas,
                &mut app.atlas,
                &mut app.hits,
                Rect::new(MARGIN_X + 622, ctrl_y, 200, 62),
                &format!("Margins: {margin}"),
                ButtonStyle::Hairline,
                21.0,
                Action::ReaderCycleMargin,
            );
            ui::button(
                &mut app.canvas,
                &mut app.atlas,
                &mut app.hits,
                Rect::new(MARGIN_X + 838, ctrl_y, 170, 62),
                if app.settings.night_mode {
                    "Night: On"
                } else {
                    "Night: Off"
                },
                if app.settings.night_mode {
                    ButtonStyle::Ink
                } else {
                    ButtonStyle::Hairline
                },
                21.0,
                Action::ToggleNightMode,
            );
            ui::button(
                &mut app.canvas,
                &mut app.atlas,
                &mut app.hits,
                Rect::new(w - MARGIN_X - 204, ctrl_y, 204, 62),
                "Light & Sleep",
                ButtonStyle::Tinted,
                21.0,
                Action::ToggleQuickDrawer,
            );
        }
        ReaderKind::Manga => {
            let opts = app.manga_opts;
            let gap = 12;
            let cw = ((w - MARGIN_X * 2 - gap * 5) / 6) as u32;
            ui::button(
                &mut app.canvas,
                &mut app.atlas,
                &mut app.hits,
                Rect::new(MARGIN_X, ctrl_y, cw, 62),
                if opts.auto_crop { "Crop: On" } else { "Crop: Off" },
                if opts.auto_crop {
                    ButtonStyle::Ink
                } else {
                    ButtonStyle::Hairline
                },
                20.0,
                Action::MangaToggleCrop,
            );
            ui::button(
                &mut app.canvas,
                &mut app.atlas,
                &mut app.hits,
                Rect::new(MARGIN_X + (cw as i32 + gap), ctrl_y, cw, 62),
                if opts.split_spreads {
                    "Split: On"
                } else {
                    "Split: Off"
                },
                if opts.split_spreads {
                    ButtonStyle::Ink
                } else {
                    ButtonStyle::Hairline
                },
                20.0,
                Action::MangaToggleSplit,
            );
            ui::button(
                &mut app.canvas,
                &mut app.atlas,
                &mut app.hits,
                Rect::new(MARGIN_X + (cw as i32 + gap) * 2, ctrl_y, cw, 62),
                if opts.rtl { "Order: RTL" } else { "Order: LTR" },
                ButtonStyle::Hairline,
                20.0,
                Action::MangaToggleRtl,
            );
            ui::button(
                &mut app.canvas,
                &mut app.atlas,
                &mut app.hits,
                Rect::new(MARGIN_X + (cw as i32 + gap) * 3, ctrl_y, cw, 62),
                if opts.dither == eidolon_reader::DitherMode::Atkinson1Bit {
                    "1-bit Crisp"
                } else {
                    "16-gray"
                },
                ButtonStyle::Hairline,
                20.0,
                Action::MangaToggleDither,
            );
            ui::button(
                &mut app.canvas,
                &mut app.atlas,
                &mut app.hits,
                Rect::new(MARGIN_X + (cw as i32 + gap) * 4, ctrl_y, cw, 62),
                &format!("Gamma {:.1}", opts.gamma),
                ButtonStyle::Hairline,
                20.0,
                Action::MangaGammaDelta(2),
            );
            let flash_n = app.settings.manga_flash_every.max(1);
            ui::button(
                &mut app.canvas,
                &mut app.atlas,
                &mut app.hits,
                Rect::new(MARGIN_X + (cw as i32 + gap) * 5, ctrl_y, cw, 62),
                &format!("Clear: {flash_n}p"),
                if flash_n == 1 {
                    ButtonStyle::Ink
                } else {
                    ButtonStyle::Hairline
                },
                20.0,
                Action::MangaCycleFlash,
            );
        }
    }
}

fn draw_reader_toc(app: &mut EidolonApp) {
    let Some(ref session) = app.reader else {
        return;
    };
    let h = app.canvas.height() as i32;
    let toc = session.toc();
    let cur_page = session.current_page;
    let show_bm = app.toc_show_bookmarks;
    let bookmarks = app.reader_bookmarks.clone();

    let drawer = Rect::new(40, 40, 860, (h - 80) as u32);
    ui::paper_sheet(&mut app.canvas, drawer);
    app.hits.push(HitTarget {
        rect: drawer,
        action: Action::Noop,
    });

    let pad = 44;
    app.atlas.draw_text_ex(
        &mut app.canvas,
        "Contents",
        drawer.x + pad,
        drawer.y + 36,
        SERIF,
        FontWeight::Bold,
        38.0,
        theme::INK,
        TextAlign::Left,
    );
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(drawer.right() - pad - 128, drawer.y + 30, 128, 52),
        "Close",
        ButtonStyle::Hairline,
        22.0,
        Action::CloseOverlay,
    );

    // Quiet stationery tab markers: Chapters | Bookmarks
    let tab_y = drawer.y + 100;
    ui::marker_item(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(drawer.x + pad, tab_y, 160, 44),
        "Chapters",
        !show_bm,
        22.0,
        Action::SetTocBookmarksTab(false),
    );
    let bm_tab_label = if bookmarks.is_empty() {
        "Bookmarks".to_string()
    } else {
        format!("Bookmarks ({})", bookmarks.len())
    };
    ui::marker_item(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(drawer.x + pad + 180, tab_y, 220, 44),
        &bm_tab_label,
        show_bm,
        22.0,
        Action::SetTocBookmarksTab(true),
    );
    ui::rule(
        &mut app.canvas,
        drawer.x + pad,
        tab_y + 54,
        drawer.w - (pad * 2) as u32,
    );

    let mut y = tab_y + 72;
    if show_bm {
        if bookmarks.is_empty() {
            app.atlas.draw_text_ex(
                &mut app.canvas,
                "No bookmarks yet — tap Bookmark in the reader bar to save a page.",
                drawer.x + pad,
                y + 24,
                SERIF,
                FontWeight::Italic,
                24.0,
                theme::SLATE,
                TextAlign::Left,
            );
        } else {
            for bm in bookmarks.iter().take(15) {
                let row = Rect::new(drawer.x + pad, y, drawer.w - (pad * 2) as u32, 86);
                let active = cur_page == bm.page as usize;
                if active {
                    app.canvas
                        .fill_rect(Rect::new(row.x, row.y + 36, 6, 6), theme::INK);
                }
                let title = if bm.label.is_empty() {
                    format!("Page {}", bm.page + 1)
                } else {
                    bm.label.clone()
                };
                app.atlas.draw_text_ellipsis_ex(
                    &mut app.canvas,
                    &title,
                    row.x + 22,
                    row.y + 24,
                    row.w as i32 - 140,
                    SERIF,
                    if active {
                        FontWeight::Bold
                    } else {
                        FontWeight::Regular
                    },
                    27.0,
                    theme::INK,
                );
                let pg = format!("p. {}", bm.page + 1);
                app.atlas.draw_text_ex(
                    &mut app.canvas,
                    &pg,
                    row.right(),
                    row.y + 28,
                    NUM,
                    FontWeight::Regular,
                    21.0,
                    theme::SLATE,
                    TextAlign::Right,
                );
                ui::rule(&mut app.canvas, row.x, row.bottom() - 1, row.w);
                app.hits.push(HitTarget {
                    rect: row,
                    action: Action::JumpToPage(bm.page as usize),
                });
                y += 88;
            }
        }
    } else {
        let active_idx = toc.iter().rposition(|e| cur_page >= e.start_page);
        for (idx, entry) in toc.iter().take(15).enumerate() {
            let row = Rect::new(drawer.x + pad, y, drawer.w - (pad * 2) as u32, 86);
            let active = active_idx == Some(idx);
            if active {
                app.canvas
                    .fill_rect(Rect::new(row.x, row.y + 36, 6, 6), theme::INK);
            }
            app.atlas.draw_text_ellipsis_ex(
                &mut app.canvas,
                &entry.title,
                row.x + 22,
                row.y + 24,
                row.w as i32 - 140,
                SERIF,
                if active {
                    FontWeight::Bold
                } else {
                    FontWeight::Regular
                },
                28.0,
                theme::INK,
            );
            let pg = format!("{}", entry.start_page + 1);
            app.atlas.draw_text_ex(
                &mut app.canvas,
                &pg,
                row.right(),
                row.y + 28,
                NUM,
                FontWeight::Regular,
                21.0,
                theme::SLATE,
                TextAlign::Right,
            );
            ui::rule(&mut app.canvas, row.x, row.bottom() - 1, row.w);
            app.hits.push(HitTarget {
                rect: row,
                action: Action::JumpToPage(entry.start_page),
            });
            y += 88;
        }
    }
}

/// Quiet vellum sheet for switching notebooks or starting a new one in Notes Studio.
fn draw_notebook_picker(app: &mut EidolonApp) {
    let w = app.canvas.width() as i32;
    let notebooks = app.notebooks.clone();
    let visible = notebooks.len().min(8);
    let sheet_h = (250 + visible * 88).min(1100) as u32;
    let sheet = Rect::new(180, 260, (w - 360) as u32, sheet_h);
    ui::paper_sheet(&mut app.canvas, sheet);
    app.hits.push(HitTarget {
        rect: sheet,
        action: Action::Noop,
    });

    let pad = 44;
    app.atlas.draw_text_ex(
        &mut app.canvas,
        "Notebooks",
        sheet.x + pad,
        sheet.y + 34,
        SERIF,
        FontWeight::Bold,
        36.0,
        theme::INK,
        TextAlign::Left,
    );
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(sheet.right() - pad - 128, sheet.y + 28, 128, 52),
        "Close",
        ButtonStyle::Hairline,
        22.0,
        Action::CloseOverlay,
    );
    ui::rule(
        &mut app.canvas,
        sheet.x + pad,
        sheet.y + 102,
        sheet.w - (pad * 2) as u32,
    );

    let mut y = sheet.y + 118;
    for (idx, nb) in notebooks.iter().take(8).enumerate() {
        let row = Rect::new(sheet.x + pad, y, sheet.w - (pad * 2) as u32, 82);
        let active = idx == app.active_notebook_idx;
        if active {
            app.canvas
                .fill_rect(Rect::new(row.x, row.y + 34, 6, 6), theme::INK);
        }
        app.atlas.draw_text_ellipsis_ex(
            &mut app.canvas,
            &nb.title,
            row.x + 22,
            row.y + 22,
            row.w as i32 - 260,
            SERIF,
            if active {
                FontWeight::Bold
            } else {
                FontWeight::Regular
            },
            28.0,
            theme::INK,
        );
        let meta = format!("{}  ·  {} p.", nb.template.label(), nb.page_count);
        app.atlas.draw_text_ex(
            &mut app.canvas,
            &meta,
            row.right(),
            row.y + 26,
            NUM,
            FontWeight::Regular,
            20.0,
            theme::SLATE,
            TextAlign::Right,
        );
        ui::rule(&mut app.canvas, row.x, row.bottom() - 1, row.w);
        app.hits.push(HitTarget {
            rect: row,
            action: Action::NotesSelectNotebook(idx),
        });
        y += 86;
    }

    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(sheet.x + pad, sheet.bottom() - 96, 260, 58),
        "+ New Notebook",
        ButtonStyle::Ink,
        23.0,
        Action::NotesNewNotebook,
    );
}

/// Calm Paper & Ink "Computer Detected" prompt shown when a USB cable is plugged in.
fn draw_usb_prompt(app: &mut EidolonApp) {
    let w = app.canvas.width() as i32;
    let h = app.canvas.height() as i32;
    let sheet_w = 820u32;
    let sheet_h = 380u32;
    let sheet = Rect::new(
        (w - sheet_w as i32) / 2,
        (h - sheet_h as i32) / 2 - 40,
        sheet_w,
        sheet_h,
    );
    ui::paper_sheet(&mut app.canvas, sheet);
    app.hits.push(HitTarget {
        rect: sheet,
        action: Action::Noop,
    });

    let pad = 52;
    app.atlas.draw_text_ex(
        &mut app.canvas,
        "Computer Detected",
        sheet.x + pad,
        sheet.y + 46,
        SERIF,
        FontWeight::Bold,
        40.0,
        theme::INK,
        TextAlign::Left,
    );
    ui::rule(
        &mut app.canvas,
        sheet.x + pad,
        sheet.y + 114,
        sheet.w - (pad * 2) as u32,
    );
    app.atlas.draw_text_wrapped_ex(
        &mut app.canvas,
        "Connect your Kobo Sage over USB to manage books or deploy updates. Eidolon will resume automatically once you eject and unplug.",
        sheet.x + pad,
        sheet.y + 142,
        sheet.w as i32 - pad * 2,
        36,
        3,
        SERIF,
        FontWeight::Italic,
        25.0,
        theme::SLATE,
    );

    let btn_y = sheet.bottom() - 108;
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(sheet.x + pad, btn_y, 260, 64),
        "Connect",
        ButtonStyle::Ink,
        25.0,
        Action::StartUsbMode,
    );
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(sheet.right() - pad - 200, btn_y, 200, 64),
        "Cancel",
        ButtonStyle::Hairline,
        24.0,
        Action::DismissUsbPrompt,
    );
}

/// Full-screen quiet stationery notice displayed while USB Mass Storage is mounted on the host PC.
fn draw_usb_connected_screen(app: &mut EidolonApp) {
    let w = app.canvas.width() as i32;
    let h = app.canvas.height() as i32;

    app.canvas
        .stroke_rect(Rect::new(40, 40, (w - 80) as u32, (h - 80) as u32), 1, theme::HAIRLINE);

    let cy = h / 2 - 120;
    app.atlas.draw_text_ex(
        &mut app.canvas,
        "Eidolon",
        w / 2,
        cy - 90,
        SERIF,
        FontWeight::Bold,
        34.0,
        theme::SLATE,
        TextAlign::Center,
    );
    app.atlas.draw_text_ex(
        &mut app.canvas,
        "Connected via USB",
        w / 2,
        cy,
        SERIF,
        FontWeight::Bold,
        54.0,
        theme::INK,
        TextAlign::Center,
    );
    ui::rule(&mut app.canvas, w / 2 - 160, cy + 88, 320);
    app.atlas.draw_text_ex(
        &mut app.canvas,
        "Your library is mounted on your computer as KOBOeReader.",
        w / 2,
        cy + 124,
        SERIF,
        FontWeight::Italic,
        28.0,
        theme::SLATE,
        TextAlign::Center,
    );
    app.atlas.draw_text_ex(
        &mut app.canvas,
        "Eject KOBOeReader and unplug the cable to return to Eidolon.",
        w / 2,
        cy + 172,
        SANS,
        FontWeight::Regular,
        23.0,
        theme::GRAPHITE,
        TextAlign::Center,
    );
}

/// Crisp high-contrast B&W Paper & Ink indicator strip shown while sliding
/// the left edge (Frontlight) or right edge (Warmth). Designed strictly in
/// pure black/white so `FastA2` updates it cleanly in ~100ms with zero flash.
pub fn draw_edge_swipe_toast(app: &mut EidolonApp, kind: EdgeSwipeKind, value: u8) -> Rect {
    let w = app.canvas.width() as i32;
    let tw = 400u32;
    let th = 72u32;
    let r = Rect::new((w - tw as i32) / 2, 24, tw, th);

    app.canvas.fill_rect(r, theme::PAPER);
    app.canvas.stroke_rect(r, 2, theme::INK);

    let label = match kind {
        EdgeSwipeKind::Brightness => "Frontlight",
        EdgeSwipeKind::Warmth => "Warmth",
    };
    app.atlas.draw_text_ex(
        &mut app.canvas,
        label,
        r.x + 24,
        r.y + 18,
        SERIF,
        FontWeight::Bold,
        26.0,
        theme::INK,
        TextAlign::Left,
    );
    app.atlas.draw_text_ex(
        &mut app.canvas,
        &format!("{value}%"),
        r.right() - 24,
        r.y + 20,
        NUM,
        FontWeight::Bold,
        24.0,
        theme::INK,
        TextAlign::Right,
    );

    // Pure black/white progress thread along the bottom of the toast
    let bar_x = r.x + 24;
    let bar_y = r.bottom() - 14;
    let bar_w = r.w - 48;
    app.canvas
        .stroke_rect(Rect::new(bar_x, bar_y, bar_w, 6), 1, theme::INK);
    let fill_w = ((u32::from(value.min(100)) * bar_w) / 100).min(bar_w);
    if fill_w > 0 {
        app.canvas
            .fill_rect(Rect::new(bar_x, bar_y, fill_w, 6), theme::INK);
    }

    r
}

/// Quiet local 24-hour clock string (`HH:MM`) using POSIX `localtime_r` (zero dependencies).
fn local_time_hhmm() -> String {
    #[cfg(unix)]
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        if !libc::localtime_r(&now, &mut tm).is_null() {
            return format!("{:02}:{:02}", tm.tm_hour, tm.tm_min);
        }
    }
    "00:00".to_string()
}

struct AlmanacDate {
    day: u32,
    month_short: &'static str,
    weekday_short: &'static str,
    weekday_full: &'static str,
    year: i32,
}

fn local_almanac_date() -> AlmanacDate {
    const MONTHS: [&str; 12] = [
        "JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC",
    ];
    const WDAYS_SHORT: [&str; 7] = ["SUN", "MON", "TUE", "WED", "THU", "FRI", "SAT"];
    const WDAYS_FULL: [&str; 7] = [
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
    ];
    #[cfg(unix)]
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        if !libc::localtime_r(&now, &mut tm).is_null() {
            let m = (tm.tm_mon as usize).min(11);
            let w = (tm.tm_wday as usize).min(6);
            return AlmanacDate {
                day: tm.tm_mday.max(1) as u32,
                month_short: MONTHS[m],
                weekday_short: WDAYS_SHORT[w],
                weekday_full: WDAYS_FULL[w],
                year: tm.tm_year + 1900,
            };
        }
    }
    AlmanacDate {
        day: 1,
        month_short: "JAN",
        weekday_short: "THU",
        weekday_full: "Thursday",
        year: 2026,
    }
}
