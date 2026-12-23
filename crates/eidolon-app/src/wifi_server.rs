//! Built-in zero-dependency Wi-Fi Drop & Wireless OTA Update HTTP server.
//!
//! Activated on demand via Controls -> "Wi-Fi Drop" so books, `addons.json`,
//! exported `.svg` notes, and newly built ARMv7 `eidolon` binaries can be
//! transferred over local Wi-Fi without USB or SSH.

use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};

#[derive(Debug, Clone)]
pub enum WifiServerEvent {
    BookUploaded(PathBuf),
    AddonsUpdated,
    ApplyOtaUpdate,
}

#[derive(Clone)]
pub struct WifiServerConfig {
    pub bind_addr: String,
    pub pin: String,
    pub data_dir: PathBuf,
    pub downloads_dir: PathBuf,
    pub notes_dir: PathBuf,
    pub addons_path: PathBuf,
}

pub struct WifiServerHandle {
    pub port: u16,
    pub pin: String,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl WifiServerHandle {
    pub fn start(cfg: WifiServerConfig, tx: mpsc::Sender<WifiServerEvent>) -> Result<Self> {
        let listener = TcpListener::bind(&cfg.bind_addr)
            .with_context(|| format!("failed to bind Wi-Fi server on {}", cfg.bind_addr))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();
        let pin = cfg.pin.clone();

        let thread = thread::spawn(move || {
            while !stop_bg.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _peer)) => {
                        let cfg_c = cfg.clone();
                        let tx_c = tx.clone();
                        let _ = handle_connection(stream, &cfg_c, &tx_c);
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(60));
                    }
                    Err(_) => {
                        thread::sleep(Duration::from_millis(120));
                    }
                }
            }
        });

        Ok(Self {
            port,
            pin,
            stop,
            thread: Some(thread),
        })
    }

    pub fn stop(mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.thread.take() {
            let _ = h.join();
        }
    }
}

impl Drop for WifiServerHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Generate a friendly 4-digit session PIN (1000..=9999).
pub fn generate_session_pin() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(4829);
    let pid = std::process::id();
    let pin = 1000 + ((nanos ^ pid.wrapping_mul(2654435761)) % 9000);
    format!("{pin:04}")
}

fn handle_connection(
    stream: TcpStream,
    cfg: &WifiServerConfig,
    tx: &mpsc::Sender<WifiServerEvent>,
) -> Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_secs(30)))?;
    stream.set_write_timeout(Some(Duration::from_secs(15)))?;

    let mut reader = BufReader::new(stream.try_clone()?);
    let mut req_line = String::new();
    if reader.read_line(&mut req_line)? == 0 {
        return Ok(());
    }
    let parts: Vec<&str> = req_line.split_whitespace().collect();
    if parts.len() < 2 {
        return write_response(stream, 400, "text/plain", b"Bad Request");
    }
    let method = parts[0];
    let target = parts[1];
    let (path, query) = target.split_once('?').unwrap_or((target, ""));

    let mut content_len: usize = 0;
    let mut header_pin: Option<String> = None;
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line)?;
        if n == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            let k_low = k.trim().to_ascii_lowercase();
            let v_trim = v.trim();
            if k_low == "content-length" {
                content_len = v_trim.parse().unwrap_or(0);
            } else if k_low == "x-eidolon-pin" {
                header_pin = Some(v_trim.to_string());
            }
        }
    }

    let provided_pin = header_pin.or_else(|| query_param(query, "pin"));
    let pin_ok = provided_pin.as_deref() == Some(cfg.pin.as_str());

    match (method, path) {
        ("GET", "/") => {
            let html = build_index_html();
            write_response(stream, 200, "text/html; charset=utf-8", html.as_bytes())
        }
        ("GET", "/status") => {
            let body = format!(r#"{{"app":"eidolon","ready":true}}"#);
            write_response(stream, 200, "application/json", body.as_bytes())
        }
        ("GET", "/addons") => {
            let txt = fs::read_to_string(&cfg.addons_path).unwrap_or_else(|_| "[]".to_string());
            write_response(stream, 200, "application/json; charset=utf-8", txt.as_bytes())
        }
        ("POST", "/addons") => {
            if !pin_ok {
                return write_response(stream, 403, "text/plain", b"Invalid PIN");
            }
            if content_len == 0 || content_len > 512 * 1024 {
                return write_response(stream, 400, "text/plain", b"Invalid payload size");
            }
            let mut body = vec![0u8; content_len];
            reader.read_exact(&mut body)?;
            if serde_json::from_slice::<serde_json::Value>(&body).is_err() {
                return write_response(stream, 400, "text/plain", b"Invalid JSON");
            }
            if let Some(p) = cfg.addons_path.parent() {
                fs::create_dir_all(p)?;
            }
            fs::write(&cfg.addons_path, &body)?;
            let _ = tx.send(WifiServerEvent::AddonsUpdated);
            write_response(stream, 200, "application/json", br#"{"status":"saved"}"#)
        }
        ("GET", "/notes") => {
            let mut files = Vec::new();
            if let Ok(rd) = fs::read_dir(&cfg.notes_dir) {
                for entry in rd.flatten() {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if name.ends_with(".svg") {
                        files.push(name);
                    }
                }
            }
            files.sort();
            let json = serde_json::to_string(&files).unwrap_or_else(|_| "[]".to_string());
            write_response(stream, 200, "application/json", json.as_bytes())
        }
        ("GET", p) if p.starts_with("/notes/") => {
            let fname = sanitize_filename(&p["/notes/".len()..]);
            let full = cfg.notes_dir.join(&fname);
            if fname.ends_with(".svg") && full.is_file() {
                let bytes = fs::read(&full)?;
                write_response(stream, 200, "image/svg+xml", &bytes)
            } else {
                write_response(stream, 404, "text/plain", b"Not Found")
            }
        }
        ("POST", "/upload") => {
            if !pin_ok {
                return write_response(stream, 403, "text/plain", b"Invalid PIN");
            }
            if content_len == 0 || content_len > 512 * 1024 * 1024 {
                return write_response(stream, 400, "text/plain", b"Invalid file size");
            }
            let raw_name = query_param(query, "name").unwrap_or_else(|| "upload.epub".to_string());
            let clean_name = sanitize_filename(&raw_name);
            let lower = clean_name.to_ascii_lowercase();
            let allowed = lower.ends_with(".epub")
                || lower.ends_with(".cbz")
                || lower.ends_with(".pdf")
                || lower.ends_with(".txt")
                || lower.ends_with(".md");
            if !allowed {
                return write_response(
                    stream,
                    400,
                    "text/plain",
                    b"Unsupported format (use .epub, .kepub.epub, .cbz, .pdf, .txt)",
                );
            }
            fs::create_dir_all(&cfg.downloads_dir)?;
            let dest = cfg.downloads_dir.join(&clean_name);
            stream_body_to_file(&mut reader, content_len, &dest)?;
            let _ = tx.send(WifiServerEvent::BookUploaded(dest));
            let resp = format!(r#"{{"status":"uploaded","file":"{clean_name}"}}"#);
            write_response(stream, 200, "application/json", resp.as_bytes())
        }
        ("POST", "/deploy") => {
            if !pin_ok {
                return write_response(stream, 403, "text/plain", b"Invalid PIN");
            }
            // Reject obviously truncated or huge payloads
            if content_len < 64 || content_len > 48 * 1024 * 1024 {
                return write_response(stream, 400, "text/plain", b"Invalid binary size");
            }
            // Verify ELF magic before touching disk so a bad upload never bricks Eidolon
            let mut magic = [0u8; 4];
            reader.read_exact(&mut magic)?;
            if &magic != b"\x7fELF" {
                return write_response(stream, 400, "text/plain", b"Payload is not an ELF binary");
            }
            fs::create_dir_all(&cfg.data_dir)?;
            let staged = cfg.data_dir.join("eidolon.new");
            let mut f = File::create(&staged)?;
            f.write_all(&magic)?;
            let mut remaining = content_len - 4;
            let mut buf = [0u8; 32 * 1024];
            while remaining > 0 {
                let want = remaining.min(buf.len());
                let n = reader.read(&mut buf[..want])?;
                if n == 0 {
                    let _ = fs::remove_file(&staged);
                    return write_response(stream, 400, "text/plain", b"Unexpected EOF");
                }
                f.write_all(&buf[..n])?;
                remaining -= n;
            }
            f.sync_all()?;
            drop(f);

            write_response(stream, 200, "application/json", br#"{"status":"updating"}"#)?;
            let _ = tx.send(WifiServerEvent::ApplyOtaUpdate);
            Ok(())
        }
        _ => write_response(stream, 404, "text/plain", b"Not Found"),
    }
}

fn stream_body_to_file<R: Read>(reader: &mut R, len: usize, dest: &Path) -> Result<()> {
    let mut f = File::create(dest)?;
    let mut remaining = len;
    let mut buf = [0u8; 32 * 1024];
    while remaining > 0 {
        let want = remaining.min(buf.len());
        let n = reader.read(&mut buf[..want])?;
        if n == 0 {
            anyhow::bail!("unexpected EOF while reading upload body");
        }
        f.write_all(&buf[..n])?;
        remaining -= n;
    }
    f.sync_all()?;
    Ok(())
}

fn write_response(
    mut stream: TcpStream,
    status: u16,
    content_type: &str,
    body: &[u8],
) -> Result<()> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        _ => "Error",
    };
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()?;
    Ok(())
}

fn query_param(query: &str, key: &str) -> Option<String> {
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == key {
                return Some(url_decode(v));
            }
        }
    }
    None
}

fn url_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(b) = u8::from_str_radix(hex, 16) {
                    out.push(b);
                    i += 3;
                    continue;
                }
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn sanitize_filename(raw: &str) -> String {
    let base = Path::new(raw)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "book.epub".to_string());
    let cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ' | '(' | ')') {
                c
            } else {
                '_'
            }
        })
        .collect();
    cleaned.trim().trim_start_matches('.').to_string()
}

fn build_index_html() -> &'static str {
    r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Eidolon — Wi-Fi Drop</title>
<style>
body{font-family:Georgia,serif;background:#faf9f6;color:#111;max-width:680px;margin:40px auto;padding:0 20px;line-height:1.5}
h1{font-size:28px;border-bottom:1px solid #111;padding-bottom:8px;margin-bottom:24px}
h2{font-size:18px;margin-top:28px}
.card{background:#fff;border:1px solid #ccc;padding:20px;margin-bottom:18px}
input,textarea,button{font-family:system-ui,sans-serif;font-size:14px}
input[type=text],textarea{width:100%;box-sizing:border-box;padding:8px;border:1px solid #bbb;margin:6px 0}
button{background:#111;color:#fff;border:1px solid #111;padding:9px 18px;cursor:pointer}
button.sec{background:#fff;color:#111}
.status{font-style:italic;color:#555;margin-top:10px}
</style></head><body>
<h1>Eidolon · Wireless Transfer</h1>
<div class="card">
  <label>4-Digit PIN shown on Kobo Sage:<input id="pin" type="text" placeholder="e.g. 4829" maxlength="8"></label>
</div>
<div class="card">
  <h2>Send Book or Manga</h2>
  <input id="file" type="file" accept=".epub,.cbz,.pdf,.txt,.md">
  <div style="margin-top:12px"><button onclick="uploadBook()">Upload to Kobo</button></div>
  <div id="upStatus" class="status">Supports .epub, .kepub.epub, .cbz, .pdf, .txt</div>
</div>
<div class="card">
  <h2>Catalog Sources (addons.json)</h2>
  <textarea id="addons" rows="8"></textarea>
  <button onclick="saveAddons()">Save Catalog Sources</button>
  <button class="sec" onclick="loadAddons()">Reload</button>
  <div id="adStatus" class="status"></div>
</div>
<div class="card">
  <h2>Exported Notes (.svg)</h2>
  <div id="notesList" class="status">Loading…</div>
</div>
<script>
async function uploadBook(){
  const pin=document.getElementById('pin').value.trim();
  const f=document.getElementById('file').files[0];
  const st=document.getElementById('upStatus');
  if(!f){st.textContent='Pick a file first.';return;}
  st.textContent='Uploading '+f.name+'…';
  const r=await fetch('/upload?name='+encodeURIComponent(f.name)+'&pin='+encodeURIComponent(pin),{method:'POST',body:f});
  st.textContent=r.ok?'Uploaded '+f.name+' — indexing on Kobo!':('Error '+r.status+': '+await r.text());
}
async function loadAddons(){
  const r=await fetch('/addons');
  document.getElementById('addons').value=await r.text();
}
async function saveAddons(){
  const pin=document.getElementById('pin').value.trim();
  const st=document.getElementById('adStatus');
  const r=await fetch('/addons?pin='+encodeURIComponent(pin),{method:'POST',body:document.getElementById('addons').value});
  st.textContent=r.ok?'Saved addons.json to Kobo!':('Error '+r.status+': '+await r.text());
}
async function loadNotes(){
  const r=await fetch('/notes');
  const arr=await r.json();
  const el=document.getElementById('notesList');
  if(!arr.length){el.textContent='No exported SVGs yet.';return;}
  el.innerHTML=arr.map(n=>'<div><a href="/notes/'+encodeURIComponent(n)+'">'+n+'</a></div>').join('');
}
loadAddons();loadNotes();
</script></body></html>"#
}

#[cfg(test)]
mod tests {
    use super::*;

    fn send_http(port: u16, req: &[u8]) -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.write_all(req).unwrap();
        let mut resp = String::new();
        s.read_to_string(&mut resp).unwrap();
        resp
    }

    #[test]
    fn wifi_server_validates_pin_uploads_books_and_stages_elf_deploy() {
        let tmp = std::env::temp_dir().join(format!("eidolon_wifi_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let cfg = WifiServerConfig {
            bind_addr: "127.0.0.1:0".to_string(),
            pin: "4829".to_string(),
            data_dir: tmp.join("data"),
            downloads_dir: tmp.join("downloads"),
            notes_dir: tmp.join("notes"),
            addons_path: tmp.join("data/addons.json"),
        };
        let (tx, rx) = mpsc::channel();
        let srv = WifiServerHandle::start(cfg.clone(), tx).unwrap();
        let port = srv.port;

        // 1. GET /status works without PIN
        let status = send_http(port, b"GET /status HTTP/1.1\r\nHost: localhost\r\n\r\n");
        assert!(status.contains("200 OK") && status.contains("eidolon"));

        // 2. POST /deploy with wrong PIN -> 403
        let bad_pin = send_http(
            port,
            b"POST /deploy HTTP/1.1\r\nHost: localhost\r\nX-Eidolon-Pin: 0000\r\nContent-Length: 4\r\n\r\n\x7fELF",
        );
        assert!(bad_pin.contains("403 Forbidden"));

        // 3. POST /upload book with valid PIN saves file & emits BookUploaded
        let payload = b"hello ebook";
        let req = format!(
            "POST /upload?name=Sample%20Book.txt&pin=4829 HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n\r\n",
            payload.len()
        );
        let mut full_req = req.into_bytes();
        full_req.extend_from_slice(payload);
        let up_resp = send_http(port, &full_req);
        assert!(up_resp.contains("200 OK"));
        assert!(cfg.downloads_dir.join("Sample Book.txt").is_file());
        assert!(matches!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), WifiServerEvent::BookUploaded(_)));

        // 4. POST /deploy valid ELF stages eidolon.new & emits ApplyOtaUpdate
        let mut fake_elf = b"\x7fELF".to_vec();
        fake_elf.extend_from_slice(&[0u8; 80]);
        let deploy_hdr = format!(
            "POST /deploy HTTP/1.1\r\nHost: localhost\r\nX-Eidolon-Pin: 4829\r\nContent-Length: {}\r\n\r\n",
            fake_elf.len()
        );
        let mut deploy_req = deploy_hdr.into_bytes();
        deploy_req.extend_from_slice(&fake_elf);
        let dep_resp = send_http(port, &deploy_req);
        assert!(dep_resp.contains("200 OK"));
        assert!(cfg.data_dir.join("eidolon.new").is_file());
        assert!(matches!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), WifiServerEvent::ApplyOtaUpdate));

        srv.stop();
        let _ = fs::remove_dir_all(&tmp);
    }
}
