//! Deterministic, ultra-fast EPUB/text pagination and fine-press serif book
//! rasterization.

use std::sync::Arc;

use eidolon_gfx::{color, Canvas, FontAtlas, FontFamily, FontWeight, TextAlign};
use eidolon_hal::Rect;

use crate::epub::{ParsedTextBook, TextBlock};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReaderPrefs {
    pub font_size: f32,
    pub margin_x: i32,
    pub margin_top: i32,
    pub margin_bottom: i32,
    pub line_spacing: f32,
    pub font_family: FontFamily,
}

impl Default for ReaderPrefs {
    fn default() -> Self {
        Self {
            font_size: 38.0,
            margin_x: 112,
            margin_top: 112,
            margin_bottom: 120,
            line_spacing: 1.54,
            font_family: FontFamily::Serif,
        }
    }
}

#[derive(Debug, Clone)]
pub struct TocEntry {
    pub title: String,
    pub start_page: usize,
}

#[derive(Debug, Clone)]
pub enum PageElement {
    Text {
        text: String,
        y: i32,
        indent_x: i32,
        family: FontFamily,
        weight: FontWeight,
        size_px: f32,
        gray: u8,
    },
    QuoteBar {
        x: i32,
        y: i32,
        height: u32,
    },
    Image {
        x: i32,
        y: i32,
        width: u32,
        height: u32,
        pixels: Arc<Vec<u8>>,
    },
    Rule {
        y: i32,
    },
}

#[derive(Debug, Clone)]
pub struct TextPage {
    pub chapter_title: String,
    pub elements: Vec<PageElement>,
}

#[derive(Debug, Clone)]
pub struct PaginatedBook {
    pub title: String,
    pub author: String,
    pub toc: Vec<TocEntry>,
    pub pages: Vec<TextPage>,
}

/// Lay out an entire `ParsedTextBook` into classical book pages using Newsreader serif.
pub fn paginate_book(
    book: &ParsedTextBook,
    width: u32,
    height: u32,
    prefs: ReaderPrefs,
    atlas: &mut FontAtlas,
) -> PaginatedBook {
    let text_w = (width as i32 - prefs.margin_x * 2).max(200);
    let max_y = height as i32 - prefs.margin_bottom;
    let body_lh = (prefs.font_size * prefs.line_spacing).round() as i32;
    let h1_size = (prefs.font_size * 1.48).round();
    let h1_lh = (h1_size * 1.30).round() as i32;
    let h2_size = (prefs.font_size * 1.15).round();
    let h2_lh = (h2_size * 1.38).round() as i32;

    let mut pages: Vec<TextPage> = Vec::new();
    let mut toc: Vec<TocEntry> = Vec::new();

    let body_font = prefs.font_family;
    for chapter in &book.chapters {
        let start_page = pages.len();
        toc.push(TocEntry {
            title: chapter.title.clone(),
            start_page,
        });

        let mut cur_elements: Vec<PageElement> = Vec::new();
        let mut cursor_y = prefs.margin_top;

        let push_page = |elems: &mut Vec<PageElement>, out: &mut Vec<TextPage>, chap: &str| {
            out.push(TextPage {
                chapter_title: chap.to_string(),
                elements: std::mem::take(elems),
            });
        };

        for block in &chapter.blocks {
            match block {
                TextBlock::Heading1(s) => {
                    if cursor_y > prefs.margin_top + 120 {
                        cursor_y += body_lh / 2;
                    }
                    let lines = atlas.wrap_lines(s, text_w, body_font, FontWeight::Bold, h1_size);
                    if cursor_y + (lines.len() as i32) * h1_lh > max_y && !cur_elements.is_empty() {
                        push_page(&mut cur_elements, &mut pages, &chapter.title);
                        cursor_y = prefs.margin_top;
                    }
                    for line in lines {
                        cur_elements.push(PageElement::Text {
                            text: line,
                            y: cursor_y,
                            indent_x: 0,
                            family: body_font,
                            weight: FontWeight::Bold,
                            size_px: h1_size,
                            gray: color::BLACK,
                        });
                        cursor_y += h1_lh;
                    }
                    cur_elements.push(PageElement::Rule { y: cursor_y + 12 });
                    cursor_y += 46;
                }
                TextBlock::Heading2(s) => {
                    cursor_y += body_lh / 2;
                    let lines = atlas.wrap_lines(s, text_w, body_font, FontWeight::Italic, h2_size);
                    if cursor_y + (lines.len() as i32) * h2_lh > max_y && !cur_elements.is_empty() {
                        push_page(&mut cur_elements, &mut pages, &chapter.title);
                        cursor_y = prefs.margin_top;
                    }
                    for line in lines {
                        cur_elements.push(PageElement::Text {
                            text: line,
                            y: cursor_y,
                            indent_x: 0,
                            family: body_font,
                            weight: FontWeight::Italic,
                            size_px: h2_size,
                            gray: color::CHARCOAL,
                        });
                        cursor_y += h2_lh;
                    }
                    cursor_y += 18;
                }
                TextBlock::Paragraph(s) => {
                    let lines = atlas.wrap_lines(
                        s,
                        text_w,
                        body_font,
                        FontWeight::Regular,
                        prefs.font_size,
                    );
                    for line in lines {
                        if cursor_y + body_lh > max_y && !cur_elements.is_empty() {
                            push_page(&mut cur_elements, &mut pages, &chapter.title);
                            cursor_y = prefs.margin_top;
                        }
                        cur_elements.push(PageElement::Text {
                            text: line,
                            y: cursor_y,
                            indent_x: 0,
                            family: body_font,
                            weight: FontWeight::Regular,
                            size_px: prefs.font_size,
                            gray: color::BLACK,
                        });
                        cursor_y += body_lh;
                    }
                    cursor_y += (body_lh as f32 * 0.42) as i32;
                }
                TextBlock::BlockQuote(s) => {
                    let indent = 40;
                    let q_size = (prefs.font_size * 0.94).round();
                    let q_lh = (q_size * prefs.line_spacing).round() as i32;
                    let lines = atlas.wrap_lines(
                        s,
                        text_w - indent,
                        body_font,
                        FontWeight::Italic,
                        q_size,
                    );
                    let mut bar_start = cursor_y;
                    for line in lines {
                        if cursor_y + q_lh > max_y && !cur_elements.is_empty() {
                            if cursor_y > bar_start {
                                cur_elements.push(PageElement::QuoteBar {
                                    x: prefs.margin_x + 12,
                                    y: bar_start,
                                    height: (cursor_y - bar_start) as u32,
                                });
                            }
                            push_page(&mut cur_elements, &mut pages, &chapter.title);
                            cursor_y = prefs.margin_top;
                            bar_start = cursor_y;
                        }
                        cur_elements.push(PageElement::Text {
                            text: line,
                            y: cursor_y,
                            indent_x: indent,
                            family: body_font,
                            weight: FontWeight::Italic,
                            size_px: q_size,
                            gray: color::CHARCOAL,
                        });
                        cursor_y += q_lh;
                    }
                    if cursor_y > bar_start {
                        cur_elements.push(PageElement::QuoteBar {
                            x: prefs.margin_x + 12,
                            y: bar_start,
                            height: (cursor_y - bar_start) as u32,
                        });
                    }
                    cursor_y += (body_lh as f32 * 0.5) as i32;
                }
                TextBlock::Image {
                    width: iw,
                    height: ih,
                    pixels,
                } => {
                    let img_h = *ih as i32;
                    if cursor_y + img_h + 24 > max_y && !cur_elements.is_empty() {
                        push_page(&mut cur_elements, &mut pages, &chapter.title);
                        cursor_y = prefs.margin_top;
                    }
                    let ix = prefs.margin_x + ((text_w - (*iw as i32)) / 2).max(0);
                    cur_elements.push(PageElement::Image {
                        x: ix,
                        y: cursor_y + 10,
                        width: *iw,
                        height: *ih,
                        pixels: Arc::clone(pixels),
                    });
                    cursor_y += img_h + 36;
                }
                TextBlock::Separator => {
                    if cursor_y + 44 > max_y && !cur_elements.is_empty() {
                        push_page(&mut cur_elements, &mut pages, &chapter.title);
                        cursor_y = prefs.margin_top;
                    }
                    cur_elements.push(PageElement::Rule { y: cursor_y + 20 });
                    cursor_y += 48;
                }
            }
        }

        if !cur_elements.is_empty() {
            push_page(&mut cur_elements, &mut pages, &chapter.title);
        }
    }

    if pages.is_empty() {
        pages.push(TextPage {
            chapter_title: book.title.clone(),
            elements: Vec::new(),
        });
    }

    PaginatedBook {
        title: book.title.clone(),
        author: book.author.clone(),
        toc,
        pages,
    }
}

/// Render a single paginated text page into a fresh packed 8-bit grayscale bitmap.
pub fn rasterize_text_page(
    book: &PaginatedBook,
    page_idx: usize,
    width: u32,
    height: u32,
    prefs: ReaderPrefs,
    atlas: &mut FontAtlas,
) -> Vec<u8> {
    let mut canvas = Canvas::new(width, height);
    let Some(page) = book.pages.get(page_idx) else {
        return canvas.pixels().to_vec();
    };

    // Quiet centered running chapter head in italic serif
    atlas.draw_text_ex(
        &mut canvas,
        &page.chapter_title,
        width as i32 / 2,
        40,
        FontFamily::Serif,
        FontWeight::Italic,
        22.0,
        color::MUTED_GRAY,
        TextAlign::Center,
    );

    for elem in &page.elements {
        match elem {
            PageElement::Text {
                text,
                y,
                indent_x,
                family,
                weight,
                size_px,
                gray,
            } => {
                atlas.draw_text_ex(
                    &mut canvas,
                    text,
                    prefs.margin_x + indent_x,
                    *y,
                    *family,
                    *weight,
                    *size_px,
                    *gray,
                    TextAlign::Left,
                );
            }
            PageElement::QuoteBar { x, y, height } => {
                canvas.fill_rect(Rect::new(*x, *y, 2, *height), color::DARK_GRAY);
            }
            PageElement::Image {
                x,
                y,
                width: iw,
                height: ih,
                pixels,
            } => {
                canvas.blit_gray8(*x, *y, *iw, *ih, pixels);
            }
            PageElement::Rule { y } => {
                let rule_w = 160u32;
                canvas.draw_hline(
                    (width as i32 - rule_w as i32) / 2,
                    *y,
                    rule_w,
                    1,
                    color::BORDER_GRAY,
                );
            }
        }
    }

    // Fine-press book folio at bottom: centered page number + whisper-thin hairline progress
    let footer_y = height as i32 - 64;
    let total = book.pages.len().max(1);
    let folio = format!("{}  ·  {}", page_idx + 1, total);
    atlas.draw_text_ex(
        &mut canvas,
        &folio,
        width as i32 / 2,
        footer_y,
        FontFamily::Mono,
        FontWeight::Regular,
        20.0,
        color::MID_GRAY,
        TextAlign::Center,
    );

    let bar_w = (width as i32 - prefs.margin_x * 2).max(100) as u32;
    let bar_y = height as i32 - 26;
    canvas.fill_rect(Rect::new(prefs.margin_x, bar_y, bar_w, 2), color::SOFT_WHITE);
    let fill_w = ((bar_w as f32) * ((page_idx + 1) as f32 / total as f32)).round() as u32;
    canvas.fill_rect(Rect::new(prefs.margin_x, bar_y, fill_w, 2), color::DARK_GRAY);

    canvas.pixels().to_vec()
}
