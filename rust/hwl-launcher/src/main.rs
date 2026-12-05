//! HWL Launcher for Windows, Mac and Linux (wry + tao).
//!
//! Shows the shared launcher screen (launcher/ui/index.html, built in) and does the jobs it asks for through hwl-core.
//! Downloaded Chausima Design apps are served from the data folder at hwl://design/ (https://hwl.design/ on Windows),
//! the same paths as on the website, so they open straight away, offline. Each app opens in its own window.
//!
//! First run: on Windows the EXE installs itself for this user (no admin) with Start menu and desktop shortcuts and an
//! entry in Settings > Apps; an AppImage adds itself to the app menu. Then the screen downloads every app.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod install;

use hwl_core::Host;
use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget};
use tao::window::{Icon, Window, WindowBuilder, WindowId};
use wry::http::{header, Request, Response};
use wry::{NewWindowResponse, WebView, WebViewBuilder};

const UI: &[u8] = include_bytes!("../../../launcher/ui/index.html");
const CATALOG: &[u8] = include_bytes!("../../../launcher/catalog.json");
const ICON: &[u8] = include_bytes!("../../../launcher/icons/launcher-64.rgba");
const BACK_PAGE: &str = "<!doctype html><meta charset=utf-8><title>HWL Launcher</title><body style=\"font:16px system-ui;padding:40px\">Close this window to go back to the launcher.<script>window.close()</script>";

/// Where the custom pages live: hwl://NAME/ on Mac and Linux, https://hwl.NAME/ on Windows.
fn base(name: &str) -> String {
    if cfg!(windows) { format!("https://hwl.{name}/") } else { format!("hwl://{name}/") }
}

enum Ev {
    Js(String),
    Open(String, String),
    Title(WindowId, String),
    Close(WindowId),
}

struct Desktop {
    proxy: Mutex<EventLoopProxy<Ev>>,
    data: PathBuf,
}

impl Host for Desktop {
    fn platform(&self) -> &'static str {
        if cfg!(windows) { "windows" } else if cfg!(target_os = "macos") { "mac" } else { "linux" }
    }
    fn data(&self) -> &Path {
        &self.data
    }
    fn pack_base(&self) -> String {
        base("design")
    }
    fn js(&self, code: String) {
        let _ = self.proxy.lock().unwrap().send_event(Ev::Js(code));
    }
    fn open_window(&self, url: &str, title: &str) -> Result<(), String> {
        self.proxy.lock().unwrap().send_event(Ev::Open(url.into(), title.into())).map_err(|_| "The launcher is closing.".to_string())
    }
    fn prepare(&self, kind: &str, src: &Path, dest: &Path, dest_rel: &str) -> Result<String, String> {
        install::prepare(kind, src, dest, dest_rel)
    }
    fn run(&self, path: &Path, kind: &str) -> Result<(), String> {
        install::run(path, kind)
    }
    fn store(&self) -> bool {
        install::packaged()
    }
}

/// hwl://launcher/ is the screen, hwl://design/ the downloaded Design apps.
fn protocol(data: PathBuf) -> impl Fn(wry::WebViewId, Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> + Send + Sync + 'static {
    move |_, req| {
        let uri = req.uri();
        let host = uri.host().unwrap_or("").trim_start_matches("hwl.");
        let path = uri.path();
        let found: Option<(Cow<'static, [u8]>, &str)> = match host {
            "launcher" => match path {
                "/" | "/index.html" => Some((Cow::Borrowed(UI), "text/html; charset=utf-8")),
                "/catalog.json" => Some((Cow::Borrowed(CATALOG), "application/json")),
                _ => None,
            },
            "design" if path == "/" || path == "/index.html" => Some((Cow::Borrowed(BACK_PAGE.as_bytes()), "text/html; charset=utf-8")),
            "design" => hwl_core::serve_file(&data.join("packs"), path).map(|(b, m)| (Cow::Owned(b), m)),
            _ => None,
        };
        match found {
            Some((body, mime)) => Response::builder()
                .header(header::CONTENT_TYPE, mime)
                .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
                .header(header::CACHE_CONTROL, "no-cache")
                .body(body)
                .unwrap(),
            None => Response::builder().status(404).header(header::CONTENT_TYPE, "text/plain").body(Cow::Borrowed(&b"Not found"[..])).unwrap(),
        }
    }
}

fn icon() -> Option<Icon> {
    Icon::from_rgba(ICON.to_vec(), 64, 64).ok()
}

fn build(builder: WebViewBuilder, window: &Window) -> wry::Result<WebView> {
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        let vbox = window.default_vbox().expect("a GTK window");
        builder.build_gtk(vbox)
    }
    #[cfg(any(windows, target_os = "macos"))]
    {
        builder.build(window)
    }
}

#[allow(unused_mut)]
fn with_platform(mut b: WebViewBuilder) -> WebViewBuilder {
    #[cfg(windows)]
    {
        use wry::WebViewBuilderExtWindows;
        b = b.with_https_scheme(true);
    }
    b
}

/// One app in its own window.
fn app_window(target: &EventLoopWindowTarget<Ev>, proxy: &EventLoopProxy<Ev>, data: &Path, url: &str, title: &str) -> Option<(Window, WebView)> {
    let window = WindowBuilder::new()
        .with_title(if title.is_empty() { "HWL Launcher" } else { title })
        .with_inner_size(tao::dpi::LogicalSize::new(1280.0, 800.0))
        .with_window_icon(icon())
        .build(target)
        .ok()?;
    let id = window.id();
    let (p1, p2, p3) = (proxy.clone(), proxy.clone(), proxy.clone());
    let design = base("design");
    let builder = with_platform(WebViewBuilder::new())
        .with_url(url)
        .with_custom_protocol("hwl".into(), protocol(data.to_path_buf()))
        // a Design app's "Apps" button goes to the site's front page: here that means back to the launcher
        .with_navigation_handler(move |u| {
            if u == design || u == format!("{design}index.html") {
                let _ = p1.send_event(Ev::Close(id));
                return false;
            }
            true
        })
        .with_new_window_req_handler(move |u, _| {
            let _ = p2.send_event(Ev::Open(u, String::new()));
            NewWindowResponse::Deny
        })
        .with_document_title_changed_handler(move |t| {
            let _ = p3.send_event(Ev::Title(id, t));
        });
    let webview = build(builder, &window).ok()?;
    Some((window, webview))
}

fn main() {
    if install::first_run() {
        return; // installed and started the installed copy
    }
    let data = hwl_core::data_dir("HWL Launcher");
    let event_loop = EventLoopBuilder::<Ev>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let host: Arc<dyn Host> = Arc::new(Desktop { proxy: Mutex::new(proxy.clone()), data: data.clone() });

    let window = WindowBuilder::new()
        .with_title("HWL Launcher")
        .with_inner_size(tao::dpi::LogicalSize::new(1040.0, 700.0))
        .with_min_inner_size(tao::dpi::LogicalSize::new(520.0, 420.0))
        .with_window_icon(icon())
        .build(&event_loop)
        .expect("a window");
    let main_id = window.id();
    let h = host.clone();
    let p = proxy.clone();
    let builder = with_platform(WebViewBuilder::new())
        .with_url(format!("{}index.html", base("launcher")))
        .with_custom_protocol("hwl".into(), protocol(data.clone()))
        .with_ipc_handler(move |req| hwl_core::handle(h.clone(), req.body()))
        .with_new_window_req_handler(move |u, _| {
            let _ = p.send_event(Ev::Open(u, String::new()));
            NewWindowResponse::Deny
        });
    let main_view = build(builder, &window).expect("a web view");

    let mut apps: HashMap<WindowId, (Window, WebView)> = HashMap::new();
    event_loop.run(move |event, target, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::NewEvents(StartCause::Init) => {}
            Event::UserEvent(Ev::Js(code)) => {
                let _ = main_view.evaluate_script(&code);
            }
            Event::UserEvent(Ev::Open(url, title)) => {
                if let Some((w, v)) = app_window(target, &proxy, &data, &url, &title) {
                    apps.insert(w.id(), (w, v));
                }
            }
            Event::UserEvent(Ev::Title(id, t)) => {
                if let Some((w, _)) = apps.get(&id) {
                    if !t.is_empty() {
                        w.set_title(&t);
                    }
                }
            }
            Event::UserEvent(Ev::Close(id)) => {
                apps.remove(&id);
            }
            Event::WindowEvent { window_id, event: WindowEvent::CloseRequested, .. } => {
                if window_id == main_id {
                    *flow = ControlFlow::Exit;
                } else {
                    apps.remove(&window_id);
                }
            }
            _ => {}
        }
        let _ = &window;
    });
}
