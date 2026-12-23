//! shadcn **Lyra** e-ink renderer for Eidolon (`1440×1920`, 300 PPI).
//!
//! Strict `0px` corners, JetBrains Mono UI controls/telemetry, Atkinson
//! Hyperlegible titles & reading text, crisp monochrome contrast, and explicit
//! dirty-rect waveform routing.

use eidolon_gfx::{color, FontWeight, TextAlign};
use eidolon_hal::{Rect, RefreshMode};
use eidolon_library::{BookFormat, BookRecord, ShelfKind};
use eidolon_notes::{draw_template, render_stroke, PageTemplate, PenTool};
use eidolon_reader::ReaderKind;

use crate::components::{
    self as ui,
    theme::{self, BODY_FONT, UI_FONT},
    BadgeVariant, ButtonVariant,
};
use crate::state::{Action, EidolonApp, HitTarget, LibraryViewMode, Overlay, Screen};

const MARGIN_X: i32 = 44;
const STATUS_H: i32 = 84;
const TABS_Y: i32 = STATUS_H;
const TABS_H: i32 = 84;
const CONTENT_Y: i32 = TABS_Y + TABS_H;
const FOOTER_H: i32 = 120;

pub fn render_app(app: &mut EidolonApp, mode: RefreshMode) {
    app.hits.clear();
    let w = app.canvas.width() as i32;
    let h = app.canvas.height() as i32;

    app.canvas
        .fill_rect(Rect::new(0, 0, w as u32, h as u32), theme::BACKGROUND);

    if app.screen == Screen::Reader {
        draw_reader_screen(app);
    } else {
        draw_status_bar(app);
        draw_nav_tabs(app);

        match app.screen {
            Screen::Library => draw_library(app),
            Screen::Notes => draw_notes_preview(app),
            Screen::Addons => draw_addons_preview(app),
            Screen::Bench => draw_bench_screen(app),
            Screen::Reader => unreachable!(),
        }
    }

    match app.overlay.clone() {
        Overlay::None => {}
        Overlay::QuickDrawer => draw_quick_drawer(app),
        Overlay::BookDetail(idx) => draw_book_detail(app, idx),
        Overlay::Search => draw_search_overlay(app),
        Overlay::ReaderHud => draw_reader_hud(app),
        Overlay::ReaderToc => draw_reader_toc(app),
    }

    app.canvas.mark_full_dirty(mode);
}

fn draw_status_bar(app: &mut EidolonApp) {
    let w = app.canvas.width() as i32;
    app.canvas
        .fill_rect(Rect::new(0, 0, w as u32, STATUS_H as u32), theme::BACKGROUND);
    ui::separator(&mut app.canvas, 0, STATUS_H - 2, w as u32, true);

    // Solid Lyra brand mark block
    let logo_r = Rect::new(MARGIN_X, 16, 178, 52);
    app.canvas.fill_rect(logo_r, theme::PRIMARY);
    app.atlas.draw_text_ex(
        &mut app.canvas,
        "EIDOLON",
        logo_r.x + logo_r.w as i32 / 2,
        logo_r.y + 11,
        UI_FONT,
        FontWeight::Bold,
        29.0,
        theme::PRIMARY_FOREGROUND,
        TextAlign::Center,
    );

    let count_badge = if app.scanning {
        format!("{} ITEMS / SCANNING", app.books.len())
    } else {
        format!("{} ITEMS", app.books.len())
    };
    app.atlas.draw_text_ex(
        &mut app.canvas,
        &count_badge,
        logo_r.right() + 20,
        29,
        UI_FONT,
        FontWeight::Regular,
        22.0,
        theme::MUTED_FOREGROUND,
        TextAlign::Left,
    );

    // Right controls
    let quick_rect = Rect::new(w - MARGIN_X - 168, 16, 168, 52);
    let quick_variant = if app.overlay == Overlay::QuickDrawer {
        ButtonVariant::Default
    } else {
        ButtonVariant::Outline
    };
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        quick_rect,
        "QUICK",
        quick_variant,
        23.0,
        Action::ToggleQuickDrawer,
    );

    let refresh_rect = Rect::new(quick_rect.x - 134, 16, 120, 52);
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        refresh_rect,
        "FLASH",
        ButtonVariant::Outline,
        22.0,
        Action::FullRefresh,
    );

    let status_text = format!(
        "WIFI:{}  LIT:{:02}%  BAT:{:02}%{}",
        if app.system_status.wifi_enabled { "ON" } else { "OFF" },
        app.system_status.frontlight_brightness,
        app.system_status.battery_percent,
        if app.system_status.charging { "+" } else { "" },
    );
    app.atlas.draw_text_ex(
        &mut app.canvas,
        &status_text,
        refresh_rect.x - 24,
        30,
        UI_FONT,
        FontWeight::Regular,
        21.0,
        theme::FOREGROUND,
        TextAlign::Right,
    );
}

fn draw_nav_tabs(app: &mut EidolonApp) {
    let w = app.canvas.width() as i32;
    app.canvas
        .fill_rect(Rect::new(0, TABS_Y, w as u32, TABS_H as u32), theme::MUTED);
    ui::separator(&mut app.canvas, 0, TABS_Y + TABS_H - 2, w as u32, true);

    let tab_count = Screen::ALL.len() as i32;
    let tab_w = (w - MARGIN_X * 2) / tab_count;
    for (idx, screen) in Screen::ALL.into_iter().enumerate() {
        let rx = MARGIN_X + (idx as i32) * tab_w;
        let rect = Rect::new(rx, TABS_Y, tab_w as u32, TABS_H as u32);
        let active = app.screen == screen;
        if active {
            app.canvas.fill_rect(
                Rect::new(rx, TABS_Y, tab_w as u32, TABS_H as u32 - 2),
                theme::BACKGROUND,
            );
            app.canvas
                .draw_vline(rx, TABS_Y, TABS_H as u32, 2, theme::BORDER);
            app.canvas
                .draw_vline(rx + tab_w - 2, TABS_Y, TABS_H as u32, 2, theme::BORDER);
            app.canvas.fill_rect(
                Rect::new(rx, TABS_Y + TABS_H - 8, tab_w as u32, 8),
                theme::PRIMARY,
            );
        }
        let label = screen.label().to_ascii_uppercase();
        app.atlas.draw_text_ex(
            &mut app.canvas,
            &label,
            rx + tab_w / 2,
            TABS_Y + 27,
            UI_FONT,
            if active { FontWeight::Bold } else { FontWeight::Regular },
            24.0,
            if active {
                theme::FOREGROUND
            } else {
                theme::MUTED_FOREGROUND
            },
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

    // Toolbar row: Shelf segmented triggers + Search / Sort / View
    let bar_y = CONTENT_Y + 22;
    let bar_h = 62u32;
    let shelves = [ShelfKind::All, ShelfKind::Reading, ShelfKind::Books, ShelfKind::Manga];
    let mut sx = MARGIN_X;
    for shelf in shelves {
        let pw = 148u32;
        let r = Rect::new(sx, bar_y, pw, bar_h);
        let active = app.filter.shelf.unwrap_or(ShelfKind::All) == shelf;
        let label = shelf.label().to_ascii_uppercase();
        ui::button(
            &mut app.canvas,
            &mut app.atlas,
            &mut app.hits,
            r,
            &label,
            if active { ButtonVariant::Default } else { ButtonVariant::Outline },
            21.0,
            Action::SelectShelf(shelf),
        );
        sx += pw as i32 + 12;
    }

    let view_label = match app.view_mode {
        LibraryViewMode::Grid => "VIEW:GRID",
        LibraryViewMode::List => "VIEW:LIST",
    };
    let view_r = Rect::new(w - MARGIN_X - 188, bar_y, 188, bar_h);
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        view_r,
        view_label,
        ButtonVariant::Outline,
        21.0,
        Action::ToggleViewMode,
    );

    let sort_label = format!("SORT:{}", app.filter.sort.label().to_ascii_uppercase());
    let sort_r = Rect::new(view_r.x - 12 - 216, bar_y, 216, bar_h);
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        sort_r,
        &sort_label,
        ButtonVariant::Outline,
        21.0,
        Action::CycleSort,
    );

    let search_label = if app.filter.query.is_empty() {
        "SEARCH".to_string()
    } else {
        format!("/{}", app.filter.query)
    };
    let search_r = Rect::new(sort_r.x - 12 - 196, bar_y, 196, bar_h);
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        search_r,
        &search_label,
        if app.filter.query.is_empty() {
            ButtonVariant::Outline
        } else {
            ButtonVariant::Default
        },
        21.0,
        Action::OpenSearch,
    );

    let body_top = bar_y + bar_h as i32 + 24;
    let footer_y = h - FOOTER_H;
    let body_h = (footer_y - body_top - 16).max(200);

    let per_page = app.items_per_page();
    let start = app.page * per_page;
    let end = (start + per_page).min(app.books.len());

    if app.books.is_empty() {
        let empty_r = Rect::new(MARGIN_X, body_top + 180, (w - MARGIN_X * 2) as u32, 220);
        ui::card(&mut app.canvas, empty_r, theme::MUTED, theme::BORDER, 2);
        app.atlas.draw_text_ex(
            &mut app.canvas,
            "NO MATCHING BOOKS",
            w / 2,
            empty_r.y + 64,
            UI_FONT,
            FontWeight::Bold,
            30.0,
            theme::FOREGROUND,
            TextAlign::Center,
        );
        app.atlas.draw_text_ex(
            &mut app.canvas,
            "Copy EPUB, CBZ, or PDF files to /mnt/onboard or clear your search filter.",
            w / 2,
            empty_r.y + 122,
            BODY_FONT,
            FontWeight::Regular,
            26.0,
            theme::MUTED_FOREGROUND,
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
    let gap_x = 32;
    let gap_y = 28;
    let usable_w = w - MARGIN_X * 2;
    let card_w = (usable_w - gap_x * (cols - 1)) / cols;
    let card_h = (body_h - gap_y * (rows - 1)) / rows;

    let slice: Vec<BookRecord> = app.books[start..end].to_vec();
    for (slot, book) in slice.iter().enumerate() {
        let col = (slot as i32) % cols;
        let row = (slot as i32) / cols;
        let x = MARGIN_X + col * (card_w + gap_x);
        let y = body_top + row * (card_h + gap_y);
        let card_r = Rect::new(x, y, card_w as u32, card_h as u32);

        ui::card(&mut app.canvas, card_r, theme::CARD, theme::BORDER, 2);

        let pad = 18;
        let cover_w = (card_w - pad * 2) as u32;
        let cover_h = (card_h - 210).max(240) as u32;
        let cover_r = Rect::new(x + pad, y + pad, cover_w, cover_h);
        draw_book_cover(app, book, cover_r);

        let text_y = cover_r.bottom() + 16;
        app.atlas.draw_text_wrapped_ex(
            &mut app.canvas,
            &book.title,
            x + pad,
            text_y,
            card_w - pad * 2,
            34,
            2,
            BODY_FONT,
            FontWeight::Bold,
            27.0,
            theme::FOREGROUND,
        );

        app.atlas.draw_text_ellipsis_ex(
            &mut app.canvas,
            &book.author,
            x + pad,
            text_y + 76,
            card_w - pad * 2,
            BODY_FONT,
            FontWeight::Regular,
            22.0,
            theme::MUTED_FOREGROUND,
        );

        let bar_y = card_r.bottom() - 34;
        let bar_w = (card_w - pad * 2 - 78).max(80) as u32;
        ui::progress(
            &mut app.canvas,
            Rect::new(x + pad, bar_y + 7, bar_w, 10),
            book.progress,
        );
        let pct = format!("{:3}%", (book.progress * 100.0).round() as u32);
        app.atlas.draw_text_ex(
            &mut app.canvas,
            &pct,
            card_r.right() - pad,
            bar_y - 1,
            UI_FONT,
            FontWeight::Bold,
            20.0,
            theme::FOREGROUND,
            TextAlign::Right,
        );

        app.hits.push(HitTarget {
            rect: card_r,
            action: Action::OpenBook(start + slot),
        });
    }
}

fn draw_book_list(app: &mut EidolonApp, start: usize, end: usize, body_top: i32, body_h: i32) {
    let w = app.canvas.width() as i32;
    let rows = 9;
    let gap = 12;
    let row_h = (body_h - gap * (rows - 1)) / rows;
    let usable_w = (w - MARGIN_X * 2) as u32;

    let slice: Vec<BookRecord> = app.books[start..end].to_vec();
    for (slot, book) in slice.iter().enumerate() {
        let y = body_top + (slot as i32) * (row_h + gap);
        let row_r = Rect::new(MARGIN_X, y, usable_w, row_h as u32);
        ui::card(&mut app.canvas, row_r, theme::CARD, theme::BORDER, 2);

        let thumb_h = (row_h - 22).max(60) as u32;
        let thumb_w = (thumb_h * 2 / 3).max(48);
        let thumb_r = Rect::new(row_r.x + 14, row_r.y + 11, thumb_w, thumb_h);
        draw_mini_cover(app, book, thumb_r);

        let tx = thumb_r.right() + 24;
        let max_tw = (row_r.right() - 280 - tx).max(200);
        app.atlas.draw_text_ellipsis_ex(
            &mut app.canvas,
            &book.title,
            tx,
            row_r.y + 22,
            max_tw,
            BODY_FONT,
            FontWeight::Bold,
            30.0,
            theme::FOREGROUND,
        );
        let meta = format!(
            "{}  //  {}  //  {}",
            book.author,
            book.format.as_str(),
            if book.shelf == "manga" { "MANGA" } else { "BOOK" }
        );
        app.atlas.draw_text_ellipsis_ex(
            &mut app.canvas,
            &meta,
            tx,
            row_r.y + 68,
            max_tw,
            UI_FONT,
            FontWeight::Regular,
            20.0,
            theme::MUTED_FOREGROUND,
        );

        let pct_text = format!("{:3}%", (book.progress * 100.0).round() as u32);
        app.atlas.draw_text_ex(
            &mut app.canvas,
            &pct_text,
            row_r.right() - 24,
            row_r.y + 26,
            UI_FONT,
            FontWeight::Bold,
            24.0,
            theme::FOREGROUND,
            TextAlign::Right,
        );
        ui::progress(
            &mut app.canvas,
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
        app.canvas.fill_rect(rect, theme::MUTED);
        let ox = rect.x + ((rect.w as i32 - thumb.width as i32) / 2).max(0);
        let oy = rect.y + ((rect.h as i32 - thumb.height as i32) / 2).max(0);
        app.canvas.blit_gray8(ox, oy, thumb.width, thumb.height, &thumb.pixels);
        app.canvas.stroke_rect(rect, 2, theme::BORDER);
    } else {
        let bg = match book.format {
            BookFormat::Cbz => color::CHARCOAL,
            BookFormat::Pdf => color::LIGHT_GRAY,
            _ => theme::MUTED,
        };
        let fg = if bg == color::CHARCOAL {
            theme::PRIMARY_FOREGROUND
        } else {
            theme::FOREGROUND
        };
        app.canvas.fill_rect(rect, bg);
        app.canvas.stroke_rect(rect, 2, theme::BORDER);
        app.canvas.draw_vline(rect.x + 18, rect.y, rect.h, 2, fg);
        app.canvas.fill_rect(Rect::new(rect.x + 32, rect.y + 26, rect.w - 52, 6), fg);
        app.atlas.draw_text_wrapped_ex(
            &mut app.canvas,
            &book.title,
            rect.x + 34,
            rect.y + 62,
            rect.w as i32 - 58,
            40,
            5,
            BODY_FONT,
            FontWeight::Bold,
            31.0,
            fg,
        );
        app.atlas.draw_text_ellipsis_ex(
            &mut app.canvas,
            &book.author,
            rect.x + 34,
            rect.bottom() - 82,
            rect.w as i32 - 58,
            UI_FONT,
            FontWeight::Regular,
            20.0,
            fg,
        );
    }

    let badge_r = Rect::new(rect.right() - 88, rect.y + 10, 78, 32);
    ui::badge(
        &mut app.canvas,
        &mut app.atlas,
        badge_r,
        book.format.as_str(),
        BadgeVariant::Default,
    );
}

fn draw_mini_cover(app: &mut EidolonApp, book: &BookRecord, rect: Rect) {
    let bg = if book.format == BookFormat::Cbz {
        color::CHARCOAL
    } else {
        theme::MUTED
    };
    let fg = if bg == color::CHARCOAL {
        theme::PRIMARY_FOREGROUND
    } else {
        theme::FOREGROUND
    };
    app.canvas.fill_rect(rect, bg);
    app.canvas.stroke_rect(rect, 2, theme::BORDER);
    app.atlas.draw_text_ex(
        &mut app.canvas,
        book.format.as_str(),
        rect.x + rect.w as i32 / 2,
        rect.y + rect.h as i32 / 2 - 11,
        UI_FONT,
        FontWeight::Bold,
        18.0,
        fg,
        TextAlign::Center,
    );
}

fn draw_pagination_footer(app: &mut EidolonApp, footer_y: i32) {
    let w = app.canvas.width() as i32;
    ui::separator(&mut app.canvas, MARGIN_X, footer_y, (w - MARGIN_X * 2) as u32, true);

    let prev_r = Rect::new(MARGIN_X, footer_y + 22, 210, 72);
    let next_r = Rect::new(w - MARGIN_X - 210, footer_y + 22, 210, 72);
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        prev_r,
        "< PREV",
        ButtonVariant::Outline,
        24.0,
        Action::PrevPage,
    );
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        next_r,
        "NEXT >",
        ButtonVariant::Outline,
        24.0,
        Action::NextPage,
    );

    let total = app.total_pages();
    let page_label = format!("PAGE {:02} / {:02}  //  LYRA E-INK", app.page + 1, total);
    app.atlas.draw_text_ex(
        &mut app.canvas,
        &page_label,
        w / 2,
        footer_y + 44,
        UI_FONT,
        FontWeight::Bold,
        24.0,
        theme::FOREGROUND,
        TextAlign::Center,
    );
}

fn draw_quick_drawer(app: &mut EidolonApp) {
    let w = app.canvas.width() as i32;
    let drawer = Rect::new(MARGIN_X, STATUS_H + 16, (w - MARGIN_X * 2) as u32, 646);
    ui::dialog_frame(&mut app.canvas, drawer);

    app.atlas.draw_text_ex(
        &mut app.canvas,
        "QUICK CONTROLS",
        drawer.x + 36,
        drawer.y + 32,
        UI_FONT,
        FontWeight::Bold,
        30.0,
        theme::FOREGROUND,
        TextAlign::Left,
    );
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(drawer.right() - 180, drawer.y + 22, 144, 56),
        "CLOSE",
        ButtonVariant::Default,
        22.0,
        Action::CloseOverlay,
    );

    ui::separator(
        &mut app.canvas,
        drawer.x + 36,
        drawer.y + 96,
        drawer.w - 72,
        false,
    );

    ui::slider_row(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        drawer.x + 36,
        drawer.y + 122,
        drawer.w as i32 - 72,
        "FRONTLIGHT",
        app.system_status.frontlight_brightness,
        Action::AdjustBrightness(-10),
        Action::AdjustBrightness(10),
    );

    ui::slider_row(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        drawer.x + 36,
        drawer.y + 254,
        drawer.w as i32 - 72,
        "COMFORTLIGHT WARMTH",
        app.system_status.frontlight_warmth,
        Action::AdjustWarmth(-10),
        Action::AdjustWarmth(10),
    );

    let btn_y = drawer.y + 404;
    let gap = 20;
    let bw = ((drawer.w as i32 - 72 - gap * 3) / 4) as u32;
    let bh = 96u32;

    let wifi_label = if app.system_status.wifi_enabled {
        "WIFI: ON"
    } else {
        "WIFI: OFF"
    };
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(drawer.x + 36, btn_y, bw, bh),
        wifi_label,
        if app.system_status.wifi_enabled {
            ButtonVariant::Default
        } else {
            ButtonVariant::Outline
        },
        22.0,
        Action::ToggleWifi,
    );
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(drawer.x + 36 + (bw as i32 + gap), btn_y, bw, bh),
        "FULL FLASH",
        ButtonVariant::Outline,
        22.0,
        Action::FullRefresh,
    );
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(drawer.x + 36 + (bw as i32 + gap) * 2, btn_y, bw, bh),
        "SLEEP",
        ButtonVariant::Outline,
        22.0,
        Action::Sleep,
    );
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(drawer.x + 36 + (bw as i32 + gap) * 3, btn_y, bw, bh),
        "EXIT -> NICKEL",
        ButtonVariant::Default,
        21.0,
        Action::ExitToNickel,
    );

    let info = format!(
        "HW: {} ({}x{} @ {}DPI)  //  {}",
        app.device_info.model,
        app.device_info.width,
        app.device_info.height,
        app.device_info.dpi,
        app.device_info.backend
    );
    app.atlas.draw_text_ellipsis_ex(
        &mut app.canvas,
        &info,
        drawer.x + 36,
        drawer.bottom() - 56,
        drawer.w as i32 - 72,
        UI_FONT,
        FontWeight::Regular,
        20.0,
        theme::MUTED_FOREGROUND,
    );
}

fn draw_book_detail(app: &mut EidolonApp, idx: usize) {
    let Some(book) = app.books.get(idx).cloned() else {
        return;
    };
    let w = app.canvas.width() as i32;
    let h = app.canvas.height() as i32;
    let modal = Rect::new(132, 400, (w - 264) as u32, (h - 860).min(880) as u32);
    ui::dialog_frame(&mut app.canvas, modal);

    let cover_r = Rect::new(modal.x + 44, modal.y + 44, 340, 480);
    draw_book_cover(app, &book, cover_r);

    let tx = cover_r.right() + 40;
    let tw = modal.right() - 44 - tx;
    app.atlas.draw_text_wrapped_ex(
        &mut app.canvas,
        &book.title,
        tx,
        modal.y + 48,
        tw,
        46,
        3,
        BODY_FONT,
        FontWeight::Bold,
        38.0,
        theme::FOREGROUND,
    );
    app.atlas.draw_text_ellipsis_ex(
        &mut app.canvas,
        &book.author,
        tx,
        modal.y + 206,
        tw,
        BODY_FONT,
        FontWeight::Regular,
        30.0,
        theme::MUTED_FOREGROUND,
    );

    ui::separator(&mut app.canvas, tx, modal.y + 260, tw as u32, false);

    let details = [
        format!("FORMAT   : {}", book.format.as_str()),
        format!("SHELF    : {}", book.shelf.to_ascii_uppercase()),
        format!(
            "PROGRESS : {}% ({}/{})",
            (book.progress * 100.0).round() as u32,
            book.current_page,
            book.total_pages
        ),
        format!("SIZE     : {:.1} MB", book.file_size as f64 / (1024.0 * 1024.0)),
    ];
    for (i, line) in details.iter().enumerate() {
        app.atlas.draw_text_ellipsis_ex(
            &mut app.canvas,
            line,
            tx,
            modal.y + 286 + (i as i32) * 44,
            tw,
            UI_FONT,
            FontWeight::Regular,
            22.0,
            theme::FOREGROUND,
        );
    }

    let path_str = book.path.to_string_lossy();
    app.atlas.draw_text_ellipsis_ex(
        &mut app.canvas,
        &path_str,
        modal.x + 44,
        cover_r.bottom() + 40,
        modal.w as i32 - 88,
        UI_FONT,
        FontWeight::Regular,
        20.0,
        theme::SUBTLE_FOREGROUND,
    );

    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(modal.x + 44, modal.bottom() - 116, 300, 74),
        "READ NOW",
        ButtonVariant::Default,
        24.0,
        Action::StartReading(idx),
    );
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(modal.right() - 256, modal.bottom() - 116, 212, 74),
        "CLOSE",
        ButtonVariant::Outline,
        24.0,
        Action::CloseOverlay,
    );
}

fn draw_search_overlay(app: &mut EidolonApp) {
    let w = app.canvas.width() as i32;
    let h = app.canvas.height() as i32;
    app.canvas
        .fill_rect(Rect::new(0, h - 776, w as u32, 776), theme::BACKGROUND);
    let sheet = Rect::new(36, h - 756, (w - 72) as u32, 720);
    ui::dialog_frame(&mut app.canvas, sheet);

    let input_r = Rect::new(sheet.x + 28, sheet.y + 26, sheet.w - 352, 74);
    ui::card(&mut app.canvas, input_r, theme::MUTED, theme::BORDER, 2);
    let shown = if app.filter.query.is_empty() {
        "SEARCH TITLE OR AUTHOR...".to_string()
    } else {
        format!("{}_", app.filter.query)
    };
    app.atlas.draw_text_ellipsis_ex(
        &mut app.canvas,
        &shown,
        input_r.x + 22,
        input_r.y + 22,
        input_r.w as i32 - 44,
        UI_FONT,
        FontWeight::Bold,
        27.0,
        if app.filter.query.is_empty() {
            theme::SUBTLE_FOREGROUND
        } else {
            theme::FOREGROUND
        },
    );

    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(input_r.right() + 14, sheet.y + 26, 136, 74),
        "CLEAR",
        ButtonVariant::Outline,
        22.0,
        Action::SearchClear,
    );
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(sheet.right() - 164, sheet.y + 26, 136, 74),
        "DONE",
        ButtonVariant::Default,
        22.0,
        Action::CloseOverlay,
    );

    let rows = ["QWERTYUIOP", "ASDFGHJKL", "ZXCVBNM"];
    let mut ky = sheet.y + 136;
    for (r_idx, keys) in rows.iter().enumerate() {
        let key_w = 116;
        let gap = 10;
        let row_w = (keys.len() as i32) * key_w + ((keys.len() as i32) - 1) * gap;
        let mut kx = sheet.x + (sheet.w as i32 - row_w) / 2;
        for ch in keys.chars() {
            let kr = Rect::new(kx, ky, key_w as u32, 106);
            let label = ch.to_string();
            ui::button(
                &mut app.canvas,
                &mut app.atlas,
                &mut app.hits,
                kr,
                &label,
                ButtonVariant::Outline,
                28.0,
                Action::SearchKey(ch.to_ascii_lowercase()),
            );
            kx += key_w + gap;
        }
        if r_idx == 2 {
            ui::button(
                &mut app.canvas,
                &mut app.atlas,
                &mut app.hits,
                Rect::new(kx + 8, ky, 158, 106),
                "DEL",
                ButtonVariant::Secondary,
                24.0,
                Action::SearchBackspace,
            );
        }
        ky += 124;
    }

    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(sheet.x + 320, ky + 6, sheet.w - 640, 92),
        "SPACE",
        ButtonVariant::Outline,
        24.0,
        Action::SearchKey(' '),
    );
}

fn draw_bench_screen(app: &mut EidolonApp) {
    let w = app.canvas.width() as i32;
    let y0 = CONTENT_Y + 26;

    app.atlas.draw_text_ex(
        &mut app.canvas,
        "HARDWARE PROBE // E-INK WAVEFORM BENCHMARK",
        MARGIN_X,
        y0,
        UI_FONT,
        FontWeight::Bold,
        28.0,
        theme::FOREGROUND,
        TextAlign::Left,
    );

    let info_r = Rect::new(MARGIN_X, y0 + 52, (w - MARGIN_X * 2) as u32, 310);
    ui::card(&mut app.canvas, info_r, theme::MUTED, theme::BORDER, 2);

    let mut lines = vec![
        format!(
            "MODEL: {}  |  {}x{} @ {}DPI  |  SUNXI: {}",
            app.device_info.model,
            app.device_info.width,
            app.device_info.height,
            app.device_info.dpi,
            if app.device_info.is_sunxi { "YES" } else { "SIM" }
        ),
        format!("BACKEND: {}", app.device_info.backend),
    ];
    if app.input_probe.is_empty() {
        lines.push("INPUT: simulator virtual touch/buttons/stylus".to_string());
    } else {
        for dev in app.input_probe.iter().take(4) {
            lines.push(format!("EVDEV: {dev}"));
        }
    }
    for (i, line) in lines.iter().enumerate() {
        app.atlas.draw_text_ellipsis_ex(
            &mut app.canvas,
            line,
            info_r.x + 24,
            info_r.y + 24 + (i as i32) * 44,
            info_r.w as i32 - 48,
            UI_FONT,
            FontWeight::Regular,
            21.0,
            theme::FOREGROUND,
        );
    }

    let btn_y = info_r.bottom() + 24;
    let gap = 16;
    let bw = ((w - MARGIN_X * 2 - gap * 3) / 4) as u32;
    let bh = 84u32;
    let modes = [
        ("TEST A2", RefreshMode::FastA2),
        ("TEST DU", RefreshMode::FastDu),
        ("TEST GL16", RefreshMode::PartialGray),
        ("TEST GC16", RefreshMode::FullClear),
    ];
    for (i, (label, mode)) in modes.into_iter().enumerate() {
        let r = Rect::new(MARGIN_X + (i as i32) * (bw as i32 + gap), btn_y, bw, bh);
        ui::button(
            &mut app.canvas,
            &mut app.atlas,
            &mut app.hits,
            r,
            label,
            ButtonVariant::Outline,
            23.0,
            Action::BenchRefresh(mode),
        );
    }

    render_bench_patch(app);
    render_bench_telemetry(app);
    app.sketch_rect = Rect::new(MARGIN_X, 1280, (w - MARGIN_X * 2) as u32, 568);
    draw_sketch_pad(app, "LIVE MPP 2.0 STYLUS & TOUCH A2 INK PAD");
}

pub fn render_bench_patch(app: &mut EidolonApp) -> Rect {
    let w = app.canvas.width() as i32;
    let patch = Rect::new(MARGIN_X, 686, (w - MARGIN_X * 2) as u32, 340);
    let bg = if app.bench_toggle {
        color::CHARCOAL
    } else {
        theme::BACKGROUND
    };
    let fg = if app.bench_toggle {
        theme::PRIMARY_FOREGROUND
    } else {
        theme::FOREGROUND
    };
    ui::card(&mut app.canvas, patch, bg, theme::BORDER, 3);

    let title = format!("WAVEFORM PATCH #{:03}", app.bench_counter);
    app.atlas.draw_text_ex(
        &mut app.canvas,
        &title,
        patch.x + 32,
        patch.y + 32,
        UI_FONT,
        FontWeight::Bold,
        32.0,
        fg,
        TextAlign::Left,
    );
    app.atlas.draw_text_ex(
        &mut app.canvas,
        "Tap any waveform trigger above to measure partial-region refresh speed & ghosting.",
        patch.x + 32,
        patch.y + 88,
        BODY_FONT,
        FontWeight::Regular,
        26.0,
        fg,
        TextAlign::Left,
    );

    let ramp_y = patch.y + 166;
    let ramp_w = (patch.w as i32 - 64) / 16;
    for i in 0..16 {
        let level = ((i as u8) << 4) | (i as u8);
        let sw = Rect::new(patch.x + 32 + i * ramp_w, ramp_y, ramp_w as u32, 124);
        app.canvas.fill_rect(sw, level);
        app.canvas.stroke_rect(sw, 1, theme::BORDER);
    }
    patch
}

pub fn render_bench_telemetry(app: &mut EidolonApp) -> Rect {
    let w = app.canvas.width() as i32;
    let bar = Rect::new(MARGIN_X, 1052, (w - MARGIN_X * 2) as u32, 110);
    ui::card(&mut app.canvas, bar, theme::MUTED, theme::BORDER, 2);
    app.atlas.draw_text_ellipsis_ex(
        &mut app.canvas,
        &app.last_event_text,
        bar.x + 24,
        bar.y + 20,
        bar.w as i32 - 48,
        UI_FONT,
        FontWeight::Bold,
        22.0,
        theme::FOREGROUND,
    );
    let refresh_line = match app.last_refresh {
        Some(r) => format!(
            "FLUSH: {}  RECT=({},{},{}x{})  ELAPSED={:.1}ms",
            r.mode.label(),
            r.region.x,
            r.region.y,
            r.region.w,
            r.region.h,
            r.duration.as_secs_f64() * 1000.0
        ),
        None => "FLUSH: initial frame".to_string(),
    };
    app.atlas.draw_text_ellipsis_ex(
        &mut app.canvas,
        &refresh_line,
        bar.x + 24,
        bar.y + 62,
        bar.w as i32 - 48,
        UI_FONT,
        FontWeight::Regular,
        20.0,
        theme::MUTED_FOREGROUND,
    );
    bar
}

fn draw_sketch_pad(app: &mut EidolonApp, heading: &str) {
    let r = app.sketch_rect;
    app.atlas.draw_text_ex(
        &mut app.canvas,
        heading,
        r.x,
        r.y - 54,
        UI_FONT,
        FontWeight::Bold,
        24.0,
        theme::FOREGROUND,
        TextAlign::Left,
    );
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(r.right() - 180, r.y - 68, 180, 54),
        "CLEAR PAD",
        ButtonVariant::Outline,
        21.0,
        Action::ClearSketch,
    );
    ui::card(&mut app.canvas, r, theme::BACKGROUND, theme::BORDER, 3);

    let mut gy = r.y + 40;
    while gy < r.bottom() - 20 {
        let mut gx = r.x + 40;
        while gx < r.right() - 20 {
            app.canvas
                .fill_rect(Rect::new(gx, gy, 3, 3), theme::BORDER_SUBTLE);
            gx += 48;
        }
        gy += 48;
    }

    for seg in &app.sketch_strokes {
        let gray = if seg.erase {
            theme::BACKGROUND
        } else {
            theme::FOREGROUND
        };
        app.canvas
            .draw_line(seg.x0, seg.y0, seg.x1, seg.y1, seg.width, gray);
    }
}

fn draw_notes_preview(app: &mut EidolonApp) {
    let w = app.canvas.width() as i32;
    let h = app.canvas.height() as i32;
    let row1_y = CONTENT_Y + 20;
    let row_h = 58u32;

    // Row 1: Notebook selector tabs + page stepper
    let mut nx = MARGIN_X;
    let nbs = app.notebooks.clone();
    for (idx, nb) in nbs.iter().take(3).enumerate() {
        let bw = 228u32;
        let active = idx == app.active_notebook_idx;
        let label = nb.title.to_ascii_uppercase();
        ui::button(
            &mut app.canvas,
            &mut app.atlas,
            &mut app.hits,
            Rect::new(nx, row1_y, bw, row_h),
            &label,
            if active { ButtonVariant::Default } else { ButtonVariant::Outline },
            19.0,
            Action::NotesSelectNotebook(idx),
        );
        nx += bw as i32 + 10;
    }
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(nx, row1_y, 118, row_h),
        "+ NEW",
        ButtonVariant::Secondary,
        19.0,
        Action::NotesNewNotebook,
    );

    // Right page controls on Row 1
    let total_pages = app.active_notebook().map(|n| n.page_count).unwrap_or(1);
    let add_r = Rect::new(w - MARGIN_X - 120, row1_y, 120, row_h);
    let next_r = Rect::new(add_r.x - 10 - 76, row1_y, 76, row_h);
    let pg_r = Rect::new(next_r.x - 10 - 134, row1_y, 134, row_h);
    let prev_r = Rect::new(pg_r.x - 10 - 76, row1_y, 76, row_h);
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        prev_r,
        "<",
        ButtonVariant::Outline,
        22.0,
        Action::NotesPrevPage,
    );
    ui::badge(
        &mut app.canvas,
        &mut app.atlas,
        pg_r,
        &format!("P.{:02}/{:02}", app.active_note_page + 1, total_pages),
        BadgeVariant::Secondary,
    );
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        next_r,
        ">",
        ButtonVariant::Outline,
        22.0,
        Action::NotesNextPage,
    );
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        add_r,
        "+ PAGE",
        ButtonVariant::Outline,
        19.0,
        Action::NotesAddPage,
    );

    // Row 2: Stylus tools + Template + Undo / Clear / Export SVG
    let row2_y = row1_y + row_h as i32 + 14;
    let mut tx = MARGIN_X;
    for tool in PenTool::ALL {
        let tw = 122u32;
        ui::button(
            &mut app.canvas,
            &mut app.atlas,
            &mut app.hits,
            Rect::new(tx, row2_y, tw, row_h),
            tool.label(),
            if app.active_pen_tool == tool {
                ButtonVariant::Default
            } else {
                ButtonVariant::Outline
            },
            19.0,
            Action::NotesSelectTool(tool),
        );
        tx += tw as i32 + 10;
    }

    let tmpl = app
        .active_notebook()
        .map(|n| n.template)
        .unwrap_or(PageTemplate::Cornell);
    let tmpl_r = Rect::new(tx + 12, row2_y, 210, row_h);
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        tmpl_r,
        &format!("TMPL:{}", tmpl.label()),
        ButtonVariant::Secondary,
        19.0,
        Action::NotesCycleTemplate,
    );

    let svg_r = Rect::new(w - MARGIN_X - 188, row2_y, 188, row_h);
    let clr_r = Rect::new(svg_r.x - 10 - 118, row2_y, 118, row_h);
    let undo_r = Rect::new(clr_r.x - 10 - 118, row2_y, 118, row_h);
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        undo_r,
        "UNDO",
        ButtonVariant::Outline,
        19.0,
        Action::NotesUndo,
    );
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        clr_r,
        "CLEAR",
        ButtonVariant::Outline,
        19.0,
        Action::NotesClearPage,
    );
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        svg_r,
        "EXPORT SVG",
        ButtonVariant::Default,
        19.0,
        Action::NotesExportSvg,
    );

    // Main vector drawing surface
    let pad_y = row2_y + row_h as i32 + 18;
    let pad_h = (h - pad_y - 66).max(400) as u32;
    let pad_r = Rect::new(MARGIN_X, pad_y, (w - MARGIN_X * 2) as u32, pad_h);
    app.sketch_rect = pad_r;

    draw_template(&mut app.canvas, pad_r, tmpl);
    for stroke in &app.active_note_strokes {
        render_stroke(&mut app.canvas, pad_r, stroke);
    }

    // Bottom status bar
    let status = format!(
        "{}  //  {} STROKES",
        app.notes_status,
        app.active_note_strokes.len()
    );
    app.atlas.draw_text_ellipsis_ex(
        &mut app.canvas,
        &status,
        MARGIN_X,
        h - 46,
        w - MARGIN_X * 2,
        UI_FONT,
        FontWeight::Regular,
        19.0,
        theme::MUTED_FOREGROUND,
    );
}

fn draw_addons_preview(app: &mut EidolonApp) {
    let w = app.canvas.width() as i32;
    let h = app.canvas.height() as i32;
    let y0 = CONTENT_Y + 26;

    if let Some(feed_title) = app.active_catalog_title.clone() {
        // Live Catalog Browser view
        ui::button(
            &mut app.canvas,
            &mut app.atlas,
            &mut app.hits,
            Rect::new(MARGIN_X, y0, 220, 60),
            "< PROVIDERS",
            ButtonVariant::Outline,
            21.0,
            Action::AddonsBackToProviders,
        );
        app.atlas.draw_text_ellipsis_ex(
            &mut app.canvas,
            &feed_title.to_ascii_uppercase(),
            MARGIN_X + 244,
            y0 + 14,
            w - MARGIN_X * 2 - 244,
            UI_FONT,
            FontWeight::Bold,
            27.0,
            theme::FOREGROUND,
        );

        let items = app.catalog_items.clone();
        let mut cy = y0 + 88;
        for (idx, item) in items.iter().take(7).enumerate() {
            let r = Rect::new(MARGIN_X, cy, (w - MARGIN_X * 2) as u32, 200);
            ui::card(&mut app.canvas, r, theme::CARD, theme::BORDER, 2);

            ui::badge(
                &mut app.canvas,
                &mut app.atlas,
                Rect::new(r.x + 28, r.y + 24, 96, 36),
                &item.format,
                BadgeVariant::Default,
            );
            app.atlas.draw_text_ellipsis_ex(
                &mut app.canvas,
                &item.title,
                r.x + 142,
                r.y + 22,
                r.w as i32 - 390,
                BODY_FONT,
                FontWeight::Bold,
                31.0,
                theme::FOREGROUND,
            );
            app.atlas.draw_text_ellipsis_ex(
                &mut app.canvas,
                &item.author,
                r.x + 28,
                r.y + 72,
                r.w as i32 - 280,
                UI_FONT,
                FontWeight::Regular,
                20.0,
                theme::MUTED_FOREGROUND,
            );
            app.atlas.draw_text_wrapped_ex(
                &mut app.canvas,
                &item.summary,
                r.x + 28,
                r.y + 110,
                r.w as i32 - 280,
                32,
                2,
                BODY_FONT,
                FontWeight::Regular,
                23.0,
                theme::FOREGROUND,
            );

            let has_dl = item.download_url.is_some();
            ui::button(
                &mut app.canvas,
                &mut app.atlas,
                &mut app.hits,
                Rect::new(r.right() - 224, r.y + 62, 196, 74),
                if has_dl { "DOWNLOAD" } else { "NO LINK" },
                if has_dl {
                    ButtonVariant::Default
                } else {
                    ButtonVariant::Secondary
                },
                21.0,
                Action::AddonsDownloadItem(idx),
            );
            cy += 216;
        }
    } else {
        // Installed Providers list
        app.atlas.draw_text_ex(
            &mut app.canvas,
            "CATALOGS & ADDON PROVIDERS",
            MARGIN_X,
            y0,
            UI_FONT,
            FontWeight::Bold,
            28.0,
            theme::FOREGROUND,
            TextAlign::Left,
        );
        ui::button(
            &mut app.canvas,
            &mut app.atlas,
            &mut app.hits,
            Rect::new(w - MARGIN_X - 260, y0 - 8, 260, 58),
            "DEMO CATALOG",
            ButtonVariant::Outline,
            20.0,
            Action::AddonsLoadDemoCatalog,
        );
        app.atlas.draw_text_ex(
            &mut app.canvas,
            "Connect OPDS 1.2 feeds or Stremio-style manifest.json providers via addons.json.",
            MARGIN_X,
            y0 + 52,
            BODY_FONT,
            FontWeight::Regular,
            25.0,
            theme::MUTED_FOREGROUND,
            TextAlign::Left,
        );

        let providers = app.addons_registry.providers.clone();
        let mut cy = y0 + 114;
        for (idx, p) in providers.iter().take(6).enumerate() {
            let r = Rect::new(MARGIN_X, cy, (w - MARGIN_X * 2) as u32, 224);
            ui::card(&mut app.canvas, r, theme::CARD, theme::BORDER, 2);

            ui::badge(
                &mut app.canvas,
                &mut app.atlas,
                Rect::new(r.x + 28, r.y + 24, 136, 36),
                p.kind.label(),
                BadgeVariant::Default,
            );
            app.atlas.draw_text_ellipsis_ex(
                &mut app.canvas,
                &p.name,
                r.x + 182,
                r.y + 22,
                r.w as i32 - 440,
                BODY_FONT,
                FontWeight::Bold,
                31.0,
                theme::FOREGROUND,
            );
            app.atlas.draw_text_ellipsis_ex(
                &mut app.canvas,
                &p.url,
                r.x + 28,
                r.y + 74,
                r.w as i32 - 280,
                UI_FONT,
                FontWeight::Regular,
                19.0,
                theme::SUBTLE_FOREGROUND,
            );
            app.atlas.draw_text_wrapped_ex(
                &mut app.canvas,
                &p.description,
                r.x + 28,
                r.y + 114,
                r.w as i32 - 280,
                34,
                2,
                BODY_FONT,
                FontWeight::Regular,
                24.0,
                theme::MUTED_FOREGROUND,
            );

            ui::button(
                &mut app.canvas,
                &mut app.atlas,
                &mut app.hits,
                Rect::new(r.right() - 224, r.y + 74, 196, 74),
                "BROWSE",
                ButtonVariant::Default,
                22.0,
                Action::AddonsBrowseProvider(idx),
            );
            cy += 242;
        }
    }

    // Bottom status bar
    ui::separator(&mut app.canvas, MARGIN_X, h - 74, (w - MARGIN_X * 2) as u32, false);
    app.atlas.draw_text_ellipsis_ex(
        &mut app.canvas,
        &app.addons_status,
        MARGIN_X,
        h - 52,
        w - MARGIN_X * 2,
        UI_FONT,
        FontWeight::Regular,
        20.0,
        theme::MUTED_FOREGROUND,
    );
}

fn draw_reader_screen(app: &mut EidolonApp) {
    let w = app.canvas.width();
    let h = app.canvas.height();

    if let Some(ref page) = app.reader_page {
        app.canvas.blit_gray8(0, 0, w, h, &page.pixels);
    }

    // Invisible tap zones (only active when no overlay is open, since overlays register hits later).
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
    let cache_tag = app
        .reader_page
        .as_ref()
        .map(|p| if p.cache_hit { "CACHE:HIT" } else { "CACHE:NEW" })
        .unwrap_or("CACHE:--");

    // Top Lyra HUD bar
    let top_r = Rect::new(0, 0, w as u32, 116);
    app.canvas.fill_rect(top_r, theme::BACKGROUND);
    ui::separator(&mut app.canvas, 0, top_r.bottom() - 3, w as u32, true);

    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(28, 24, 200, 66),
        "< LIBRARY",
        ButtonVariant::Outline,
        22.0,
        Action::CloseReader,
    );
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(w - 28 - 148, 24, 148, 66),
        "FLASH",
        ButtonVariant::Outline,
        22.0,
        Action::FullRefresh,
    );
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(w - 28 - 148 - 12 - 136, 24, 136, 66),
        "TOC",
        ButtonVariant::Default,
        22.0,
        Action::OpenReaderToc,
    );

    let title_x = 248;
    let title_max = (w - 28 - 148 - 12 - 136 - 24 - title_x).max(200);
    app.atlas.draw_text_ellipsis_ex(
        &mut app.canvas,
        &title,
        title_x,
        24,
        title_max,
        BODY_FONT,
        FontWeight::Bold,
        29.0,
        theme::FOREGROUND,
    );
    let sub = format!("{chapter}  //  {cache_tag}");
    app.atlas.draw_text_ellipsis_ex(
        &mut app.canvas,
        &sub,
        title_x,
        64,
        title_max,
        UI_FONT,
        FontWeight::Regular,
        19.0,
        theme::MUTED_FOREGROUND,
    );

    // Bottom Lyra HUD Sheet
    let bot_h = 336u32;
    let bot_r = Rect::new(0, h - bot_h as i32, w as u32, bot_h);
    app.canvas.fill_rect(bot_r, theme::BACKGROUND);
    app.canvas
        .draw_hline(0, bot_r.y, w as u32, 3, theme::BORDER);

    let pct = (((cur_page + 1) as f32 / total_pages as f32) * 100.0).round() as u32;
    let pg_label = format!(
        "PAGE {:03} / {:03}  ({}%)  //  {}",
        cur_page + 1,
        total_pages,
        pct,
        if kind == ReaderKind::Manga {
            "KCC MANGA ENGINE"
        } else {
            "EPUB ENGINE"
        }
    );
    app.atlas.draw_text_ex(
        &mut app.canvas,
        &pg_label,
        44,
        bot_r.y + 26,
        UI_FONT,
        FontWeight::Bold,
        23.0,
        theme::FOREGROUND,
        TextAlign::Left,
    );
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(w - 44 - 160, bot_r.y + 18, 160, 48),
        "HIDE HUD",
        ButtonVariant::Outline,
        20.0,
        Action::CloseOverlay,
    );

    // Page navigation row
    let nav_y = bot_r.y + 84;
    let btn_w = 136u32;
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(44, nav_y, btn_w, 64),
        "-10",
        ButtonVariant::Outline,
        22.0,
        Action::ReaderJumpDelta(-10),
    );
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(44 + btn_w as i32 + 12, nav_y, btn_w, 64),
        "< PREV",
        ButtonVariant::Outline,
        22.0,
        Action::PrevPage,
    );
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(w - 44 - btn_w as i32, nav_y, btn_w, 64),
        "+10",
        ButtonVariant::Outline,
        22.0,
        Action::ReaderJumpDelta(10),
    );
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(w - 44 - (btn_w as i32) * 2 - 12, nav_y, btn_w, 64),
        "NEXT >",
        ButtonVariant::Outline,
        22.0,
        Action::NextPage,
    );
    let track_x = 44 + (btn_w as i32) * 2 + 32;
    let track_w = (w - 44 - (btn_w as i32) * 2 - 32 - track_x).max(120) as u32;
    ui::progress(
        &mut app.canvas,
        Rect::new(track_x, nav_y + 20, track_w, 24),
        (cur_page + 1) as f32 / total_pages as f32,
    );

    ui::separator(&mut app.canvas, 44, nav_y + 84, (w - 88) as u32, false);

    // Format-specific controls row
    let ctrl_y = nav_y + 106;
    match kind {
        ReaderKind::Text => {
            let font_sz = app.reader_prefs.font_size.round() as i32;
            let margin = app.reader_prefs.margin_x;
            ui::button(
                &mut app.canvas,
                &mut app.atlas,
                &mut app.hits,
                Rect::new(44, ctrl_y, 176, 72),
                "FONT -",
                ButtonVariant::Outline,
                23.0,
                Action::ReaderFontDelta(-4),
            );
            ui::badge(
                &mut app.canvas,
                &mut app.atlas,
                Rect::new(232, ctrl_y, 152, 72),
                &format!("{font_sz}PX"),
                BadgeVariant::Secondary,
            );
            ui::button(
                &mut app.canvas,
                &mut app.atlas,
                &mut app.hits,
                Rect::new(396, ctrl_y, 176, 72),
                "FONT +",
                ButtonVariant::Outline,
                23.0,
                Action::ReaderFontDelta(4),
            );
            ui::button(
                &mut app.canvas,
                &mut app.atlas,
                &mut app.hits,
                Rect::new(600, ctrl_y, 260, 72),
                &format!("MARGIN: {margin}PX"),
                ButtonVariant::Outline,
                22.0,
                Action::ReaderCycleMargin,
            );
            ui::button(
                &mut app.canvas,
                &mut app.atlas,
                &mut app.hits,
                Rect::new(w - 44 - 240, ctrl_y, 240, 72),
                "QUICK LIGHT",
                ButtonVariant::Default,
                22.0,
                Action::ToggleQuickDrawer,
            );
        }
        ReaderKind::Manga => {
            let opts = app.manga_opts;
            let gap = 14;
            let cw = ((w - 88 - gap * 4) / 5) as u32;
            ui::button(
                &mut app.canvas,
                &mut app.atlas,
                &mut app.hits,
                Rect::new(44, ctrl_y, cw, 72),
                if opts.auto_crop { "CROP: ON" } else { "CROP: OFF" },
                if opts.auto_crop { ButtonVariant::Default } else { ButtonVariant::Outline },
                20.0,
                Action::MangaToggleCrop,
            );
            ui::button(
                &mut app.canvas,
                &mut app.atlas,
                &mut app.hits,
                Rect::new(44 + (cw as i32 + gap), ctrl_y, cw, 72),
                if opts.split_spreads { "SPLIT: ON" } else { "SPLIT: OFF" },
                if opts.split_spreads { ButtonVariant::Default } else { ButtonVariant::Outline },
                20.0,
                Action::MangaToggleSplit,
            );
            ui::button(
                &mut app.canvas,
                &mut app.atlas,
                &mut app.hits,
                Rect::new(44 + (cw as i32 + gap) * 2, ctrl_y, cw, 72),
                if opts.rtl { "DIR: RTL" } else { "DIR: LTR" },
                ButtonVariant::Outline,
                20.0,
                Action::MangaToggleRtl,
            );
            ui::button(
                &mut app.canvas,
                &mut app.atlas,
                &mut app.hits,
                Rect::new(44 + (cw as i32 + gap) * 3, ctrl_y, cw, 72),
                opts.dither.label(),
                ButtonVariant::Outline,
                20.0,
                Action::MangaToggleDither,
            );
            ui::button(
                &mut app.canvas,
                &mut app.atlas,
                &mut app.hits,
                Rect::new(44 + (cw as i32 + gap) * 4, ctrl_y, cw, 72),
                &format!("GAMMA {:.1}", opts.gamma),
                ButtonVariant::Outline,
                20.0,
                Action::MangaGammaDelta(2),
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

    let drawer = Rect::new(36, 36, 860, (h - 72) as u32);
    ui::dialog_frame(&mut app.canvas, drawer);

    app.atlas.draw_text_ex(
        &mut app.canvas,
        "TABLE OF CONTENTS",
        drawer.x + 36,
        drawer.y + 34,
        UI_FONT,
        FontWeight::Bold,
        28.0,
        theme::FOREGROUND,
        TextAlign::Left,
    );
    ui::button(
        &mut app.canvas,
        &mut app.atlas,
        &mut app.hits,
        Rect::new(drawer.right() - 180, drawer.y + 24, 144, 56),
        "CLOSE",
        ButtonVariant::Default,
        22.0,
        Action::CloseOverlay,
    );
    ui::separator(
        &mut app.canvas,
        drawer.x + 36,
        drawer.y + 102,
        drawer.w - 72,
        true,
    );

    let mut y = drawer.y + 124;
    for entry in toc.iter().take(16) {
        let row = Rect::new(drawer.x + 36, y, drawer.w - 72, 86);
        let active = cur_page >= entry.start_page;
        ui::card(
            &mut app.canvas,
            row,
            if active { theme::MUTED } else { theme::CARD },
            theme::BORDER,
            2,
        );
        app.atlas.draw_text_ellipsis_ex(
            &mut app.canvas,
            &entry.title,
            row.x + 24,
            row.y + 26,
            row.w as i32 - 164,
            BODY_FONT,
            FontWeight::Bold,
            27.0,
            theme::FOREGROUND,
        );
        let pg = format!("P.{:03}", entry.start_page + 1);
        app.atlas.draw_text_ex(
            &mut app.canvas,
            &pg,
            row.right() - 24,
            row.y + 30,
            UI_FONT,
            FontWeight::Bold,
            22.0,
            theme::MUTED_FOREGROUND,
            TextAlign::Right,
        );
        app.hits.push(HitTarget {
            rect: row,
            action: Action::JumpToPage(entry.start_page),
        });
        y += 98;
    }
}
