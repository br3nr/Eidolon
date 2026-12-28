//! Real EPUB archive loader: parses `container.xml`, `.opf` manifest + spine,
//! extracts chapter titles, and converts XHTML spine documents into clean
//! structured typography blocks for fast pagination.

use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result};
use eidolon_gfx::floyd_steinberg_4bit;
use image::imageops::FilterType;
use quick_xml::events::Event;
use quick_xml::Reader;
use zip::ZipArchive;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextBlock {
    Heading1(String),
    Heading2(String),
    Paragraph(String),
    BlockQuote(String),
    Image {
        width: u32,
        height: u32,
        pixels: Arc<Vec<u8>>,
    },
    Separator,
}

#[derive(Debug, Clone)]
pub struct Chapter {
    pub title: String,
    pub blocks: Vec<TextBlock>,
}

#[derive(Debug, Clone)]
pub struct ParsedTextBook {
    pub title: String,
    pub author: String,
    pub chapters: Vec<Chapter>,
}

/// Ordered image archive entries extracted from a fixed-layout / KCC manga EPUB or KEPUB.
#[derive(Debug, Clone)]
pub struct EpubImageVolume {
    pub title: String,
    pub entries: Vec<String>,
    pub rtl: bool,
}

/// Inspect an `.epub` / `.kepub.epub` archive to determine whether it is an
/// image-based manga/comic EPUB (e.g. KCC fixed-layout XHTML `<img/>` or `<svg><image/>`
/// spine). Returns `Ok(Some(...))` if the book should open in the manga image pipeline.
pub fn extract_epub_image_spine(path: &Path) -> Result<Option<EpubImageVolume>> {
    let file = File::open(path).with_context(|| format!("failed to open {}", path.display()))?;
    let mut zip = ZipArchive::new(file)?;

    // Build a quick lookup set of all ZIP entry names for resolving relative image paths.
    let mut zip_names = std::collections::HashSet::with_capacity(zip.len());
    let mut all_images = Vec::new();
    for i in 0..zip.len() {
        if let Ok(entry) = zip.by_index(i) {
            if entry.is_dir() {
                continue;
            }
            let name = entry.name().to_string();
            if !name.starts_with("__MACOSX") && is_image_path(&name) {
                all_images.push(name.clone());
            }
            zip_names.insert(name);
        }
    }

    let container_xml = match read_zip_string(&mut zip, "META-INF/container.xml") {
        Ok(s) => s,
        Err(_) => return Ok(None),
    };
    let Some(opf_path) = parse_container_opf(&container_xml) else {
        return Ok(None);
    };
    let opf_dir = Path::new(&opf_path)
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default();
    let opf_xml = match read_zip_string(&mut zip, &opf_path) {
        Ok(s) => s,
        Err(_) => return Ok(None),
    };
    let opf = parse_opf_full(&opf_xml);

    let mut spine_images = Vec::new();
    let mut total_text_blocks = 0usize;
    let mut image_only_pages = 0usize;
    let mut visited_spine_pages = 0usize;

    for idref in &opf.spine {
        let Some(href) = opf.manifest.get(idref) else {
            continue;
        };
        let entry_path = join_zip_path(&opf_dir, href);
        if is_image_path(&entry_path) {
            visited_spine_pages += 1;
            image_only_pages += 1;
            if zip_names.contains(&entry_path) {
                spine_images.push(entry_path);
            }
            continue;
        }
        let Ok(xhtml) = read_zip_string(&mut zip, &entry_path) else {
            continue;
        };
        visited_spine_pages += 1;
        let (_title, blocks) = parse_xhtml_blocks(&xhtml);
        let page_dir = Path::new(&entry_path)
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default();
        let imgs = extract_xhtml_images(&xhtml);
        let mut found_for_page = 0usize;
        for rel in imgs {
            let resolved = join_zip_path(&page_dir, &rel);
            if zip_names.contains(&resolved) && is_image_path(&resolved) {
                spine_images.push(resolved);
                found_for_page += 1;
            }
        }
        total_text_blocks += blocks.len();
        if blocks.is_empty() && found_for_page > 0 {
            image_only_pages += 1;
        }
    }

    let title = opf.title.unwrap_or_else(|| {
        path.file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Manga Volume".to_string())
    });

    // Fixed-layout manga EPUB: spine has images with essentially no body prose,
    // or >= 80% of spine pages are image-only pages.
    let mostly_images = visited_spine_pages >= 3
        && !spine_images.is_empty()
        && (total_text_blocks <= 3 || image_only_pages * 5 >= visited_spine_pages * 4);
    if mostly_images || (total_text_blocks == 0 && !spine_images.is_empty()) {
        return Ok(Some(EpubImageVolume {
            title,
            entries: spine_images,
            rtl: opf.rtl.unwrap_or(true),
        }));
    }

    // Fallback: if zero readable prose was found in the spine at all, yet the EPUB
    // archive contains image pages, fall back to naturally sorted archive images.
    if total_text_blocks == 0 && !all_images.is_empty() {
        all_images.sort_by(|a, b| crate::manga::natural_cmp(a, b));
        return Ok(Some(EpubImageVolume {
            title,
            entries: all_images,
            rtl: opf.rtl.unwrap_or(true),
        }));
    }

    Ok(None)
}

type DecodedInlineImage = (u32, u32, Arc<Vec<u8>>);

/// Load and parse an `.epub` file into ordered chapters and text blocks.
pub fn load_epub(path: &Path) -> Result<ParsedTextBook> {
    let file = File::open(path).with_context(|| format!("failed to open {}", path.display()))?;
    let mut zip = ZipArchive::new(file)?;

    let container_xml = read_zip_string(&mut zip, "META-INF/container.xml")?;
    let opf_path = parse_container_opf(&container_xml)
        .ok_or_else(|| anyhow::anyhow!("EPUB missing rootfile in META-INF/container.xml"))?;
    let opf_dir = Path::new(&opf_path)
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default();

    let opf_xml = read_zip_string(&mut zip, &opf_path)?;
    let opf = parse_opf_full(&opf_xml);

    const MAX_INLINE_IMAGES: usize = 64;
    let mut inline_img_count = 0usize;
    let mut img_cache: HashMap<String, Option<DecodedInlineImage>> = HashMap::new();

    let mut chapters = Vec::new();
    for (idx, idref) in opf.spine.iter().enumerate() {
        let Some(href) = opf.manifest.get(idref) else {
            continue;
        };
        let entry_path = join_zip_path(&opf_dir, href);
        let Ok(xhtml) = read_zip_string(&mut zip, &entry_path) else {
            continue;
        };
        let page_dir = Path::new(&entry_path)
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default();

        let (detected_title, blocks) = parse_xhtml_blocks_with_images(&xhtml, |rel_src| {
            let resolved = join_zip_path(&page_dir, rel_src);
            if !is_image_path(&resolved) {
                return None;
            }
            if let Some(cached) = img_cache.get(&resolved) {
                return cached.clone();
            }
            if inline_img_count >= MAX_INLINE_IMAGES {
                return None;
            }
            let decoded = load_dithered_inline_image(&mut zip, &resolved);
            if decoded.is_some() {
                inline_img_count += 1;
            }
            img_cache.insert(resolved, decoded.clone());
            decoded
        });
        if blocks.is_empty() {
            continue;
        }
        let title = detected_title.unwrap_or_else(|| format!("Chapter {}", idx + 1));
        chapters.push(Chapter { title, blocks });
    }

    if chapters.is_empty() {
        chapters.push(Chapter {
            title: "Empty Document".to_string(),
            blocks: vec![TextBlock::Paragraph(
                "No readable XHTML spine sections were found in this EPUB.".to_string(),
            )],
        });
    }

    Ok(ParsedTextBook {
        title: opf.title.unwrap_or_else(|| {
            path.file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Untitled".to_string())
        }),
        author: opf.author.unwrap_or_else(|| "Unknown Author".to_string()),
        chapters,
    })
}

/// Load a plain `.txt` or `.md` file into structured chapters/paragraphs.
pub fn load_plain_text(path: &Path) -> Result<ParsedTextBook> {
    let content = std::fs::read_to_string(path)?;
    let title = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Document".to_string());
    Ok(parse_markdown_like(&title, "Local File", &content))
}

pub fn parse_markdown_like(title: &str, author: &str, content: &str) -> ParsedTextBook {
    let mut chapters: Vec<Chapter> = Vec::new();
    let mut cur_title = title.to_string();
    let mut cur_blocks: Vec<TextBlock> = Vec::new();
    let mut para_buf = String::new();

    let flush_para = |buf: &mut String, blocks: &mut Vec<TextBlock>| {
        let trimmed = buf.trim();
        if !trimmed.is_empty() {
            blocks.push(TextBlock::Paragraph(trimmed.to_string()));
        }
        buf.clear();
    };

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            flush_para(&mut para_buf, &mut cur_blocks);
        } else if let Some(h1) = line.strip_prefix("# ") {
            flush_para(&mut para_buf, &mut cur_blocks);
            if !cur_blocks.is_empty() {
                chapters.push(Chapter {
                    title: cur_title,
                    blocks: std::mem::take(&mut cur_blocks),
                });
            }
            cur_title = h1.trim().to_string();
            cur_blocks.push(TextBlock::Heading1(cur_title.clone()));
        } else if let Some(h2) = line.strip_prefix("## ") {
            flush_para(&mut para_buf, &mut cur_blocks);
            cur_blocks.push(TextBlock::Heading2(h2.trim().to_string()));
        } else if let Some(q) = line.strip_prefix("> ") {
            flush_para(&mut para_buf, &mut cur_blocks);
            cur_blocks.push(TextBlock::BlockQuote(q.trim().to_string()));
        } else if line == "---" || line == "***" {
            flush_para(&mut para_buf, &mut cur_blocks);
            cur_blocks.push(TextBlock::Separator);
        } else {
            if !para_buf.is_empty() {
                para_buf.push(' ');
            }
            para_buf.push_str(line);
        }
    }
    flush_para(&mut para_buf, &mut cur_blocks);
    if !cur_blocks.is_empty() || chapters.is_empty() {
        chapters.push(Chapter {
            title: cur_title,
            blocks: cur_blocks,
        });
    }

    ParsedTextBook {
        title: title.to_string(),
        author: author.to_string(),
        chapters,
    }
}

/// Built-in public-domain sample text (Henry David Thoreau, *Walden*, 1854)
/// used for headless simulator snapshots and unit tests.
pub fn build_demo_text_book(title: &str, author: &str) -> ParsedTextBook {
    let text = "\
# I. Reading

With a little more deliberation in the choice of their pursuits, all men would perhaps become essentially students and observers, for certainly their nature and destiny are interesting to all alike. In accumulating property for ourselves or our posterity, in founding a family or a state, or acquiring fame even, we are mortal; but in dealing with truth we are immortal, and need fear no change nor accident.

> Books are the treasured wealth of the world and the fit inheritance of generations and nations.

To read well, that is, to read true books in a true spirit, is a noble exercise, and one that will task the reader more than any exercise which the customs of the day esteem. It requires a training such as the athletes underwent, the steady intention almost of the whole life to this object. Books must be read as deliberately and reservedly as they were written.

---

## On Quiet Hours

The student may read Homer or Aeschylus in the Greek without danger of dissipation or luxuriousness, for it implies that he in some measure emulate their heroes, and consecrate morning hours to their pages. The heroic books, even if printed in the character of our mother tongue, will always be in a language dead to degenerate times; and we must laboriously seek the meaning of each word and line.

# II. Solitude

This is a delicious evening, when the whole body is one sense, and imbibes delight through every pore. I go and come with a strange liberty in Nature, a part of herself. As I walk along the stony shore of the pond in my shirt-sleeves, though it is cool as well as cloudy and windy, and I see nothing special to attract me, all the elements are unusually congenial to me.

The bullfrogs trump to usher in the night, and the note of the whippoorwill is borne on the rippling wind from over the water. Sympathy with the fluttering alder and poplar leaves almost takes away my breath; yet, like the lake, my serenity is rippled but not ruffled.

# III. Where I Lived

Morning is when I am awake and there is a dawn in me. Moral reform is the effort to throw off sleep. Why is it that men give so poor an account of their day if they have not been slumbering? The millions are awake enough for physical labor; but only one in a million is awake enough for effective intellectual exertion, only one in a hundred millions to a poetic or divine life. To be awake is to be alive.";
    parse_markdown_like(title, author, text)
}

fn read_zip_string(zip: &mut ZipArchive<File>, name: &str) -> Result<String> {
    let mut entry = zip.by_name(name)?;
    let mut s = String::new();
    entry.read_to_string(&mut s)?;
    Ok(s)
}

fn join_zip_path(dir: &Path, href: &str) -> String {
    let clean_href = href.split('#').next().unwrap_or(href);
    let decoded = clean_href.replace("%20", " ");
    let joined: PathBuf = if dir.as_os_str().is_empty() {
        PathBuf::from(decoded)
    } else {
        dir.join(decoded)
    };
    // Normalize simple `..` components inside EPUB relative paths
    let mut parts: Vec<String> = Vec::new();
    for comp in joined.components() {
        match comp {
            std::path::Component::ParentDir => {
                parts.pop();
            }
            std::path::Component::Normal(s) => parts.push(s.to_string_lossy().into_owned()),
            _ => {}
        }
    }
    parts.join("/")
}

fn parse_container_opf(xml: &str) -> Option<String> {
    let mut reader = Reader::from_str(xml);
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Empty(e)) | Ok(Event::Start(e))
                if e.name().as_ref().ends_with(b"rootfile") =>
            {
                for attr in e.attributes().flatten() {
                    if attr.key.as_ref() == b"full-path" {
                        return Some(String::from_utf8_lossy(&attr.value).into_owned());
                    }
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    None
}

struct ParsedOpf {
    title: Option<String>,
    author: Option<String>,
    manifest: HashMap<String, String>,
    spine: Vec<String>,
    rtl: Option<bool>,
}

fn parse_opf_full(xml: &str) -> ParsedOpf {
    let mut reader = Reader::from_str(xml);
    let mut buf = Vec::new();
    let mut in_title = false;
    let mut in_creator = false;

    let mut out = ParsedOpf {
        title: None,
        author: None,
        manifest: HashMap::new(),
        spine: Vec::new(),
        rtl: None,
    };

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let name = e.name();
                let local = local_name(name.as_ref());
                if local == b"title" {
                    in_title = true;
                } else if local == b"creator" {
                    in_creator = true;
                } else if local == b"spine" {
                    for attr in e.attributes().flatten() {
                        if attr.key.as_ref() == b"page-progression-direction" {
                            let val = String::from_utf8_lossy(&attr.value).to_ascii_lowercase();
                            if val == "rtl" {
                                out.rtl = Some(true);
                            } else if val == "ltr" {
                                out.rtl = Some(false);
                            }
                        }
                    }
                } else if local == b"item" {
                    collect_manifest_item(&e, &mut out.manifest);
                } else if local == b"itemref" {
                    collect_spine_ref(&e, &mut out.spine);
                }
            }
            Ok(Event::Empty(e)) => {
                let name = e.name();
                let local = local_name(name.as_ref());
                if local == b"item" {
                    collect_manifest_item(&e, &mut out.manifest);
                } else if local == b"itemref" {
                    collect_spine_ref(&e, &mut out.spine);
                }
            }
            Ok(Event::Text(t)) => {
                if in_title && out.title.is_none() {
                    let s = t.unescape().unwrap_or_default().trim().to_string();
                    if !s.is_empty() {
                        out.title = Some(s);
                    }
                } else if in_creator && out.author.is_none() {
                    let s = t.unescape().unwrap_or_default().trim().to_string();
                    if !s.is_empty() {
                        out.author = Some(s);
                    }
                }
            }
            Ok(Event::End(e)) => {
                let name = e.name();
                let local = local_name(name.as_ref());
                if local == b"title" {
                    in_title = false;
                } else if local == b"creator" {
                    in_creator = false;
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    out
}

fn collect_manifest_item(
    e: &quick_xml::events::BytesStart<'_>,
    manifest: &mut HashMap<String, String>,
) {
    let mut id = None;
    let mut href = None;
    for attr in e.attributes().flatten() {
        match attr.key.as_ref() {
            b"id" => id = Some(String::from_utf8_lossy(&attr.value).into_owned()),
            b"href" => href = Some(String::from_utf8_lossy(&attr.value).into_owned()),
            _ => {}
        }
    }
    if let (Some(i), Some(h)) = (id, href) {
        manifest.insert(i, h);
    }
}

fn collect_spine_ref(e: &quick_xml::events::BytesStart<'_>, spine: &mut Vec<String>) {
    for attr in e.attributes().flatten() {
        if attr.key.as_ref() == b"idref" {
            spine.push(String::from_utf8_lossy(&attr.value).into_owned());
        }
    }
}

fn local_name(full: &[u8]) -> &[u8] {
    match full.iter().rposition(|&b| b == b':') {
        Some(pos) => &full[pos + 1..],
        None => full,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BlockMode {
    Normal,
    H1,
    H2,
    Quote,
}

fn parse_xhtml_blocks(xhtml: &str) -> (Option<String>, Vec<TextBlock>) {
    parse_xhtml_blocks_with_images(xhtml, |_| None)
}

fn parse_xhtml_blocks_with_images<F>(
    xhtml: &str,
    mut load_img: F,
) -> (Option<String>, Vec<TextBlock>)
where
    F: FnMut(&str) -> Option<(u32, u32, Arc<Vec<u8>>)>,
{
    let mut reader = Reader::from_str(xhtml);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();

    let mut skip_depth = 0usize;
    let mut svg_depth = 0usize;
    let mut in_title_tag = false;
    let mut doc_title: Option<String> = None;
    let mut mode = BlockMode::Normal;
    let mut current = String::new();
    let mut blocks = Vec::new();

    let flush = |cur: &mut String, m: BlockMode, out: &mut Vec<TextBlock>, title: &mut Option<String>| {
        let collapsed: String = cur.split_whitespace().collect::<Vec<_>>().join(" ");
        cur.clear();
        if collapsed.is_empty() {
            return;
        }
        match m {
            BlockMode::H1 => {
                if title.is_none() {
                    *title = Some(collapsed.clone());
                }
                out.push(TextBlock::Heading1(collapsed));
            }
            BlockMode::H2 => {
                if title.is_none() {
                    *title = Some(collapsed.clone());
                }
                out.push(TextBlock::Heading2(collapsed));
            }
            BlockMode::Quote => out.push(TextBlock::BlockQuote(collapsed)),
            BlockMode::Normal => out.push(TextBlock::Paragraph(collapsed)),
        }
    };

    let extract_src = |e: &quick_xml::events::BytesStart<'_>| -> Option<String> {
        for attr in e.attributes().flatten() {
            let key = local_name(attr.key.as_ref());
            if key == b"src" || key == b"href" {
                let val = String::from_utf8_lossy(&attr.value).trim().to_string();
                if !val.is_empty() && !val.starts_with("data:") {
                    return Some(val);
                }
            }
        }
        None
    };

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let tag = String::from_utf8_lossy(local_name(e.name().as_ref())).to_ascii_lowercase();
                match tag.as_str() {
                    "head" | "style" | "script" => skip_depth += 1,
                    "svg" => svg_depth += 1,
                    "title" => in_title_tag = true,
                    "img" | "image" if skip_depth == 0 => {
                        if let Some(src) = extract_src(&e) {
                            if let Some((width, height, pixels)) = load_img(&src) {
                                flush(&mut current, mode, &mut blocks, &mut doc_title);
                                blocks.push(TextBlock::Image {
                                    width,
                                    height,
                                    pixels,
                                });
                            }
                        }
                    }
                    "h1" => {
                        flush(&mut current, mode, &mut blocks, &mut doc_title);
                        mode = BlockMode::H1;
                    }
                    "h2" | "h3" | "h4" => {
                        flush(&mut current, mode, &mut blocks, &mut doc_title);
                        mode = BlockMode::H2;
                    }
                    "blockquote" => {
                        flush(&mut current, mode, &mut blocks, &mut doc_title);
                        mode = BlockMode::Quote;
                    }
                    "p" | "div" | "li" | "section" | "article" => {
                        flush(&mut current, mode, &mut blocks, &mut doc_title);
                    }
                    _ => {}
                }
            }
            Ok(Event::Empty(e)) => {
                let tag = String::from_utf8_lossy(local_name(e.name().as_ref())).to_ascii_lowercase();
                if tag == "hr" {
                    flush(&mut current, mode, &mut blocks, &mut doc_title);
                    blocks.push(TextBlock::Separator);
                } else if tag == "br" {
                    current.push(' ');
                } else if (tag == "img" || tag == "image") && skip_depth == 0 {
                    if let Some(src) = extract_src(&e) {
                        if let Some((width, height, pixels)) = load_img(&src) {
                            flush(&mut current, mode, &mut blocks, &mut doc_title);
                            blocks.push(TextBlock::Image {
                                width,
                                height,
                                pixels,
                            });
                        }
                    }
                }
            }
            Ok(Event::End(e)) => {
                let tag = String::from_utf8_lossy(local_name(e.name().as_ref())).to_ascii_lowercase();
                match tag.as_str() {
                    "head" | "style" | "script" => {
                        skip_depth = skip_depth.saturating_sub(1);
                    }
                    "svg" => {
                        svg_depth = svg_depth.saturating_sub(1);
                    }
                    "title" => in_title_tag = false,
                    "h1" | "h2" | "h3" | "h4" | "blockquote" => {
                        flush(&mut current, mode, &mut blocks, &mut doc_title);
                        mode = BlockMode::Normal;
                    }
                    "p" | "div" | "li" => {
                        flush(&mut current, mode, &mut blocks, &mut doc_title);
                    }
                    _ => {}
                }
            }
            Ok(Event::Text(t)) => {
                let text = t.unescape().unwrap_or_default();
                if in_title_tag && doc_title.is_none() {
                    let s = text.trim();
                    if !s.is_empty() {
                        doc_title = Some(s.to_string());
                    }
                } else if skip_depth == 0 && svg_depth == 0 {
                    current.push_str(&text);
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    flush(&mut current, mode, &mut blocks, &mut doc_title);

    (doc_title, blocks)
}

/// Decode, scale, and 4-bit Floyd-Steinberg dither an inline EPUB chapter illustration.
fn load_dithered_inline_image(
    zip: &mut ZipArchive<File>,
    entry_path: &str,
) -> Option<(u32, u32, Arc<Vec<u8>>)> {
    const MAX_IMAGE_BYTES: u64 = 12 * 1024 * 1024;
    const MAX_W: u32 = 1080;
    const MAX_H: u32 = 1040;

    let mut entry = zip.by_name(entry_path).ok()?;
    if entry.size() > MAX_IMAGE_BYTES {
        return None;
    }
    let mut bytes = Vec::with_capacity(entry.size() as usize);
    entry.read_to_end(&mut bytes).ok()?;

    let img = image::load_from_memory(&bytes).ok()?;
    let (w, h) = (img.width(), img.height());
    // Skip tiny spacer GIFs / decorative bullet icons.
    if w < 32 || h < 32 {
        return None;
    }

    let scale = (MAX_W as f32 / w as f32).min(MAX_H as f32 / h as f32).min(1.5);
    let nw = ((w as f32 * scale).round() as u32).clamp(32, MAX_W);
    let nh = ((h as f32 * scale).round() as u32).clamp(32, MAX_H);
    let gray = if nw != w || nh != h {
        img.resize_exact(nw, nh, FilterType::Triangle).to_luma8()
    } else {
        img.to_luma8()
    };
    let mut raw = gray.into_raw();
    floyd_steinberg_4bit(&mut raw, nw as usize, nh as usize);
    Some((nw, nh, Arc::new(raw)))
}

fn is_image_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".jpg")
        || lower.ends_with(".jpeg")
        || lower.ends_with(".png")
        || lower.ends_with(".webp")
        || lower.ends_with(".gif")
}

/// Extract ordered `src` / `href` / `xlink:href` image references from XHTML (`<img>` and `<svg><image>`).
fn extract_xhtml_images(xhtml: &str) -> Vec<String> {
    let mut reader = Reader::from_str(xhtml);
    reader.config_mut().check_end_names = false;
    let mut buf = Vec::new();
    let mut out = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Empty(e)) | Ok(Event::Start(e)) => {
                let tag = String::from_utf8_lossy(local_name(e.name().as_ref())).to_ascii_lowercase();
                if tag == "img" || tag == "image" {
                    for attr in e.attributes().flatten() {
                        let key = local_name(attr.key.as_ref());
                        if key == b"src" || key == b"href" {
                            let val = String::from_utf8_lossy(&attr.value).trim().to_string();
                            if !val.is_empty() && !val.starts_with("data:") {
                                out.push(val);
                            }
                        }
                    }
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    out
}
