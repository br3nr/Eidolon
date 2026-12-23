//! Standard OPDS 1.2 Atom XML feed parser (`quick-xml`).

use anyhow::Result;
use quick_xml::events::Event;
use quick_xml::Reader;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OpdsEntry {
    pub id: String,
    pub title: String,
    pub author: String,
    pub summary: String,
    pub format: String,
    pub download_url: Option<String>,
    pub nav_url: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OpdsFeed {
    pub title: String,
    pub next_url: Option<String>,
    pub entries: Vec<OpdsEntry>,
}

pub fn parse_opds_feed(xml: &str, base_url: &str) -> Result<OpdsFeed> {
    let mut reader = Reader::from_str(xml);
    let mut buf = Vec::new();
    let mut feed = OpdsFeed::default();

    let mut in_entry = false;
    let mut in_author = false;
    let mut cur_tag = String::new();
    let mut cur_entry = OpdsEntry::default();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let tag = local_name_str(e.name().as_ref());
                match tag.as_str() {
                    "entry" => {
                        in_entry = true;
                        cur_entry = OpdsEntry::default();
                    }
                    "author" if in_entry => in_author = true,
                    "link" => handle_link(&e, base_url, in_entry, &mut feed, &mut cur_entry),
                    _ => cur_tag = tag,
                }
            }
            Ok(Event::Empty(e)) => {
                let tag = local_name_str(e.name().as_ref());
                if tag == "link" {
                    handle_link(&e, base_url, in_entry, &mut feed, &mut cur_entry);
                }
            }
            Ok(Event::Text(t)) => {
                let text = t.unescape().unwrap_or_default().trim().to_string();
                if text.is_empty() {
                    continue;
                }
                if !in_entry {
                    if cur_tag == "title" && feed.title.is_empty() {
                        feed.title = text;
                    }
                } else {
                    match cur_tag.as_str() {
                        "id" if cur_entry.id.is_empty() => cur_entry.id = text,
                        "title" if cur_entry.title.is_empty() => cur_entry.title = text,
                        "name" if in_author && cur_entry.author.is_empty() => cur_entry.author = text,
                        "summary" | "content" if cur_entry.summary.is_empty() => {
                            cur_entry.summary = text;
                        }
                        _ => {}
                    }
                }
            }
            Ok(Event::End(e)) => {
                let tag = local_name_str(e.name().as_ref());
                match tag.as_str() {
                    "entry" => {
                        in_entry = false;
                        in_author = false;
                        if cur_entry.author.is_empty() {
                            cur_entry.author = "Catalog Entry".to_string();
                        }
                        if cur_entry.format.is_empty() {
                            cur_entry.format = if cur_entry.nav_url.is_some() {
                                "FEED".to_string()
                            } else {
                                "EPUB".to_string()
                            };
                        }
                        if !cur_entry.title.is_empty() {
                            feed.entries.push(std::mem::take(&mut cur_entry));
                        }
                    }
                    "author" => in_author = false,
                    _ => cur_tag.clear(),
                }
            }
            Ok(Event::Eof) => break,
            Err(err) => return Err(err.into()),
            _ => {}
        }
        buf.clear();
    }

    Ok(feed)
}

fn handle_link(
    e: &quick_xml::events::BytesStart<'_>,
    base_url: &str,
    in_entry: bool,
    feed: &mut OpdsFeed,
    entry: &mut OpdsEntry,
) {
    let mut rel = String::new();
    let mut mime = String::new();
    let mut href = String::new();

    for attr in e.attributes().flatten() {
        match attr.key.as_ref() {
            b"rel" => rel = String::from_utf8_lossy(&attr.value).into_owned(),
            b"type" => mime = String::from_utf8_lossy(&attr.value).into_owned(),
            b"href" => href = String::from_utf8_lossy(&attr.value).into_owned(),
            _ => {}
        }
    }
    if href.is_empty() {
        return;
    }
    let resolved = resolve_url(base_url, &href);

    if !in_entry {
        if rel == "next" && feed.next_url.is_none() {
            feed.next_url = Some(resolved);
        }
        return;
    }

    if rel.contains("acquisition") {
        let fmt = if mime.contains("epub") || href.to_ascii_lowercase().ends_with(".epub") {
            Some("EPUB")
        } else if mime.contains("comicbook+zip") || href.to_ascii_lowercase().ends_with(".cbz") {
            Some("CBZ")
        } else if mime.contains("pdf") || href.to_ascii_lowercase().ends_with(".pdf") {
            Some("PDF")
        } else {
            None
        };
        if let Some(f) = fmt {
            // Prefer EPUB/CBZ over PDF if multiple acquisition links exist
            if entry.download_url.is_none() || (entry.format == "PDF" && f != "PDF") {
                entry.download_url = Some(resolved);
                entry.format = f.to_string();
            }
        }
    } else if mime.contains("atom+xml") && entry.nav_url.is_none() {
        entry.nav_url = Some(resolved);
    }
}

pub fn resolve_url(base: &str, href: &str) -> String {
    if href.starts_with("http://") || href.starts_with("https://") {
        return href.to_string();
    }
    let Some(scheme_pos) = base.find("://") else {
        return href.to_string();
    };
    let after_scheme = &base[scheme_pos + 3..];
    let origin = match after_scheme.find('/') {
        Some(slash) => &base[..scheme_pos + 3 + slash],
        None => base,
    };
    if href.starts_with('/') {
        format!("{origin}{href}")
    } else {
        let dir = match base.rfind('/') {
            Some(pos) if pos > scheme_pos + 2 => &base[..=pos],
            _ => base,
        };
        format!("{dir}{href}")
    }
}

fn local_name_str(full: &[u8]) -> String {
    let slice = match full.iter().rposition(|&b| b == b':') {
        Some(pos) => &full[pos + 1..],
        None => full,
    };
    String::from_utf8_lossy(slice).to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_opds_acquisition_and_relative_links() {
        let xml = r#"<?xml version="1.0" encoding="utf-8"?>
        <feed xmlns="http://www.w3.org/2005/Atom">
          <title>Standard Ebooks</title>
          <link rel="next" href="/opds/all?page=2" type="application/atom+xml"/>
          <entry>
            <id>urn:book:1</id>
            <title>Meditations</title>
            <author><name>Marcus Aurelius</name></author>
            <summary>Personal philosophical writings.</summary>
            <link rel="http://opds-spec.org/acquisition" type="application/epub+zip" href="/ebooks/meditations.epub"/>
          </entry>
        </feed>"#;
        let feed = parse_opds_feed(xml, "https://standardebooks.org/feeds/opds/all").unwrap();
        assert_eq!(feed.title, "Standard Ebooks");
        assert_eq!(
            feed.next_url.as_deref(),
            Some("https://standardebooks.org/opds/all?page=2")
        );
        assert_eq!(feed.entries.len(), 1);
        assert_eq!(feed.entries[0].title, "Meditations");
        assert_eq!(feed.entries[0].author, "Marcus Aurelius");
        assert_eq!(feed.entries[0].format, "EPUB");
        assert_eq!(
            feed.entries[0].download_url.as_deref(),
            Some("https://standardebooks.org/ebooks/meditations.epub")
        );
    }
}
