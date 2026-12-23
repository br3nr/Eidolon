//! Crisp, high-contrast 1440×1920 e-ink renderer for Eidolon Phase 0 & 1.

use eidolon_gfx::{color, FontWeight, TextAlign};
use eidolon_hal::{Rect, RefreshMode};
use eidolon_library::{BookFormat, BookRecord, ShelfKind};

use crate::state::{Action, EidolonApp, HitTarget, LibraryViewMode, Overlay, Screen};

const MARGIN_X: i32 = 48;
const STATUS_H: i32 = 84;
const TABS_Y: i32 = STATUS_H;
const TABS_H: i32 = 88;
const CONTENT_Y: i32 = TABS_Y + TABS_H;
const FOOTER_H: i32 = 124;

pub fn render_app(app: &mut EidolonApp, mode: RefreshMode) {
    app.hits.clear();
    let w = app.canvas.width() as i32;
    let h = app.canvas.height() as i32;

    app.canvas.fill_rect(Rect::new(0, 0, w as u32, h as u32), color::WHITE);

    draw_status_bar(app);
    draw_nav_tabs(app);

    match app.screen {
        Screen::Library => draw_library(app),
        Screen::Notes => draw_notes_preview(app),
        Screen::Addons => draw_addons_preview(app),
        Screen::Bench => draw_bench_screen(app),
    }

    match app.overlay.clone() {
        Overlay::None => {}
        Overlay::QuickDrawer => draw_quick_drawer(app),
        Overlay::BookDetail(idx) => draw_book_detail(app, idx),
        Overlay::Search => draw_search_overlay(app),
    }

    app.canvas.mark_full_dirty(mode);
}

fn draw_status_bar(app: &mut EidolonApp) {
    let w = app.canvas.width() as i32;
    app.canvas
        .fill_rect(Rect::new(0, 0, w as u32, STATUS_H as u32), color::WHITE);
    app.canvas
        .draw_hline(0, STATUS_H - 2, w as u32, 2, color::BLACK);

    // Left wordmark
    app.atlas.draw_text(
        &mut app.canvas,
        "EIDOLON",
        MARGIN_X,
        24,
        FontWeight::Bold,
        36.0,
        color::BLACK,
        TextAlign::Left,
    );

    let count_badge = if app.scanning {
        format!("{} items  •  Scanning...", app.books.len())
    } else {
        format!("{} items", app.books.len())
    };
    app.atlas.draw_text(
        &mut app.canvas,
        &count_badge,
        MARGIN_X + 188,
        29,
        FontWeight::Regular,
        26.0,
        color::DARK_GRAY,
        TextAlign::Left,
    );

    // Right status indicators + Quick button
    let quick_rect = Rect::new(w - MARGIN_X - 180, 14, 180, 56);
    let quick_active = app.overlay == Overlay::QuickDrawer;
    draw_pill_button(app, quick_rect, "Quick", quick_active, Action::ToggleQuickDrawer);

    let refresh_rect = Rect::new(quick_rect.x - 128, 14, 112, 56);
    draw_pill_button(app, refresh_rect, "Flash", false, Action::FullRefresh);

    let status_text = format!(
        "{}  |  Light {}%  |  Bat {}%{}",
        if app.system_status.wifi_enabled { "WiFi ON" } else { "WiFi OFF" },
        app.system_status.frontlight_brightness,
        app.system_status.battery_percent,
        if app.system_status.charging { "+" } else { "" },
    );
    app.atlas.draw_text(
        &mut app.canvas,
        &status_text,
        refresh_rect.x - 28,
        28,
        FontWeight::Regular,
        25.0,
        color::CHARCOAL,
        TextAlign::Right,
    );
}

fn draw_nav_tabs(app: &mut EidolonApp) {
    let w = app.canvas.width() as i32;
    app.canvas
        .fill_rect(Rect::new(0, TABS_Y, w as u32, TABS_H as u32), color::SOFT_WHITE);
    app.canvas
        .draw_hline(0, TABS_Y + TABS_H - 2, w as u32, 2, color::BORDER_GRAY);

    let tab_count = Screen::ALL.len() as i32;
    let tab_w = (w - MARGIN_X * 2) / tab_count;
    for (idx, screen) in Screen::ALL.into_iter().enumerate() {
        let rx = MARGIN_X + (idx as i32) * tab_w;
        let rect = Rect::new(rx, TABS_Y, tab_w as u32, TABS_H as u32);
        let active = app.screen == screen;
        if active {
            app.canvas.fill_rect(Rect::new(rx, TABS_Y, tab_w as u32, TABS_H as u32), color::WHITE);
            app.canvas.fill_rect(Rect::new(rx + 12, TABS_Y + TABS_H - 6, (tab_w - 24) as u32, 6), color::BLACK);
        }
        app.atlas.draw_text(
            &mut app.canvas,
            screen.label(),
            rx + tab_w / 2,
            TABS_Y + 26,
            if active { FontWeight::Bold } else { FontWeight::Regular },
            30.0,
            if active { color::BLACK } else { color::DARK_GRAY },
            TextAlign::Center,
        );
        app.hits.push(HitTarget {
            rect,
            action: Action::SwitchScreen(screen),
        });
    }
}

fn draw_library(app: &mut EidolonApp) {
    let w = app.canvas.width() as i32;
    let h = app.canvas.height() as i32;

    // Toolbar row: Shelf pills on left, Search / Sort / Grid-List on right
    let bar_y = CONTENT_Y + 22;
    let bar_h = 66u32;
    let shelves = [ShelfKind::All, ShelfKind::Reading, ShelfKind::Books, ShelfKind::Manga];
    let mut sx = MARGIN_X;
    for shelf in shelves {
        let pw = 148u32;
        let r = Rect::new(sx, bar_y, pw, bar_h);
        let active = app.filter.shelf.unwrap_or(ShelfKind::All) == shelf;
        draw_pill_button(app, r, shelf.label(), active, Action::SelectShelf(shelf));
        sx += pw as i32 + 16;
    }

    // Right controls
    let view_label = match app.view_mode {
        LibraryViewMode::Grid => "View: Grid",
        LibraryViewMode::List => "View: List",
    };
    let view_r = Rect::new(w - MARGIN_X - 184, bar_y, 184, bar_h);
    draw_pill_button(app, view_r, view_label, false, Action::ToggleViewMode);

    let sort_label = format!("Sort: {}", app.filter.sort.label());
    let sort_r = Rect::new(view_r.x - 16 - 208, bar_y, 208, bar_h);
    draw_pill_button(app, sort_r, &sort_label, false, Action::CycleSort);

    let search_label = if app.filter.query.is_empty() {
        "Search".to_string()
    } else {
        format!("Q: {}", app.filter.query)
    };
    let search_r = Rect::new(sort_r.x - 16 - 196, bar_y, 196, bar_h);
    draw_pill_button(
        app,
        search_r,
        &search_label,
        !app.filter.query.is_empty(),
        Action::OpenSearch,
    );

    let body_top = bar_y + bar_h as i32 + 28;
    let footer_y = h - FOOTER_H;
    let body_h = (footer_y - body_top - 16).max(200);

    let per_page = app.items_per_page();
    let start = app.page * per_page;
    let end = (start + per_page).min(app.books.len());

    if app.books.is_empty() {
        let empty_r = Rect::new(MARGIN_X, body_top + 180, (w - MARGIN_X * 2) as u32, 220);
        app.canvas.stroke_rounded_rect(empty_r, 16, 2, color::BORDER_GRAY);
        app.atlas.draw_text(
            &mut app.canvas,
            "No books match this filter",
            w / 2,
            empty_r.y + 64,
            FontWeight::Bold,
            34.0,
            color::BLACK,
            TextAlign::Center,
        );
        app.atlas.draw_text(
            &mut app.canvas,
            "Drop EPUB, CBZ, or PDF files onto your Kobo Sage or clear the search query.",
            w / 2,
            empty_r.y + 124,
            FontWeight::Regular,
            26.0,
            color::DARK_GRAY,
            TextAlign::Center,
        );
    } else {
        match app.view_mode {
            LibraryViewMode::Grid => draw_book_grid(app, start, end, body_top, body_h),
            LibraryViewMode::List => draw_book_list(app, start, end, body_top, body_h),
        }
    }

    draw_pagination_footer(app, footer_y);
}

fn draw_book_grid(app: &mut EidolonApp, start: usize, end: usize, body_top: i32, body_h: i32) {
    let w = app.canvas.width() as i32;
    let cols = 3;
    let rows = 2;
    let gap_x = 36;
    let gap_y = 32;
    let usable_w = w - MARGIN_X * 2;
    let card_w = (usable_w - gap_x * (cols - 1)) / cols;
    let card_h = (body_h - gap_y * (rows - 1)) / rows;

    let slice: Vec<BookRecord> = app.books[start..end].to_vec();
    for (slot, book) in slice.iter().enumerate() {
        let col = (slot as i32) % cols;
        let row = (slot as i32) / cols;
        let x = MARGIN_X + col * (card_w + gap_x);
        let y = body_top + row * (card_h + gap_y);
        let card = Rect::new(x, y, card_w as u32, card_h as u32);

        app.canvas.fill_rounded_rect(card, 14, color::WHITE);
        app.canvas.stroke_rounded_rect(card, 14, 2, color::BLACK);

        // Cover area
        let pad = 20;
        let cover_w = (card_w - pad * 2) as u32;
        let cover_h = (card_h - 210).max(240) as u32;
        let cover_r = Rect::new(x + pad, y + pad, cover_w, cover_h);
        draw_book_cover(app, book, cover_r);

        // Title & author
        let text_y = cover_r.bottom() + 16;
        app.atlas.draw_text_wrapped(
            &mut app.canvas,
            &book.title,
            x + pad,
            text_y,
            card_w - pad * 2,
            34,
            2,
            FontWeight::Bold,
            27.0,
            color::BLACK,
        );

        app.atlas.draw_text_ellipsis(
            &mut app.canvas,
            &book.author,
            x + pad,
            text_y + 76,
            card_w - pad * 2,
            FontWeight::Regular,
            22.0,
            color::DARK_GRAY,
        );

        // Progress bar at bottom of card
        let bar_y = card.bottom() - 34;
        let bar_w = (card_w - pad * 2 - 74).max(80) as u32;
        draw_progress_bar(app, Rect::new(x + pad, bar_y + 8, bar_w, 10), book.progress);
        let pct = format!("{}%", (book.progress * 100.0).round() as u32);
        app.atlas.draw_text(
            &mut app.canvas,
            &pct,
            card.right() - pad,
            bar_y - 2,
            FontWeight::Bold,
            21.0,
            color::CHARCOAL,
            TextAlign::Right,
        );

        app.hits.push(HitTarget {
            rect: card,
            action: Action::OpenBook(start + slot),
        });
    }
}

fn draw_book_list(app: &mut EidolonApp, start: usize, end: usize, body_top: i32, body_h: i32) {
    let w = app.canvas.width() as i32;
    let rows = 9;
    let gap = 14;
    let row_h = (body_h - gap * (rows - 1)) / rows;
    let usable_w = (w - MARGIN_X * 2) as u32;

    let slice: Vec<BookRecord> = app.books[start..end].to_vec();
    for (slot, book) in slice.iter().enumerate() {
        let y = body_top + (slot as i32) * (row_h + gap);
        let row_r = Rect::new(MARGIN_X, y, usable_w, row_h as u32);
        app.canvas.fill_rounded_rect(row_r, 12, color::WHITE);
        app.canvas.stroke_rounded_rect(row_r, 12, 2, color::BORDER_GRAY);

        // Mini cover swatch
        let thumb_h = (row_h - 24).max(60) as u32;
        let thumb_w = (thumb_h * 2 / 3).max(48);
        let thumb_r = Rect::new(row_r.x + 16, row_r.y + 12, thumb_w, thumb_h);
        draw_mini_cover(app, book, thumb_r);

        let tx = thumb_r.right() + 24;
        let max_tw = (row_r.right() - 280 - tx).max(200);
        app.atlas.draw_text_ellipsis(
            &mut app.canvas,
            &book.title,
            tx,
            row_r.y + 22,
            max_tw,
            FontWeight::Bold,
            30.0,
            color::BLACK,
        );
        let meta = format!(
            "{}   •   {}   •   {}",
            book.author,
            book.format.as_str(),
            if book.shelf == "manga" { "Manga" } else { "Book" }
        );
        app.atlas.draw_text_ellipsis(
            &mut app.canvas,
            &meta,
            tx,
            row_r.y + 66,
            max_tw,
            FontWeight::Regular,
            24.0,
            color::DARK_GRAY,
        );

        // Progress block on right
        let pct_text = format!("{}%", (book.progress * 100.0).round() as u32);
        app.atlas.draw_text(
            &mut app.canvas,
            &pct_text,
            row_r.right() - 24,
            row_r.y + 26,
            FontWeight::Bold,
            28.0,
            color::BLACK,
            TextAlign::Right,
        );
        draw_progress_bar(
            app,
            Rect::new(row_r.right() - 224, row_r.y + 76, 200, 12),
            book.progress,
        );

        app.hits.push(HitTarget {
            rect: row_r,
            action: Action::OpenBook(start + slot),
        });
    }
}

fn draw_book_cover(app: &mut EidolonApp, book: &BookRecord, rect: Rect) {
    if let Some(thumb) = app.thumbnail_for(book).cloned() {
        app.canvas.fill_rect(rect, color::SOFT_WHITE);
        let ox = rect.x + ((rect.w as i32 - thumb.width as i32) / 2).max(0);
        let oy = rect.y + ((rect.h as i32 - thumb.height as i32) / 2).max(0);
        app.canvas.blit_gray8(ox, oy, thumb.width, thumb.height, &thumb.pixels);
        app.canvas.stroke_rect(rect, 2, color::BLACK);
    } else {
        // Stylized high-contrast typographic cover for books without embedded art
        let bg = match book.format {
            BookFormat::Cbz => color::CHARCOAL,
            BookFormat::Pdf => color::LIGHT_GRAY,
            _ => color::SOFT_WHITE,
        };
        let fg = if bg == color::CHARCOAL { color::WHITE } else { color::BLACK };
        app.canvas.fill_rect(rect, bg);
        app.canvas.stroke_rect(rect, 2, color::BLACK);
        // Spine rule
        app.canvas.draw_vline(rect.x + 18, rect.y, rect.h, 2, fg);
        // Decorative header band
        app.canvas.fill_rect(Rect::new(rect.x + 32, rect.y + 28, rect.w - 52, 6), fg);
        app.atlas.draw_text_wrapped(
            &mut app.canvas,
            &book.title,
            rect.x + 34,
            rect.y + 62,
            rect.w as i32 - 58,
            40,
            5,
            FontWeight::Bold,
            31.0,
            fg,
        );
        app.atlas.draw_text_ellipsis(
            &mut app.canvas,
            &book.author,
            rect.x + 34,
            rect.bottom() - 88,
            rect.w as i32 - 58,
            FontWeight::Regular,
            23.0,
            fg,
        );
    }

    // Format badge in top-right corner
    let badge = Rect::new(rect.right() - 96, rect.y + 12, 84, 34);
    app.canvas.fill_rounded_rect(badge, 6, color::BLACK);
    app.atlas.draw_text(
        &mut app.canvas,
        book.format.as_str(),
        badge.x + badge.w as i32 / 2,
        badge.y + 6,
        FontWeight::Bold,
        20.0,
        color::WHITE,
        TextAlign::Center,
    );
}

fn draw_mini_cover(app: &mut EidolonApp, book: &BookRecord, rect: Rect) {
    let bg = if book.format == BookFormat::Cbz {
        color::CHARCOAL
    } else {
        color::SOFT_WHITE
    };
    let fg = if bg == color::CHARCOAL { color::WHITE } else { color::BLACK };
    app.canvas.fill_rect(rect, bg);
    app.canvas.stroke_rect(rect, 2, color::BLACK);
    app.atlas.draw_text(
        &mut app.canvas,
        book.format.as_str(),
        rect.x + rect.w as i32 / 2,
        rect.y + rect.h as i32 / 2 - 12,
        FontWeight::Bold,
        20.0,
        fg,
        TextAlign::Center,
    );
}

fn draw_pagination_footer(app: &mut EidolonApp, footer_y: i32) {
    let w = app.canvas.width() as i32;
    app.canvas.draw_hline(MARGIN_X, footer_y, (w - MARGIN_X * 2) as u32, 2, color::BORDER_GRAY);

    let prev_r = Rect::new(MARGIN_X, footer_y + 24, 210, 74);
    let next_r = Rect::new(w - MARGIN_X - 210, footer_y + 24, 210, 74);
    draw_pill_button(app, prev_r, "< Prev", false, Action::PrevPage);
    draw_pill_button(app, next_r, "Next >", false, Action::NextPage);

    let total = app.total_pages();
    let page_label = format!("Page {} of {}   •   DU/GL16 Fast Nav", app.page + 1, total);
    app.atlas.draw_text(
        &mut app.canvas,
        &page_label,
        w / 2,
        footer_y + 44,
        FontWeight::Bold,
        28.0,
        color::BLACK,
        TextAlign::Center,
    );
}

fn draw_quick_drawer(app: &mut EidolonApp) {
    let w = app.canvas.width() as i32;
    let drawer = Rect::new(MARGIN_X, STATUS_H + 16, (w - MARGIN_X * 2) as u32, 650);
    app.canvas.fill_rounded_rect(
        Rect::new(drawer.x + 8, drawer.y + 8, drawer.w, drawer.h),
        18,
        color::BORDER_GRAY,
    );
    app.canvas.fill_rounded_rect(drawer, 18, color::WHITE);
    app.canvas.stroke_rounded_rect(drawer, 18, 3, color::BLACK);

    app.atlas.draw_text(
        &mut app.canvas,
        "Quick Controls",
        drawer.x + 36,
        drawer.y + 30,
        FontWeight::Bold,
        36.0,
        color::BLACK,
        TextAlign::Left,
    );
    draw_pill_button(
        app,
        Rect::new(drawer.right() - 180, drawer.y + 24, 144, 58),
        "Close",
        true,
        Action::CloseOverlay,
    );

    // Frontlight brightness control
    draw_slider_row(
        app,
        drawer.x + 36,
        drawer.y + 124,
        drawer.w as i32 - 72,
        "Frontlight Brightness",
        app.system_status.frontlight_brightness,
        Action::AdjustBrightness(-10),
        Action::AdjustBrightness(10),
    );

    // ComfortLight warmth control
    draw_slider_row(
        app,
        drawer.x + 36,
        drawer.y + 258,
        drawer.w as i32 - 72,
        "ComfortLight Warmth",
        app.system_status.frontlight_warmth,
        Action::AdjustWarmth(-10),
        Action::AdjustWarmth(10),
    );

    // Quick action tiles
    let btn_y = drawer.y + 412;
    let gap = 24;
    let bw = ((drawer.w as i32 - 72 - gap * 3) / 4) as u32;
    let bh = 96u32;

    let wifi_label = if app.system_status.wifi_enabled { "Wi-Fi: ON" } else { "Wi-Fi: OFF" };
    draw_pill_button(
        app,
        Rect::new(drawer.x + 36, btn_y, bw, bh),
        wifi_label,
        app.system_status.wifi_enabled,
        Action::ToggleWifi,
    );
    draw_pill_button(
        app,
        Rect::new(drawer.x + 36 + (bw as i32 + gap), btn_y, bw, bh),
        "Full Flash",
        false,
        Action::FullRefresh,
    );
    draw_pill_button(
        app,
        Rect::new(drawer.x + 36 + (bw as i32 + gap) * 2, btn_y, bw, bh),
        "Sleep",
        false,
        Action::Sleep,
    );
    draw_pill_button(
        app,
        Rect::new(drawer.x + 36 + (bw as i32 + gap) * 3, btn_y, bw, bh),
        "Exit -> Nickel",
        true,
        Action::ExitToNickel,
    );

    let info = format!(
        "Device: {} ({}x{} @ {} DPI)  |  Backend: {}",
        app.device_info.model,
        app.device_info.width,
        app.device_info.height,
        app.device_info.dpi,
        app.device_info.backend
    );
    app.atlas.draw_text(
        &mut app.canvas,
        &info,
        drawer.x + 36,
        drawer.bottom() - 62,
        FontWeight::Regular,
        24.0,
        color::DARK_GRAY,
        TextAlign::Left,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_slider_row(
    app: &mut EidolonApp,
    x: i32,
    y: i32,
    width: i32,
    label: &str,
    value: u8,
    dec: Action,
    inc: Action,
) {
    let title = format!("{label}: {value}%");
    app.atlas.draw_text(
        &mut app.canvas,
        &title,
        x,
        y,
        FontWeight::Bold,
        28.0,
        color::BLACK,
        TextAlign::Left,
    );
    let ctrl_y = y + 44;
    let minus_r = Rect::new(x, ctrl_y, 96, 62);
    let plus_r = Rect::new(x + width - 96, ctrl_y, 96, 62);
    draw_pill_button(app, minus_r, "-10", false, dec);
    draw_pill_button(app, plus_r, "+10", false, inc);

    let track_x = minus_r.right() + 24;
    let track_w = (plus_r.x - 24 - track_x).max(100) as u32;
    let track_r = Rect::new(track_x, ctrl_y + 18, track_w, 26);
    draw_progress_bar(app, track_r, f32::from(value) / 100.0);
}

fn draw_book_detail(app: &mut EidolonApp, idx: usize) {
    let Some(book) = app.books.get(idx).cloned() else {
        return;
    };
    let w = app.canvas.width() as i32;
    let h = app.canvas.height() as i32;
    let modal = Rect::new(140, 420, (w - 280) as u32, (h - 920).min(860) as u32);

    app.canvas.fill_rounded_rect(
        Rect::new(modal.x + 10, modal.y + 10, modal.w, modal.h),
        20,
        color::DARK_GRAY,
    );
    app.canvas.fill_rounded_rect(modal, 20, color::WHITE);
    app.canvas.stroke_rounded_rect(modal, 20, 3, color::BLACK);

    let cover_r = Rect::new(modal.x + 48, modal.y + 52, 340, 480);
    draw_book_cover(app, &book, cover_r);

    let tx = cover_r.right() + 44;
    let tw = modal.right() - 48 - tx;
    app.atlas.draw_text_wrapped(
        &mut app.canvas,
        &book.title,
        tx,
        modal.y + 56,
        tw,
        48,
        3,
        FontWeight::Bold,
        38.0,
        color::BLACK,
    );
    app.atlas.draw_text_ellipsis(
        &mut app.canvas,
        &book.author,
        tx,
        modal.y + 216,
        tw,
        FontWeight::Regular,
        30.0,
        color::DARK_GRAY,
    );

    let details = [
        format!("Format: {}", book.format.as_str()),
        format!("Shelf: {}", book.shelf),
        format!(
            "Progress: {}% ({} / {} pages)",
            (book.progress * 100.0).round() as u32,
            book.current_page,
            book.total_pages
        ),
        format!("Size: {:.1} MB", book.file_size as f64 / (1024.0 * 1024.0)),
    ];
    for (i, line) in details.iter().enumerate() {
        app.atlas.draw_text_ellipsis(
            &mut app.canvas,
            line,
            tx,
            modal.y + 286 + (i as i32) * 44,
            tw,
            FontWeight::Regular,
            26.0,
            color::CHARCOAL,
        );
    }

    let path_str = book.path.to_string_lossy();
    app.atlas.draw_text_ellipsis(
        &mut app.canvas,
        &path_str,
        modal.x + 48,
        cover_r.bottom() + 42,
        modal.w as i32 - 96,
        FontWeight::Regular,
        22.0,
        color::MID_GRAY,
    );

    app.atlas.draw_text(
        &mut app.canvas,
        "Phase 2 Reader Engine (EPUB + KCC-style Manga) connects here next.",
        modal.x + 48,
        cover_r.bottom() + 92,
        FontWeight::Regular,
        26.0,
        color::DARK_GRAY,
        TextAlign::Left,
    );

    let close_r = Rect::new(modal.right() - 260, modal.bottom() - 120, 212, 76);
    draw_pill_button(app, close_r, "Close", true, Action::CloseOverlay);
}

fn draw_search_overlay(app: &mut EidolonApp) {
    let w = app.canvas.width() as i32;
    let h = app.canvas.height() as i32;
    // Clear footer zone cleanly so pagination buttons never peek behind the keyboard
    app.canvas
        .fill_rect(Rect::new(0, h - 776, w as u32, 776), color::WHITE);
    let sheet = Rect::new(36, h - 756, (w - 72) as u32, 728);
    app.canvas.fill_rounded_rect(
        Rect::new(sheet.x + 8, sheet.y + 8, sheet.w, sheet.h),
        18,
        color::BORDER_GRAY,
    );
    app.canvas.fill_rounded_rect(sheet, 18, color::WHITE);
    app.canvas.stroke_rounded_rect(sheet, 18, 3, color::BLACK);

    let input_r = Rect::new(sheet.x + 32, sheet.y + 28, sheet.w - 360, 76);
    app.canvas.fill_rounded_rect(input_r, 12, color::SOFT_WHITE);
    app.canvas.stroke_rounded_rect(input_r, 12, 2, color::BLACK);
    let shown = if app.filter.query.is_empty() {
        "Type title or author...".to_string()
    } else {
        format!("{}_", app.filter.query)
    };
    app.atlas.draw_text_ellipsis(
        &mut app.canvas,
        &shown,
        input_r.x + 22,
        input_r.y + 20,
        input_r.w as i32 - 44,
        FontWeight::Bold,
        32.0,
        if app.filter.query.is_empty() { color::MID_GRAY } else { color::BLACK },
    );

    draw_pill_button(
        app,
        Rect::new(input_r.right() + 16, sheet.y + 28, 136, 76),
        "Clear",
        false,
        Action::SearchClear,
    );
    draw_pill_button(
        app,
        Rect::new(sheet.right() - 168, sheet.y + 28, 136, 76),
        "Done",
        true,
        Action::CloseOverlay,
    );

    let rows = ["QWERTYUIOP", "ASDFGHJKL", "ZXCVBNM"];
    let mut ky = sheet.y + 142;
    for (r_idx, keys) in rows.iter().enumerate() {
        let key_w = 114;
        let gap = 12;
        let row_w = (keys.len() as i32) * key_w + ((keys.len() as i32) - 1) * gap;
        let mut kx = sheet.x + (sheet.w as i32 - row_w) / 2;
        for ch in keys.chars() {
            let kr = Rect::new(kx, ky, key_w as u32, 108);
            let label = ch.to_string();
            draw_pill_button(app, kr, &label, false, Action::SearchKey(ch.to_ascii_lowercase()));
            kx += key_w + gap;
        }
        if r_idx == 2 {
            let bk = Rect::new(kx + 8, ky, 160, 108);
            draw_pill_button(app, bk, "Del", false, Action::SearchBackspace);
        }
        ky += 126;
    }

    let space_r = Rect::new(sheet.x + 320, ky + 8, sheet.w - 640, 96);
    draw_pill_button(app, space_r, "Space", false, Action::SearchKey(' '));
}

fn draw_bench_screen(app: &mut EidolonApp) {
    let w = app.canvas.width() as i32;
    let y0 = CONTENT_Y + 28;

    app.atlas.draw_text(
        &mut app.canvas,
        "Phase 0 — Kobo Sage Hardware Probe & E-Ink Speed Benchmark",
        MARGIN_X,
        y0,
        FontWeight::Bold,
        34.0,
        color::BLACK,
        TextAlign::Left,
    );

    // Hardware & evdev card
    let info_r = Rect::new(MARGIN_X, y0 + 56, (w - MARGIN_X * 2) as u32, 310);
    app.canvas.fill_rounded_rect(info_r, 14, color::SOFT_WHITE);
    app.canvas.stroke_rounded_rect(info_r, 14, 2, color::BLACK);

    let mut lines = vec![
        format!(
            "Device: {}   |   Display: {}x{} @ {} DPI   |   Sunxi EPDC: {}",
            app.device_info.model,
            app.device_info.width,
            app.device_info.height,
            app.device_info.dpi,
            if app.device_info.is_sunxi { "YES" } else { "NO (sim)" }
        ),
        format!("Backend: {}", app.device_info.backend),
    ];
    if app.input_probe.is_empty() {
        lines.push("Input devices: simulator virtual touch/buttons/stylus".to_string());
    } else {
        for dev in app.input_probe.iter().take(4) {
            lines.push(format!("Input: {dev}"));
        }
    }
    for (i, line) in lines.iter().enumerate() {
        app.atlas.draw_text_ellipsis(
            &mut app.canvas,
            line,
            info_r.x + 28,
            info_r.y + 26 + (i as i32) * 44,
            info_r.w as i32 - 56,
            FontWeight::Regular,
            25.0,
            color::BLACK,
        );
    }

    // Waveform test buttons
    let btn_y = info_r.bottom() + 28;
    let gap = 20;
    let bw = ((w - MARGIN_X * 2 - gap * 3) / 4) as u32;
    let bh = 88u32;
    let modes = [
        ("Test A2", RefreshMode::FastA2),
        ("Test DU", RefreshMode::FastDu),
        ("Test GL16", RefreshMode::PartialGray),
        ("Test GC16", RefreshMode::FullClear),
    ];
    for (i, (label, mode)) in modes.into_iter().enumerate() {
        let r = Rect::new(MARGIN_X + (i as i32) * (bw as i32 + gap), btn_y, bw, bh);
        draw_pill_button(app, r, label, false, Action::BenchRefresh(mode));
    }

    render_bench_patch(app);
    render_bench_telemetry(app);
    app.sketch_rect = Rect::new(MARGIN_X, 1280, (w - MARGIN_X * 2) as u32, 560);
    draw_sketch_pad(app, "Live MPP 2.0 Stylus & Touch A2 Ink Pad (draw here)");
}

pub fn render_bench_patch(app: &mut EidolonApp) -> Rect {
    let w = app.canvas.width() as i32;
    let patch = Rect::new(MARGIN_X, 690, (w - MARGIN_X * 2) as u32, 340);
    let bg = if app.bench_toggle { color::CHARCOAL } else { color::WHITE };
    let fg = if app.bench_toggle { color::WHITE } else { color::BLACK };
    app.canvas.fill_rounded_rect(patch, 14, bg);
    app.canvas.stroke_rounded_rect(patch, 14, 3, color::BLACK);

    let title = format!("Waveform Benchmark Patch  #{}", app.bench_counter);
    app.atlas.draw_text(
        &mut app.canvas,
        &title,
        patch.x + 36,
        patch.y + 34,
        FontWeight::Bold,
        36.0,
        fg,
        TextAlign::Left,
    );
    app.atlas.draw_text(
        &mut app.canvas,
        "Tap any waveform button above to measure partial-region refresh speed & ghosting.",
        patch.x + 36,
        patch.y + 92,
        FontWeight::Regular,
        26.0,
        fg,
        TextAlign::Left,
    );

    // 16-level e-ink grayscale ramp inside the patch
    let ramp_y = patch.y + 168;
    let ramp_w = (patch.w as i32 - 72) / 16;
    for i in 0..16 {
        let level = ((i as u8) << 4) | (i as u8);
        let sw = Rect::new(patch.x + 36 + i * ramp_w, ramp_y, ramp_w as u32, 120);
        app.canvas.fill_rect(sw, level);
        app.canvas.stroke_rect(sw, 1, color::BLACK);
    }
    patch
}

pub fn render_bench_telemetry(app: &mut EidolonApp) -> Rect {
    let w = app.canvas.width() as i32;
    let bar = Rect::new(MARGIN_X, 1056, (w - MARGIN_X * 2) as u32, 110);
    app.canvas.fill_rounded_rect(bar, 12, color::SOFT_WHITE);
    app.canvas.stroke_rounded_rect(bar, 12, 2, color::BORDER_GRAY);
    app.atlas.draw_text_ellipsis(
        &mut app.canvas,
        &app.last_event_text,
        bar.x + 28,
        bar.y + 20,
        bar.w as i32 - 56,
        FontWeight::Bold,
        26.0,
        color::BLACK,
    );
    let refresh_line = match app.last_refresh {
        Some(r) => format!(
            "Last flush: {}  rect=({},{},{}x{})  elapsed={:.1} ms",
            r.mode.label(),
            r.region.x,
            r.region.y,
            r.region.w,
            r.region.h,
            r.duration.as_secs_f64() * 1000.0
        ),
        None => "Last flush: initial frame".to_string(),
    };
    app.atlas.draw_text_ellipsis(
        &mut app.canvas,
        &refresh_line,
        bar.x + 28,
        bar.y + 62,
        bar.w as i32 - 56,
        FontWeight::Regular,
        24.0,
        color::DARK_GRAY,
    );
    bar
}

fn draw_sketch_pad(app: &mut EidolonApp, heading: &str) {
    let r = app.sketch_rect;
    app.atlas.draw_text(
        &mut app.canvas,
        heading,
        r.x,
        r.y - 58,
        FontWeight::Bold,
        28.0,
        color::BLACK,
        TextAlign::Left,
    );
    draw_pill_button(
        app,
        Rect::new(r.right() - 180, r.y - 72, 180, 56),
        "Clear Pad",
        false,
        Action::ClearSketch,
    );
    app.canvas.fill_rect(r, color::WHITE);
    app.canvas.stroke_rect(r, 3, color::BLACK);

    // Subtle dot grid inside sketch pad
    let mut gy = r.y + 40;
    while gy < r.bottom() - 20 {
        let mut gx = r.x + 40;
        while gx < r.right() - 20 {
            app.canvas.fill_rect(Rect::new(gx, gy, 3, 3), color::BORDER_GRAY);
            gx += 48;
        }
        gy += 48;
    }

    for seg in &app.sketch_strokes {
        let gray = if seg.erase { color::WHITE } else { color::BLACK };
        app.canvas
            .draw_line(seg.x0, seg.y0, seg.x1, seg.y1, seg.width, gray);
    }
}

fn draw_notes_preview(app: &mut EidolonApp) {
    let w = app.canvas.width() as i32;
    let y0 = CONTENT_Y + 32;
    app.atlas.draw_text(
        &mut app.canvas,
        "Stylus Note-Taking Studio (Phase 3 Preview)",
        MARGIN_X,
        y0,
        FontWeight::Bold,
        36.0,
        color::BLACK,
        TextAlign::Left,
    );
    app.atlas.draw_text(
        &mut app.canvas,
        "Direct A2/DU stroke canvas is already live below — vector SQLite notebooks & PDF/SVG export land in Phase 3.",
        MARGIN_X,
        y0 + 54,
        FontWeight::Regular,
        25.0,
        color::DARK_GRAY,
        TextAlign::Left,
    );

    let full_pad = Rect::new(MARGIN_X, y0 + 180, (w - MARGIN_X * 2) as u32, 1460);
    app.sketch_rect = full_pad;
    draw_sketch_pad(app, "Quick Scratchpad (MPP 2.0 Stylus / Touch)");
}

fn draw_addons_preview(app: &mut EidolonApp) {
    let w = app.canvas.width() as i32;
    let y0 = CONTENT_Y + 36;
    app.atlas.draw_text(
        &mut app.canvas,
        "Catalogs & Addon Providers (Phase 4 Preview)",
        MARGIN_X,
        y0,
        FontWeight::Bold,
        36.0,
        color::BLACK,
        TextAlign::Left,
    );
    app.atlas.draw_text(
        &mut app.canvas,
        "Protocol-driven OPDS 1.2/2.0 catalogs + Stremio-style stateless HTTP manifest.json plugins.",
        MARGIN_X,
        y0 + 54,
        FontWeight::Regular,
        26.0,
        color::DARK_GRAY,
        TextAlign::Left,
    );

    let cards = [
        (
            "OPDS Catalogs (Built-in)",
            "Connect Calibre-Web, Komga, Kavita, Standard Ebooks, or Project Gutenberg feeds directly.",
            "Status: Scheduled for Phase 4",
        ),
        (
            "Eidolon HTTP Addon Protocol (manifest.json)",
            "Add any user-supplied manifest URL exposing /catalog, /search, /meta, and /download endpoints.",
            "Status: Protocol spec & sandboxed client in Phase 4",
        ),
        (
            "Auto-Import & Manga Pipeline",
            "Downloaded EPUB/CBZ/PDF files index straight into SQLite with optional KCC-style dithering & spread splitting.",
            "Status: Powered by Phase 1 Indexer + Phase 2 Manga Engine",
        ),
    ];

    for (i, (title, desc, status)) in cards.iter().enumerate() {
        let cy = y0 + 132 + (i as i32) * 240;
        let r = Rect::new(MARGIN_X, cy, (w - MARGIN_X * 2) as u32, 210);
        app.canvas.fill_rounded_rect(r, 16, color::SOFT_WHITE);
        app.canvas.stroke_rounded_rect(r, 16, 2, color::BLACK);
        app.atlas.draw_text(
            &mut app.canvas,
            title,
            r.x + 36,
            r.y + 30,
            FontWeight::Bold,
            32.0,
            color::BLACK,
            TextAlign::Left,
        );
        app.atlas.draw_text_wrapped(
            &mut app.canvas,
            desc,
            r.x + 36,
            r.y + 84,
            r.w as i32 - 72,
            36,
            2,
            FontWeight::Regular,
            26.0,
            color::CHARCOAL,
        );
        app.atlas.draw_text(
            &mut app.canvas,
            status,
            r.x + 36,
            r.bottom() - 46,
            FontWeight::Bold,
            22.0,
            color::DARK_GRAY,
            TextAlign::Left,
        );
    }
}

fn draw_pill_button(
    app: &mut EidolonApp,
    rect: Rect,
    label: &str,
    active: bool,
    action: Action,
) {
    let bg = if active { color::BLACK } else { color::WHITE };
    let fg = if active { color::WHITE } else { color::BLACK };
    app.canvas.fill_rounded_rect(rect, 12, bg);
    app.canvas.stroke_rounded_rect(rect, 12, 2, color::BLACK);
    app.atlas.draw_text(
        &mut app.canvas,
        label,
        rect.x + rect.w as i32 / 2,
        rect.y + (rect.h as i32 - 28) / 2,
        FontWeight::Bold,
        26.0,
        fg,
        TextAlign::Center,
    );
    app.hits.push(HitTarget { rect, action });
}

fn draw_progress_bar(app: &mut EidolonApp, rect: Rect, progress: f32) {
    app.canvas.fill_rounded_rect(rect, 5, color::LIGHT_GRAY);
    app.canvas.stroke_rounded_rect(rect, 5, 1, color::BLACK);
    let fill_w = ((rect.w as f32) * progress.clamp(0.0, 1.0)).round() as u32;
    if fill_w > 2 {
        app.canvas
            .fill_rounded_rect(Rect::new(rect.x, rect.y, fill_w, rect.h), 5, color::BLACK);
    }
}
