//! HTTP client for fetching OPDS 1.2 feeds, Stremio-style `manifest.json`
//! catalogs, and streaming EPUB/CBZ/PDF downloads to local storage.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{bail, Context, Result};

use crate::manifest::{manifest_base_url, AddonManifest, CatalogResponse, DownloadResponse};
use crate::opds::{parse_opds_feed, resolve_url};
use crate::registry::{AddonKind, AddonProvider};
use crate::CatalogItem;

#[derive(Debug, Clone)]
pub struct CatalogBrowseResult {
    pub feed_title: String,
    pub items: Vec<CatalogItem>,
}

fn http_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(8))
        .timeout_read(Duration::from_secs(20))
        .user_agent("Eidolon/0.1 (Kobo Sage)")
        .build()
}

/// Fetch a provider's catalog (supports both OPDS 1.2 Atom XML and Eidolon's
/// Stremio-style `manifest.json` HTTP JSON protocol).
pub fn fetch_provider_catalog(provider: &AddonProvider) -> Result<CatalogBrowseResult> {
    let agent = http_agent();
    match provider.kind {
        AddonKind::Opds => fetch_opds_url(&agent, &provider.url),
        AddonKind::Manifest => fetch_manifest_catalog(&agent, &provider.url),
    }
}

pub fn fetch_opds_url(agent: &ureq::Agent, url: &str) -> Result<CatalogBrowseResult> {
    let xml = agent
        .get(url)
        .call()
        .with_context(|| format!("OPDS GET failed for {url}"))?
        .into_string()?;
    let feed = parse_opds_feed(&xml, url)?;
    let items = feed
        .entries
        .into_iter()
        .map(|e| CatalogItem {
            id: e.id,
            title: e.title,
            author: e.author,
            format: e.format,
            summary: e.summary,
            download_url: e.download_url,
            nav_url: e.nav_url,
        })
        .collect();
    Ok(CatalogBrowseResult {
        feed_title: if feed.title.is_empty() {
            "OPDS Catalog".to_string()
        } else {
            feed.title
        },
        items,
    })
}

fn fetch_manifest_catalog(agent: &ureq::Agent, manifest_url: &str) -> Result<CatalogBrowseResult> {
    let manifest: AddonManifest = agent
        .get(manifest_url)
        .call()
        .with_context(|| format!("failed to fetch addon manifest {manifest_url}"))?
        .into_json()?;

    let base = manifest_base_url(manifest_url);
    let Some(first_cat) = manifest.catalogs.first() else {
        return Ok(CatalogBrowseResult {
            feed_title: manifest.name,
            items: Vec::new(),
        });
    };

    let cat_url = format!("{base}/catalog/{}/{}.json", first_cat.kind, first_cat.id);
    let cat_resp: CatalogResponse = agent
        .get(&cat_url)
        .call()
        .with_context(|| format!("failed to fetch catalog {cat_url}"))?
        .into_json()?;

    let mut items = Vec::with_capacity(cat_resp.metas.len());
    for m in cat_resp.metas {
        let dl_url = match m.download_url {
            Some(u) => Some(resolve_url(&cat_url, &u)),
            None => {
                // Fall back to `/download/<type>/<id>.json` if item did not inline download_url
                let dl_endpoint = format!("{base}/download/{}/{}.json", first_cat.kind, m.id);
                agent
                    .get(&dl_endpoint)
                    .call()
                    .ok()
                    .and_then(|r| r.into_json::<DownloadResponse>().ok())
                    .and_then(|d| d.files.into_iter().next())
                    .map(|f| resolve_url(&dl_endpoint, &f.url))
            }
        };
        items.push(CatalogItem {
            id: m.id,
            title: m.title,
            author: if m.author.is_empty() {
                manifest.name.clone()
            } else {
                m.author
            },
            format: m.format.to_ascii_uppercase(),
            summary: m.description,
            download_url: dl_url,
            nav_url: None,
        });
    }

    Ok(CatalogBrowseResult {
        feed_title: format!("{} — {}", manifest.name, first_cat.name),
        items,
    })
}

/// Stream a book or manga archive (`EPUB`, `CBZ`, `PDF`) from `url` into `dest_dir`.
pub fn download_asset(url: &str, title: &str, format: &str, dest_dir: &Path) -> Result<PathBuf> {
    if !url.starts_with("http://") && !url.starts_with("https://") {
        bail!("unsupported download scheme (only http/https allowed): {url}");
    }
    fs::create_dir_all(dest_dir)?;

    let ext = match format.to_ascii_uppercase().as_str() {
        "CBZ" => "cbz",
        "PDF" => "pdf",
        "TXT" => "txt",
        _ => "epub",
    };
    let stem: String = title
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .take(64)
        .collect();
    let filename = format!("{}.{ext}", if stem.is_empty() { "download" } else { &stem });
    let dest_path = dest_dir.join(filename);

    let agent = http_agent();
    let resp = agent
        .get(url)
        .call()
        .with_context(|| format!("failed to download {url}"))?;
    let mut reader = resp.into_reader();
    let mut out = File::create(&dest_path)?;
    io::copy(&mut reader, &mut out)?;
    Ok(dest_path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn fetches_stremio_style_manifest_catalog_and_downloads_file_end_to_end() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let server = thread::spawn(move || {
            for _ in 0..3 {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let mut req_buf = [0u8; 2048];
                let n = stream.read(&mut req_buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&req_buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");

                let (ctype, body): (&str, Vec<u8>) = match path {
                    "/manifest.json" => (
                        "application/json",
                        br#"{"id":"indie.oc","name":"Indie OC Zines","version":"1.0.0","description":"Creator-published works","catalogs":[{"type":"manga","id":"latest","name":"Latest Releases"}]}"#.to_vec(),
                    ),
                    "/catalog/manga/latest.json" => (
                        "application/json",
                        br#"{"metas":[{"id":"zine-01","title":"Starlight Drifter #1","author":"Creator A","format":"CBZ","description":"Original sci-fi comic.","download_url":"/files/starlight.cbz"}]}"#.to_vec(),
                    ),
                    "/files/starlight.cbz" => ("application/octet-stream", b"PK\x03\x04DEMO_CBZ".to_vec()),
                    _ => ("text/plain", b"not found".to_vec()),
                };
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(&body);
            }
        });

        let provider = AddonProvider {
            id: "indie.oc".to_string(),
            name: "Indie OC Zines".to_string(),
            kind: AddonKind::Manifest,
            url: format!("http://{addr}/manifest.json"),
            description: "Local test server".to_string(),
            enabled: true,
        };

        let browse = fetch_provider_catalog(&provider).unwrap();
        assert_eq!(browse.items.len(), 1);
        assert_eq!(browse.items[0].title, "Starlight Drifter #1");
        assert_eq!(browse.items[0].format, "CBZ");

        let dl_url = browse.items[0].download_url.as_ref().unwrap();
        let tmp = std::env::temp_dir().join(format!("eidolon_dl_{}", std::process::id()));
        let saved = download_asset(dl_url, &browse.items[0].title, "CBZ", &tmp).unwrap();
        assert_eq!(fs::read(&saved).unwrap(), b"PK\x03\x04DEMO_CBZ");

        let _ = fs::remove_dir_all(&tmp);
        let _ = server.join();
    }
}
