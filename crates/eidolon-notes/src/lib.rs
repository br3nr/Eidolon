//! SQLite vector notebook storage, page templates, fast stroke rasterization,
//! and SVG export for Eidolon's MPP 2.0 Stylus Notes Studio.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use eidolon_gfx::{color, Canvas};
use eidolon_hal::Rect;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PenTool {
    FinePen,
    MediumPen,
    Marker,
    Eraser,
}

impl PenTool {
    pub const ALL: [PenTool; 4] = [
        PenTool::FinePen,
        PenTool::MediumPen,
        PenTool::Marker,
        PenTool::Eraser,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::FinePen => "Fine",
            Self::MediumPen => "Pen",
            Self::Marker => "Brush",
            Self::Eraser => "Eraser",
        }
    }

    pub const fn as_u8(self) -> u8 {
        match self {
            Self::FinePen => 0,
            Self::MediumPen => 1,
            Self::Marker => 2,
            Self::Eraser => 3,
        }
    }

    pub const fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::FinePen,
            1 => Self::MediumPen,
            2 => Self::Marker,
            _ => Self::Eraser,
        }
    }

    pub fn stroke_width(self, pressure: u16) -> i32 {
        match self {
            Self::FinePen => (pressure / 1600).clamp(2, 4) as i32,
            Self::MediumPen => (pressure / 650).clamp(4, 9) as i32,
            Self::Marker => (pressure / 300).clamp(14, 24) as i32,
            Self::Eraser => 32,
        }
    }

    pub const fn gray(self) -> u8 {
        match self {
            Self::FinePen | Self::MediumPen => color::BLACK,
            Self::Marker => color::MUTED_GRAY,
            Self::Eraser => color::WHITE,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PageTemplate {
    DotGrid,
    Ruled,
    Grid,
    DayLog,
    Cornell,
    Blank,
}

impl PageTemplate {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Grid => "Grid",
            Self::DayLog => "Day",
            Self::DotGrid => "Dots",
            Self::Ruled => "Ruled",
            Self::Cornell => "Margin",
            Self::Blank => "Blank",
        }
    }

    pub const fn next(self) -> Self {
        match self {
            Self::Grid => Self::DayLog,
            Self::DayLog => Self::Ruled,
            Self::Ruled => Self::Cornell,
            Self::Cornell => Self::DotGrid,
            Self::DotGrid => Self::Blank,
            Self::Blank => Self::Grid,
        }
    }

    #[allow(clippy::should_implement_trait)]
    pub fn from_str(s: &str) -> Self {
        match s.to_ascii_uppercase().as_str() {
            "RULED" => Self::Ruled,
            "GRID" => Self::Grid,
            "DAY" | "DAYLOG" | "TIMELINE" => Self::DayLog,
            "CORNELL" | "MARGIN" => Self::Cornell,
            "BLANK" => Self::Blank,
            "DOTS" | "DOTGRID" => Self::DotGrid,
            _ => Self::Grid,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StrokePoint {
    pub x: i16,
    pub y: i16,
    pub pressure: u16,
}

#[derive(Debug, Clone)]
pub struct VectorStroke {
    pub id: i64,
    pub tool: PenTool,
    pub points: Vec<StrokePoint>,
}

#[derive(Debug, Clone)]
pub struct Notebook {
    pub id: i64,
    pub title: String,
    pub template: PageTemplate,
    pub page_count: u32,
    pub updated_at: i64,
}

pub struct NotesDb {
    conn: Connection,
}

impl NotesDb {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)
            .with_context(|| format!("failed to open notes db at {}", path.display()))?;
        let db = Self { conn };
        db.init_schema()?;
        db.ensure_default_notebooks()?;
        Ok(db)
    }

    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        let db = Self { conn };
        db.init_schema()?;
        db.ensure_default_notebooks()?;
        Ok(db)
    }

    fn init_schema(&self) -> Result<()> {
        self.conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             CREATE TABLE IF NOT EXISTS notebooks (
                 id         INTEGER PRIMARY KEY AUTOINCREMENT,
                 title      TEXT NOT NULL,
                 template   TEXT NOT NULL DEFAULT 'DOTS',
                 page_count INTEGER NOT NULL DEFAULT 1,
                 updated_at INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE IF NOT EXISTS strokes (
                 id          INTEGER PRIMARY KEY AUTOINCREMENT,
                 notebook_id INTEGER NOT NULL,
                 page_idx    INTEGER NOT NULL,
                 tool        INTEGER NOT NULL,
                 points_blob BLOB NOT NULL
             );
             CREATE INDEX IF NOT EXISTS idx_strokes_nb_page ON strokes(notebook_id, page_idx);
             CREATE TABLE IF NOT EXISTS book_annotations (
                 id          INTEGER PRIMARY KEY AUTOINCREMENT,
                 book_id     INTEGER NOT NULL,
                 page_idx    INTEGER NOT NULL,
                 tool        INTEGER NOT NULL,
                 points_blob BLOB NOT NULL
             );
             CREATE INDEX IF NOT EXISTS idx_book_ann_page ON book_annotations(book_id, page_idx);",
        )?;
        Ok(())
    }

    fn ensure_default_notebooks(&self) -> Result<()> {
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM notebooks", [], |r| r.get(0))?;
        if count == 0 {
            self.create_notebook("Daily Notes", PageTemplate::Grid)?;
            self.create_notebook("Reading Log", PageTemplate::Cornell)?;
        }
        Ok(())
    }

    pub fn list_notebooks(&self) -> Result<Vec<Notebook>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, title, template, page_count, updated_at FROM notebooks ORDER BY id ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            let tmpl_s: String = row.get(2)?;
            Ok(Notebook {
                id: row.get(0)?,
                title: row.get(1)?,
                template: PageTemplate::from_str(&tmpl_s),
                page_count: row.get::<_, i64>(3)?.max(1) as u32,
                updated_at: row.get(4)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn create_notebook(&self, title: &str, template: PageTemplate) -> Result<i64> {
        let now = now_secs();
        self.conn.execute(
            "INSERT INTO notebooks (title, template, page_count, updated_at) VALUES (?1, ?2, 1, ?3)",
            params![title, template.label(), now],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn set_template(&self, notebook_id: i64, template: PageTemplate) -> Result<()> {
        self.conn.execute(
            "UPDATE notebooks SET template = ?1, updated_at = ?2 WHERE id = ?3",
            params![template.label(), now_secs(), notebook_id],
        )?;
        Ok(())
    }

    pub fn add_page(&self, notebook_id: i64) -> Result<u32> {
        self.conn.execute(
            "UPDATE notebooks SET page_count = page_count + 1, updated_at = ?1 WHERE id = ?2",
            params![now_secs(), notebook_id],
        )?;
        let count: i64 = self.conn.query_row(
            "SELECT page_count FROM notebooks WHERE id = ?1",
            params![notebook_id],
            |r| r.get(0),
        )?;
        Ok(count.max(1) as u32)
    }

    pub fn load_strokes(&self, notebook_id: i64, page_idx: u32) -> Result<Vec<VectorStroke>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, tool, points_blob FROM strokes WHERE notebook_id = ?1 AND page_idx = ?2 ORDER BY id ASC",
        )?;
        let rows = stmt.query_map(params![notebook_id, page_idx], |row| {
            let id: i64 = row.get(0)?;
            let tool_u8: u8 = row.get::<_, i64>(1)? as u8;
            let blob: Vec<u8> = row.get(2)?;
            Ok(VectorStroke {
                id,
                tool: PenTool::from_u8(tool_u8),
                points: decode_points(&blob),
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn save_stroke(
        &self,
        notebook_id: i64,
        page_idx: u32,
        tool: PenTool,
        points: &[StrokePoint],
    ) -> Result<i64> {
        if points.is_empty() {
            return Ok(0);
        }
        let blob = encode_points(points);
        self.conn.execute(
            "INSERT INTO strokes (notebook_id, page_idx, tool, points_blob) VALUES (?1, ?2, ?3, ?4)",
            params![notebook_id, page_idx, i64::from(tool.as_u8()), blob],
        )?;
        self.conn.execute(
            "UPDATE notebooks SET updated_at = ?1 WHERE id = ?2",
            params![now_secs(), notebook_id],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn undo_last_stroke(&self, notebook_id: i64, page_idx: u32) -> Result<bool> {
        let deleted = self.conn.execute(
            "DELETE FROM strokes WHERE id = (
                 SELECT id FROM strokes WHERE notebook_id = ?1 AND page_idx = ?2 ORDER BY id DESC LIMIT 1
             )",
            params![notebook_id, page_idx],
        )?;
        Ok(deleted > 0)
    }

    pub fn clear_page(&self, notebook_id: i64, page_idx: u32) -> Result<()> {
        self.conn.execute(
            "DELETE FROM strokes WHERE notebook_id = ?1 AND page_idx = ?2",
            params![notebook_id, page_idx],
        )?;
        Ok(())
    }

    pub fn load_book_annotations(&self, book_id: i64, page_idx: u32) -> Result<Vec<VectorStroke>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, tool, points_blob FROM book_annotations WHERE book_id = ?1 AND page_idx = ?2 ORDER BY id ASC",
        )?;
        let rows = stmt.query_map(params![book_id, page_idx], |row| {
            let id: i64 = row.get(0)?;
            let tool_u8: u8 = row.get::<_, i64>(1)? as u8;
            let blob: Vec<u8> = row.get(2)?;
            Ok(VectorStroke {
                id,
                tool: PenTool::from_u8(tool_u8),
                points: decode_points(&blob),
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn save_book_annotation(
        &self,
        book_id: i64,
        page_idx: u32,
        tool: PenTool,
        points: &[StrokePoint],
    ) -> Result<i64> {
        if points.is_empty() {
            return Ok(0);
        }
        let blob = encode_points(points);
        self.conn.execute(
            "INSERT INTO book_annotations (book_id, page_idx, tool, points_blob) VALUES (?1, ?2, ?3, ?4)",
            params![book_id, page_idx, i64::from(tool.as_u8()), blob],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn clear_book_annotations(&self, book_id: i64, page_idx: u32) -> Result<()> {
        self.conn.execute(
            "DELETE FROM book_annotations WHERE book_id = ?1 AND page_idx = ?2",
            params![book_id, page_idx],
        )?;
        Ok(())
    }
}

/// Draw a fine-stationery page template onto `canvas` inside `rect`.
pub fn draw_template(canvas: &mut Canvas, rect: Rect, template: PageTemplate) {
    canvas.fill_rect(rect, color::WHITE);
    match template {
        PageTemplate::Blank => {}
        PageTemplate::DotGrid => {
            let step = 44;
            let mut y = rect.y + step;
            while y < rect.bottom() - 12 {
                let mut x = rect.x + step;
                while x < rect.right() - 12 {
                    canvas.fill_rect(Rect::new(x, y, 2, 2), color::BORDER_GRAY);
                    x += step;
                }
                y += step;
            }
        }
        PageTemplate::Ruled => {
            canvas.draw_vline(rect.x + 112, rect.y + 16, rect.h - 32, 1, color::LIGHT_GRAY);
            let mut y = rect.y + 64;
            while y < rect.bottom() - 20 {
                canvas.draw_hline(rect.x + 12, y, rect.w - 24, 1, color::LIGHT_GRAY);
                y += 54;
            }
        }
        PageTemplate::Grid => {
            // Fine 3.7mm-proportion stationery graph grid (44px cells, subtle 5-cell accents)
            let step = 44;
            let mut col = 1;
            let mut x = rect.x + step;
            while x < rect.right() - 4 {
                let shade = if col % 5 == 0 {
                    color::LIGHT_GRAY
                } else {
                    color::SOFT_WHITE
                };
                canvas.draw_vline(x, rect.y + 1, rect.h - 2, 1, shade);
                x += step;
                col += 1;
            }
            let mut row = 1;
            let mut y = rect.y + step;
            while y < rect.bottom() - 4 {
                let shade = if row % 5 == 0 {
                    color::LIGHT_GRAY
                } else {
                    color::SOFT_WHITE
                };
                canvas.draw_hline(rect.x + 1, y, rect.w - 2, 1, shade);
                y += step;
                row += 1;
            }
        }
        PageTemplate::DayLog => {
            // Fine 44px stationery graph grid with a left schedule gutter, top focus strip,
            // and quiet bottom reflection band separated by a fine dotted rule.
            let step = 44;
            let gutter_x = rect.x + step * 3;
            let focus_y = rect.y + step * 3;
            let footer_y = rect.bottom() - step * 4;

            let mut x = rect.x + step;
            while x < rect.right() - 4 {
                canvas.draw_vline(x, rect.y + 1, rect.h - 2, 1, color::SOFT_WHITE);
                x += step;
            }
            let mut y = rect.y + step;
            while y < rect.bottom() - 4 {
                canvas.draw_hline(rect.x + 1, y, rect.w - 2, 1, color::SOFT_WHITE);
                y += step;
            }
            // Top focus strip divider (subtle double hairline)
            canvas.draw_hline(rect.x + 1, focus_y, rect.w - 2, 1, color::MUTED_GRAY);
            // Left vertical timeline rule
            canvas.draw_vline(
                gutter_x,
                focus_y,
                (footer_y - focus_y).max(0) as u32,
                1,
                color::LIGHT_GRAY,
            );
            // Subtle horizontal hour ticks every 3 grid rows (132px: 06:00 .. 24:00)
            let mut ty = focus_y + step * 2;
            let mut ticks = 0u32;
            while ty < footer_y - step && ticks < 10 {
                canvas.draw_hline(gutter_x - 8, ty, 16, 1, color::MUTED_GRAY);
                ty += step * 3;
                ticks += 1;
            }
            // Quiet bottom dotted reflection rule
            let mut dx = rect.x + 12;
            while dx < rect.right() - 12 {
                canvas.fill_rect(Rect::new(dx, footer_y, 2, 1), color::MUTED_GRAY);
                dx += 8;
            }
        }
        PageTemplate::Cornell => {
            // Subtle stationery margin & summary split over fine grid
            let step = 44;
            let header_y = rect.y + step * 3;
            let footer_y = rect.bottom() - step * 5;
            let cue_x = rect.x + step * 7;

            // Fine grid across the notes region
            let mut x = rect.x + step;
            while x < rect.right() - 4 {
                canvas.draw_vline(x, rect.y + 1, rect.h - 2, 1, color::SOFT_WHITE);
                x += step;
            }
            let mut y = rect.y + step;
            while y < rect.bottom() - 4 {
                canvas.draw_hline(rect.x + 1, y, rect.w - 2, 1, color::SOFT_WHITE);
                y += step;
            }
            // Quiet graphite structural divisions
            canvas.draw_hline(rect.x + 1, header_y, rect.w - 2, 1, color::MUTED_GRAY);
            canvas.draw_hline(rect.x + 1, footer_y, rect.w - 2, 1, color::MUTED_GRAY);
            canvas.draw_vline(cue_x, header_y, (footer_y - header_y) as u32, 1, color::MUTED_GRAY);
        }
    }
    canvas.stroke_rect(rect, 1, color::BORDER_GRAY);
}

/// Replay a vector stroke onto `canvas` offset by `(rect.x, rect.y)`.
pub fn render_stroke(canvas: &mut Canvas, rect: Rect, stroke: &VectorStroke) {
    let gray = stroke.tool.gray();
    if stroke.points.len() == 1 {
        let p = stroke.points[0];
        let r = (stroke.tool.stroke_width(p.pressure) / 2).max(1);
        canvas.fill_circle(rect.x + i32::from(p.x), rect.y + i32::from(p.y), r, gray);
        return;
    }
    for win in stroke.points.windows(2) {
        let a = win[0];
        let b = win[1];
        let w = stroke.tool.stroke_width(b.pressure);
        canvas.draw_line(
            rect.x + i32::from(a.x),
            rect.y + i32::from(a.y),
            rect.x + i32::from(b.x),
            rect.y + i32::from(b.y),
            w,
            gray,
        );
    }
}

/// Export a notebook page to a crisp vector `.svg` file.
pub fn export_page_svg(
    out_dir: &Path,
    notebook_title: &str,
    page_idx: u32,
    width: u32,
    height: u32,
    strokes: &[VectorStroke],
) -> Result<PathBuf> {
    fs::create_dir_all(out_dir)?;
    let safe_name: String = notebook_title
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let path = out_dir.join(format!("{safe_name}_p{:03}.svg", page_idx + 1));

    let mut svg = String::new();
    let _ = writeln!(
        svg,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} {height}" width="{width}" height="{height}">"#
    );
    let _ = writeln!(svg, r##"  <rect width="100%" height="100%" fill="#ffffff"/>"##);
    for s in strokes {
        if s.points.is_empty() {
            continue;
        }
        let color_hex = match s.tool {
            PenTool::FinePen | PenTool::MediumPen => "#000000",
            PenTool::Marker => "#888888",
            PenTool::Eraser => "#ffffff",
        };
        let avg_p: u32 = s.points.iter().map(|p| u32::from(p.pressure)).sum::<u32>()
            / (s.points.len() as u32);
        let sw = s.tool.stroke_width(avg_p as u16);
        let mut pts = String::new();
        for p in &s.points {
            let _ = write!(pts, "{},{} ", p.x, p.y);
        }
        let _ = writeln!(
            svg,
            r#"  <polyline fill="none" stroke="{color_hex}" stroke-width="{sw}" stroke-linecap="round" stroke-linejoin="round" points="{}"/>"#,
            pts.trim_end()
        );
    }
    svg.push_str("</svg>\n");
    fs::write(&path, svg)?;
    Ok(path)
}

fn encode_points(points: &[StrokePoint]) -> Vec<u8> {
    let mut out = Vec::with_capacity(points.len() * 6);
    for p in points {
        out.extend_from_slice(&p.x.to_le_bytes());
        out.extend_from_slice(&p.y.to_le_bytes());
        out.extend_from_slice(&p.pressure.to_le_bytes());
    }
    out
}

fn decode_points(blob: &[u8]) -> Vec<StrokePoint> {
    blob.as_chunks::<6>()
        .0
        .iter()
        .map(|c| StrokePoint {
            x: i16::from_le_bytes([c[0], c[1]]),
            y: i16::from_le_bytes([c[2], c[3]]),
            pressure: u16::from_le_bytes([c[4], c[5]]),
        })
        .collect()
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_db_persists_undoes_and_exports_svg() {
        let db = NotesDb::open_in_memory().unwrap();
        let nbs = db.list_notebooks().unwrap();
        assert_eq!(nbs.len(), 2);

        let nb_id = nbs[0].id;
        let pts = vec![
            StrokePoint { x: 40, y: 60, pressure: 2200 },
            StrokePoint { x: 180, y: 120, pressure: 2600 },
            StrokePoint { x: 320, y: 90, pressure: 1900 },
        ];
        db.save_stroke(nb_id, 0, PenTool::MediumPen, &pts).unwrap();
        let loaded = db.load_strokes(nb_id, 0).unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].points, pts);

        let tmp = std::env::temp_dir().join(format!("eidolon_svg_{}", std::process::id()));
        let svg_path = export_page_svg(&tmp, "Quick Notes", 0, 1352, 1400, &loaded).unwrap();
        let svg_text = fs::read_to_string(&svg_path).unwrap();
        assert!(svg_text.contains("<polyline"));
        assert!(svg_text.contains("40,60 180,120 320,90"));
        let _ = fs::remove_dir_all(&tmp);

        assert!(db.undo_last_stroke(nb_id, 0).unwrap());
        assert!(db.load_strokes(nb_id, 0).unwrap().is_empty());
    }

    #[test]
    fn book_annotations_persist_and_clear() {
        let db = NotesDb::open_in_memory().unwrap();
        let pts = vec![
            StrokePoint { x: 100, y: 200, pressure: 2100 },
            StrokePoint { x: 240, y: 210, pressure: 2300 },
        ];
        db.save_book_annotation(42, 3, PenTool::FinePen, &pts).unwrap();
        let loaded = db.load_book_annotations(42, 3).unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].points, pts);
        assert!(db.load_book_annotations(42, 4).unwrap().is_empty());

        db.clear_book_annotations(42, 3).unwrap();
        assert!(db.load_book_annotations(42, 3).unwrap().is_empty());
    }
}
