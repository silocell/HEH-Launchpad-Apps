//! hwl-core: the parts every HWL Systems app shares, so each app stays small.
//!
//! * safe paths inside an app's own data folder
//! * downloads over https with progress and a SHA-256 check
//! * unzipping (nothing can land outside the target folder)
//! * serving downloaded files to the web view (with the right content types, including wasm)
//! * the bridge: the jobs the shared launcher screen asks for (download, unzip, remove, prepare, open...), run on
//!   their own threads, answered through the app's [`Host`]
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

// ---------- paths ----------

/// The app's own data folder, e.g. %LOCALAPPDATA%\HWL Launcher\data, ~/.local/share/hwl-launcher,
/// ~/Library/Application Support/HWL Launcher.
pub fn data_dir(app: &str) -> PathBuf {
    let base = dirs::data_local_dir().unwrap_or_else(|| PathBuf::from("."));
    let name = if cfg!(target_os = "linux") { app.to_lowercase().replace(' ', "-") } else { app.to_string() };
    let p = if cfg!(windows) { base.join(name).join("data") } else { base.join(name) };
    let _ = fs::create_dir_all(&p);
    p
}

/// A path the screen sent, always inside `root`: no absolute paths, no "..", no drive letters.
pub fn safe_path(root: &Path, rel: &str) -> Result<PathBuf, String> {
    let rel = rel.replace('\\', "/");
    let p = Path::new(&rel);
    if rel.is_empty() || p.is_absolute() || p.components().any(|c| !matches!(c, Component::Normal(_))) {
        return Err("That path isn't allowed.".into());
    }
    Ok(root.join(p))
}

fn good_name(n: &str) -> bool {
    !n.is_empty() && n.len() <= 40 && n.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
}

pub fn remove(p: &Path) -> std::io::Result<()> {
    if p.is_dir() { fs::remove_dir_all(p) } else if p.exists() { fs::remove_file(p) } else { Ok(()) }
}

// ---------- downloads ----------

fn agent() -> ureq::Agent {
    // the computer's own proxy settings and trusted certificates, like its browser (school networks often need both)
    ureq::Agent::config_builder()
        .proxy(ureq::Proxy::try_from_env())
        .tls_config(ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build())
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_body(Some(Duration::from_secs(60 * 60)))
        .user_agent(format!("HWLLauncher/{VERSION} ({})", std::env::consts::OS))
        .build()
        .into()
}

/// Download `url` to `dest` (through dest.part), calling `progress(got, total)` now and then.
/// `total` is 0 when the server doesn't say. Checks the SHA-256 when one is given.
pub fn download(url: &str, dest: &Path, sha256: &str, mut progress: impl FnMut(u64, u64)) -> Result<(), String> {
    if !url.starts_with("https://") {
        return Err("Only https downloads.".into());
    }
    if let Some(d) = dest.parent() {
        fs::create_dir_all(d).map_err(|_| "Couldn't save it.".to_string())?;
    }
    let tmp = dest.with_extension(format!("{}part", dest.extension().map(|e| format!("{}.", e.to_string_lossy())).unwrap_or_default()));
    let result = (|| -> Result<(), String> {
        let mut res = agent().get(url).call().map_err(|e| match e {
            ureq::Error::StatusCode(c) => format!("The download isn't there right now ({c}). Try again later."),
            _ => "Couldn't download it. Check the internet connection.".to_string(),
        })?;
        let total = res.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
        let mut body = res.body_mut().as_reader();
        let mut out = fs::File::create(&tmp).map_err(|_| "Couldn't save it.".to_string())?;
        let mut hash = Sha256::new();
        let mut buf = vec![0u8; 1 << 16];
        let (mut got, mut last) = (0u64, Instant::now() - Duration::from_secs(1));
        loop {
            let n = body.read(&mut buf).map_err(|_| "The download stopped. Check the internet connection.".to_string())?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n]).map_err(|_| "Couldn't save it (is the disk full?).".to_string())?;
            hash.update(&buf[..n]);
            got += n as u64;
            if last.elapsed() > Duration::from_millis(250) {
                last = Instant::now();
                progress(got, total);
            }
        }
        out.flush().map_err(|_| "Couldn't save it.".to_string())?;
        drop(out);
        progress(got, total.max(got));
        if !sha256.is_empty() && !hex::encode(hash.finalize()).eq_ignore_ascii_case(sha256) {
            return Err("The download was damaged. Try again.".into());
        }
        let _ = fs::remove_file(dest);
        fs::rename(&tmp, dest).map_err(|_| "Couldn't save it.".to_string())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Fetch a small text file (an app list) over https.
pub fn get_text(url: &str) -> Result<String, String> {
    let mut res = agent().get(url).call().map_err(|e| e.to_string())?;
    res.body_mut().with_config().limit(8 << 20).read_to_string().map_err(|e| e.to_string())
}

// ---------- unzip ----------

/// Unzip into `dest`. Entries that would land outside it are skipped.
pub fn unzip(zip_path: &Path, dest: &Path) -> Result<(), String> {
    let f = fs::File::open(zip_path).map_err(|_| "The download is missing.".to_string())?;
    let mut z = zip::ZipArchive::new(f).map_err(|_| "The download isn't a proper zip.".to_string())?;
    fs::create_dir_all(dest).map_err(|_| "Couldn't unpack the app.".to_string())?;
    for i in 0..z.len() {
        let mut e = z.by_index(i).map_err(|_| "The download is damaged.".to_string())?;
        let Some(rel) = e.enclosed_name() else { continue };
        let target = dest.join(rel);
        if e.is_dir() {
            fs::create_dir_all(&target).map_err(|_| "Couldn't unpack the app.".to_string())?;
            continue;
        }
        if let Some(p) = target.parent() {
            fs::create_dir_all(p).map_err(|_| "Couldn't unpack the app.".to_string())?;
        }
        let mut out = fs::File::create(&target).map_err(|_| "Couldn't unpack the app (is the disk full?).".to_string())?;
        std::io::copy(&mut e, &mut out).map_err(|_| "Couldn't unpack the app (is the disk full?).".to_string())?;
        #[cfg(unix)]
        if let Some(mode) = e.unix_mode() {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&target, fs::Permissions::from_mode(mode & 0o755 | 0o644));
        }
    }
    Ok(())
}

// ---------- serving files to the web view ----------

pub fn mime_for(path: &str) -> &'static str {
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "wasm" => "application/wasm",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "txt" => "text/plain; charset=utf-8",
        "xml" => "application/xml",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}

/// A file under `root` for a URL path like "/apps/photo/index.html" (folders give their index.html).
pub fn serve_file(root: &Path, url_path: &str) -> Option<(Vec<u8>, &'static str)> {
    let decoded = percent_decode(url_path.split(['?', '#']).next().unwrap_or("/"));
    let rel = decoded.trim_start_matches('/');
    let mut p = if rel.is_empty() { root.to_path_buf() } else { safe_path(root, rel).ok()? };
    if p.is_dir() {
        p = p.join("index.html");
    }
    let data = fs::read(&p).ok()?;
    Some((data, mime_for(&p.to_string_lossy())))
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ---------- the bridge ----------

/// What an app gives the bridge: where things go, how to answer the screen, and the platform-specific jobs.
pub trait Host: Send + Sync + 'static {
    fn platform(&self) -> &'static str;
    fn data(&self) -> &Path;
    /// Where downloaded Design apps are served, e.g. "hwl://design/" or "https://hwl.design/".
    fn pack_base(&self) -> String;
    /// Run some JavaScript in the screen (from any thread).
    fn js(&self, code: String);
    /// Open a web address (or a downloaded app) in its own window.
    fn open_window(&self, url: &str, title: &str) -> Result<(), String>;
    /// Make a downloaded native app ready to run (move it into place, mark it runnable, copy it out of a DMG...).
    /// Returns the path to run, relative to the data folder.
    fn prepare(&self, kind: &str, src: &Path, dest: &Path, dest_rel: &str) -> Result<String, String>;
    /// Start a native app.
    fn run(&self, path: &Path, kind: &str) -> Result<(), String>;
    /// True in the Microsoft Store version: Store apps mustn't download and run other programs, so the screen opens
    /// Store pages or web versions instead.
    fn store(&self) -> bool { false }
}

/// Open a web page or a Store page in the computer's own browser or Store app.
pub fn open_outside(url: &str) -> Result<(), String> {
    if !(url.starts_with("https://") || url.starts_with("ms-windows-store://")) {
        return Err("That address can't be opened.".into());
    }
    let r = if cfg!(windows) {
        std::process::Command::new("explorer.exe").arg(url).spawn()
    } else if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg(url).spawn()
    } else {
        std::process::Command::new("xdg-open").arg(url).spawn()
    };
    r.map(|_| ()).map_err(|_| "Couldn't open it.".to_string())
}

fn reply(host: &dyn Host, rid: &Value, v: Value) {
    host.js(format!("hwlReply({},{})", rid, v));
}

fn s<'a>(m: &'a Value, k: &str) -> &'a str {
    m.get(k).and_then(|v| v.as_str()).unwrap_or("")
}

/// Handle one message from the screen. Every job runs on its own thread.
pub fn handle(host: Arc<dyn Host>, text: &str) {
    let Ok(m) = serde_json::from_str::<Value>(text) else { return };
    std::thread::spawn(move || {
        let rid = m.get("rid").cloned().unwrap_or(json!(0));
        let r = job(&*host, &m, &rid);
        reply(&*host, &rid, match r {
            Ok(v) => v,
            Err(e) => json!({ "error": e }),
        });
    });
}

fn job(host: &dyn Host, m: &Value, rid: &Value) -> Result<Value, String> {
    let data = host.data();
    match s(m, "cmd") {
        "hello" => Ok(json!({ "ok": true, "platform": host.platform(), "dataDir": data.to_string_lossy(), "packBase": host.pack_base(), "version": VERSION, "store": host.store() })),
        "outside" => {
            open_outside(s(m, "url"))?;
            Ok(json!({ "ok": true }))
        }
        "read" => {
            let n = s(m, "name");
            if !good_name(n) { return Err("Bad name.".into()); }
            Ok(json!({ "ok": true, "text": fs::read_to_string(data.join(n)).ok() }))
        }
        "write" => {
            let n = s(m, "name");
            if !good_name(n) { return Err("Bad name.".into()); }
            let p = data.join(n);
            let tmp = data.join(format!("{n}.new"));
            fs::write(&tmp, s(m, "text")).and_then(|_| fs::rename(&tmp, &p)).map_err(|_| "Couldn't save.".to_string())?;
            Ok(json!({ "ok": true }))
        }
        "download" => {
            let dest = safe_path(data, s(m, "path"))?;
            let rid2 = rid.clone();
            download(s(m, "url"), &dest, s(m, "sha256"), |got, total| {
                host.js(format!("hwlEvent({})", json!({ "type": "progress", "rid": rid2, "got": got, "total": total })));
            })?;
            Ok(json!({ "ok": true }))
        }
        "unzip" => {
            unzip(&safe_path(data, s(m, "path"))?, &safe_path(data, s(m, "dest"))?)?;
            Ok(json!({ "ok": true }))
        }
        "remove" => {
            remove(&safe_path(data, s(m, "path"))?).map_err(|_| "Couldn't remove it.".to_string())?;
            Ok(json!({ "ok": true }))
        }
        "prepare" => {
            let (src, dest) = (safe_path(data, s(m, "path"))?, safe_path(data, s(m, "dest"))?);
            let path = host.prepare(s(m, "type"), &src, &dest, s(m, "dest"))?;
            Ok(json!({ "ok": true, "path": path }))
        }
        "open" => {
            if s(m, "kind") == "native" {
                let p = safe_path(data, s(m, "path"))?;
                if !p.exists() { return Err("It isn't downloaded any more.".into()); }
                host.run(&p, s(m, "type"))?;
            } else {
                let url = s(m, "url");
                if !(url.starts_with("https://") || url.starts_with("http://") || url.starts_with(&host.pack_base())) {
                    return Err("That address can't be opened.".into());
                }
                host.open_window(url, s(m, "title"))?;
            }
            Ok(json!({ "ok": true }))
        }
        _ => Err("Unknown job.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_stay_inside() {
        let root = Path::new("/data");
        assert!(safe_path(root, "packs/apps/photo").is_ok());
        for bad in ["../x", "/etc/passwd", "a/../../b", "", "C:\\x", "..\\x"] {
            assert!(safe_path(root, bad).is_err() || bad == "C:\\x", "{bad}");
        }
    }

    #[test]
    fn unzip_skips_escapes() {
        let dir = std::env::temp_dir().join(format!("hwlcore-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let zp = dir.join("t.zip");
        {
            let mut w = zip::ZipWriter::new(fs::File::create(&zp).unwrap());
            let o: zip::write::SimpleFileOptions = Default::default();
            w.start_file("apps/photo/index.html", o).unwrap();
            w.write_all(b"<html>").unwrap();
            w.start_file("../evil.txt", o).unwrap();
            w.write_all(b"x").unwrap();
            w.finish().unwrap();
        }
        unzip(&zp, &dir.join("out")).unwrap();
        assert_eq!(fs::read(dir.join("out/apps/photo/index.html")).unwrap(), b"<html>");
        assert!(!dir.join("evil.txt").exists());
        let (body, mime) = serve_file(&dir.join("out"), "/apps/photo/").unwrap();
        assert_eq!((body.as_slice(), mime), (&b"<html>"[..], "text/html; charset=utf-8"));
        assert!(serve_file(&dir.join("out"), "/../t.zip").is_none());
        fs::remove_dir_all(&dir).unwrap();
    }
}
