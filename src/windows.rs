//! Windows side: WebView2. Every view is a child window placed with `set_bounds`.
//! Ad blocking answers WebView2's resource requests with an empty response.

use crate::{Ev, Proxy, Rules, shield, store};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tao::dpi::{LogicalPosition, LogicalSize};
use tao::window::{Icon, Window, WindowBuilder};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, PCWSTR, PWSTR};
use wry::{PageLoadEvent, Rect, WebViewBuilder, WebViewBuilderExtWindows, WebViewExtWindows};

pub fn next_id() -> u64 {
    static N: AtomicU64 = AtomicU64::new(1);
    N.fetch_add(1, Ordering::Relaxed)
}

pub struct View {
    web: wry::WebView,
    /// The last text searched for on the page.
    finding: RefCell<String>,
}

impl View {
    /// Tells the page to prefer dark or light; Surf's dark script follows that.
    pub fn dark(&self, on: bool) {
        let _ = self.web.set_theme(if on { wry::Theme::Dark } else { wry::Theme::Light });
    }
    pub fn mute(&self, on: bool) {
        if let Ok(w) = windows::core::Interface::cast::<ICoreWebView2_8>(&self.web.webview()) {
            let _ = unsafe { w.SetIsMuted(on) };
        }
    }
    fn new(web: wry::WebView) -> Self {
        View { web, finding: RefCell::default() }
    }
    pub fn load(&self, url: &str) {
        let _ = self.web.load_url(url);
    }
    pub fn reload(&self) {
        let _ = self.web.reload();
    }
    pub fn stop(&self) {
        let _ = unsafe { self.web.webview().Stop() };
    }
    pub fn back(&self) {
        let _ = self.web.go_back();
    }
    pub fn fwd(&self) {
        let _ = self.web.go_forward();
    }
    pub fn zoom(&self, z: f64) {
        let _ = self.web.zoom(z);
    }
    pub fn focus(&self) {
        let _ = self.web.focus();
    }
    pub fn print(&self) {
        let _ = self.web.print();
    }
    pub fn url(&self) -> String {
        self.web.url().unwrap_or_default()
    }
    pub fn eval(&self, js: &str) {
        let _ = self.web.evaluate_script(js);
    }
    pub fn eval_then(&self, js: &str, then: impl FnOnce(String) + Send + 'static) {
        let then = std::sync::Mutex::new(Some(then));
        let _ = self.web.evaluate_script_with_callback(js, move |r| {
            if let Some(f) = then.lock().ok().and_then(|mut t| t.take()) {
                f(r);
            }
        });
    }
    /// Windows has no separate script world, so the fill script runs beside the page's own.
    pub fn fill(&self, js: &str) {
        self.eval(js);
    }
    pub fn find(&self, text: &str, step: i32) {
        if step == 0 {
            *self.finding.borrow_mut() = text.into();
            if text.is_empty() {
                self.eval("getSelection().removeAllRanges()");
                return;
            }
        }
        let t = serde_json::json!(*self.finding.borrow());
        self.eval(&format!("window.find({t},false,{},true)", step < 0));
    }
}

/// WebView2 decides for itself how videos are decoded.
pub fn before(_hw_video: bool) {}

pub fn window(b: WindowBuilder) -> WindowBuilder {
    use tao::platform::windows::WindowBuilderExtWindows;
    b.with_undecorated_shadow(true)
}

pub fn undecorate(_: &Window) {}

pub fn without_nocsd() {}

pub fn icon() -> Option<Icon> {
    Icon::from_rgba(include_bytes!("../assets/icon-64.rgba").to_vec(), 64, 64).ok()
}

pub fn fatal(text: &str) {
    let t = HSTRING::from(text);
    unsafe { MessageBoxW(None, &t, &HSTRING::from("Surf"), MB_ICONERROR) };
}

/// The panel can't be blended over a page here, so it has no room for a shadow.
pub fn pad() -> f64 {
    0.0
}

/// In full screen, watches for the pointer near the top right corner.
pub fn tick(w: &Window, proxy: &Proxy, full: bool) -> Option<Duration> {
    thread_local!(static HOT: Cell<bool> = const { Cell::new(false) });
    let near = full
        && w.cursor_position().ok().zip(w.outer_position().ok()).is_some_and(|(c, o)| {
            let s = w.scale_factor();
            let (x, y) = ((c.x - o.x as f64) / s, (c.y - o.y as f64) / s);
            let width = w.outer_size().width as f64 / s;
            x > width - 200.0 && x <= width && (0.0..110.0).contains(&y)
        });
    if HOT.with(|h| h.replace(near)) != near {
        let _ = proxy.send_event(Ev::Hot(near));
    }
    full.then_some(Duration::from_millis(120))
}

pub fn downloads() -> PathBuf {
    store::downloads()
}

pub fn open_path(p: &Path) {
    let _ = std::process::Command::new("explorer").arg(p).spawn();
}

pub fn show_file(p: &Path) {
    let _ = std::process::Command::new("explorer").arg(format!("/select,{}", p.display())).spawn();
}

pub fn copy(text: &str) {
    if let Ok(mut c) = arboard::Clipboard::new() {
        let _ = c.set_text(text);
    }
}

pub fn pick_file(title: &str, pattern: &str) -> Option<PathBuf> {
    let ext = pattern.trim_start_matches("*.");
    rfd::FileDialog::new().set_title(title).add_filter(ext, &[ext]).pick_file()
}

pub fn make_default() {
    // Windows lets only the user pick the default browser, in Settings.
    let _ = std::process::Command::new("cmd").args(["/c", "start", "ms-settings:defaultapps"]).spawn();
}

fn key_name(vk: u32) -> Option<String> {
    let k = VIRTUAL_KEY(vk as u16);
    Some(match k {
        _ if (0x41..=0x5A).contains(&vk) || (0x30..=0x39).contains(&vk) => char::from(vk as u8).to_ascii_lowercase().to_string(),
        _ if (0x70..=0x7B).contains(&vk) => format!("f{}", vk - 0x6F),
        VK_TAB => "tab".into(),
        VK_LEFT => "left".into(),
        VK_RIGHT => "right".into(),
        VK_PRIOR => "page_up".into(),
        VK_NEXT => "page_down".into(),
        VK_OEM_PLUS => "plus".into(),
        VK_OEM_MINUS => "minus".into(),
        VK_ADD => "kp_add".into(),
        VK_SUBTRACT => "kp_subtract".into(),
        VK_NUMPAD0 => "kp_0".into(),
        _ => return None,
    })
}

fn down(k: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(k.0 as i32) < 0 }
}

/// Surf's shortcuts work wherever the focus is, also inside a page.
fn shortcuts(web: &wry::WebView, proxy: Proxy) {
    let handler = AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else { return Ok(()) };
        let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
        let mut vk = 0u32;
        unsafe {
            args.KeyEventKind(&mut kind)?;
            args.VirtualKey(&mut vk)?;
        }
        if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN {
            return Ok(());
        }
        if let Some(e) = key_name(vk).and_then(|n| crate::keys(down(VK_CONTROL), down(VK_SHIFT), down(VK_MENU), &n)) {
            unsafe { args.SetHandled(true)? };
            let _ = proxy.send_event(e);
        }
        Ok(())
    }));
    let mut token = 0;
    let _ = unsafe { web.controller().add_AcceleratorKeyPressed(&handler, &mut token) };
}

fn kind(c: COREWEBVIEW2_WEB_RESOURCE_CONTEXT) -> &'static str {
    match c {
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE => "image",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT => "script",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET => "stylesheet",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA => "media",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT => "font",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST => "xmlhttprequest",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH => "fetch",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_WEBSOCKET => "websocket",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT => "document",
        _ => "other",
    }
}

struct Shared {
    proxy: Proxy,
    rules: Rc<RefCell<Rules>>,
    engine: shield::Shared,
    context: RefCell<wry::WebContext>,
    private: bool,
    /// Downloads in progress, by address.
    loading: RefCell<HashMap<String, (u64, PathBuf)>>,
}

impl Shared {
    fn send(&self, e: Ev) {
        let _ = self.proxy.send_event(e);
    }

    fn block(self: &Rc<Self>, id: u64, web: &wry::WebView) {
        let wv = web.webview();
        let env = web.environment();
        let s = self.clone();
        let handler = WebResourceRequestedEventHandler::create(Box::new(move |sender, args| {
            let (Some(sender), Some(args)) = (sender, args) else { return Ok(()) };
            let mut ctx = COREWEBVIEW2_WEB_RESOURCE_CONTEXT::default();
            let (mut uri, mut page) = (PWSTR::null(), PWSTR::null());
            unsafe {
                args.ResourceContext(&mut ctx)?;
                args.Request()?.Uri(&mut uri)?;
                sender.Source(&mut page)?;
            }
            let (uri, page) = (take_pwstr(uri), take_pwstr(page));
            if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT || !s.rules.borrow().on(&page) {
                return Ok(());
            }
            if shield::blocks(&s.engine, &uri, &page, kind(ctx)) {
                let r = unsafe { env.CreateWebResourceResponse(None, 403, &HSTRING::from("Blocked"), PCWSTR::null())? };
                unsafe { args.SetResponse(&r)? };
                s.send(Ev::Blocked { id, host: store::host_of(&uri) });
            }
            Ok(())
        }));
        let mut token = 0;
        unsafe {
            let _ = wv.AddWebResourceRequestedFilter(&HSTRING::from("*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL);
            let _ = wv.add_WebResourceRequested(&handler, &mut token);
        }
        // Hide the empty frames ads leave behind.
        let s = self.clone();
        let w2 = wv.clone();
        let css = NavigationCompletedEventHandler::create(Box::new(move |_, _| {
            let mut page = PWSTR::null();
            unsafe { w2.Source(&mut page)? };
            let page = take_pwstr(page);
            if s.rules.borrow().on(&page) {
                let rules = shield::hide_css(&s.engine, &page);
                if !rules.is_empty() {
                    let js = format!("(()=>{{const s=document.createElement('style');s.textContent={};document.documentElement.appendChild(s)}})()", serde_json::json!(rules));
                    unsafe { w2.ExecuteScript(&HSTRING::from(js), None)? };
                }
            }
            Ok(())
        }));
        let _ = unsafe { wv.add_NavigationCompleted(&css, &mut token) };

        let s = self.clone();
        let full = ContainsFullScreenElementChangedEventHandler::create(Box::new(move |sender, _| {
            let mut on = BOOL::default();
            if let Some(w) = sender {
                unsafe { w.ContainsFullScreenElement(&mut on)? };
            }
            s.send(Ev::Video(on.as_bool()));
            Ok(())
        }));
        let _ = unsafe { wv.add_ContainsFullScreenElementChanged(&full, &mut token) };

        let s = self.clone();
        let src = SourceChangedEventHandler::create(Box::new(move |sender, _| {
            if let Some(w) = sender {
                let (mut url, mut back, mut fwd) = (PWSTR::null(), BOOL::default(), BOOL::default());
                unsafe {
                    w.Source(&mut url)?;
                    w.CanGoBack(&mut back)?;
                    w.CanGoForward(&mut fwd)?;
                }
                s.send(Ev::Nav { id, url: take_pwstr(url), loading: true, back: back.as_bool(), fwd: fwd.as_bool() });
            }
            Ok(())
        }));
        let _ = unsafe { wv.add_SourceChanged(&src, &mut token) };
    }

    fn page(self: &Rc<Self>, id: u64, url: &str, parent: &Parent) -> wry::Result<View> {
        let s = self.clone();
        let nav = move |url: String, loading: bool, web: Option<&wry::WebView>| {
            let (back, fwd) = web.map_or((false, false), |w| (w.can_go_back().unwrap_or(false), w.can_go_forward().unwrap_or(false)));
            s.send(Ev::Nav { id, url, loading, back, fwd });
        };
        let web_cell: Rc<RefCell<Option<wry::WebView>>> = Rc::default();
        let (n, wc) = (nav.clone(), web_cell.clone());
        let (s1, s2, s3, s4, s5, s6) = (self.clone(), self.clone(), self.clone(), self.clone(), self.clone(), self.clone());
        let mut ctx = self.context.borrow_mut();
        let web = WebViewBuilder::new_with_web_context(&mut ctx)
            .with_url(url)
            .with_incognito(self.private)
            .with_theme(if store::dark() { wry::Theme::Dark } else { wry::Theme::Light })
            .with_initialization_script(store::DARK_JS)
            .with_focused(false)
            .with_browser_accelerator_keys(true)
            .with_devtools(true)
            .with_on_page_load_handler(move |e, url| {
                let w = wc.borrow();
                let started = matches!(e, PageLoadEvent::Started);
                n(url, started, w.as_ref());
                if !started {
                    s1.send(Ev::Done(id));
                }
            })
            .with_document_title_changed_handler(move |t| s2.send(Ev::Title(id, t)))
            .with_navigation_handler(move |url| {
                if let Some((u, _)) = store::rewrite(&url) {
                    s6.send(Ev::Redirect(id, u));
                    return false;
                }
                let scheme = url.split(':').next().unwrap_or("").to_ascii_lowercase();
                if ["http", "https", "about", "blob", "data", "file", "javascript"].contains(&scheme.as_str()) {
                    return true;
                }
                // mailto: and friends belong to other programs.
                let _ = std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", &url]).spawn();
                false
            })
            .with_new_window_req_handler(move |url, _| {
                s3.send(Ev::Open { url, background: false });
                wry::NewWindowResponse::Deny
            })
            .with_download_started_handler(move |url, path| {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                *path = free_name(&downloads(), &name);
                let id = store::now_ms() * 1000 + next_id() % 1000;
                s4.loading.borrow_mut().insert(url, (id, path.clone()));
                s4.send(Ev::Download { id, name: path.file_name().unwrap_or_default().to_string_lossy().into(), path: path.display().to_string(), size: 0, pct: 0, state: "busy" });
                true
            })
            .with_download_completed_handler(move |url, path, ok| {
                let Some((id, planned)) = s5.loading.borrow_mut().remove(&url) else { return };
                let path = path.unwrap_or(planned);
                let size = std::fs::metadata(&path).map_or(0, |m| m.len());
                s5.send(Ev::Download { id, name: path.file_name().unwrap_or_default().to_string_lossy().into(), path: path.display().to_string(), size, pct: 0, state: if ok { "done" } else { "failed" } });
            })
            .build_as_child(parent)?;
        drop(ctx);
        shortcuts(&web, self.proxy.clone());
        self.block(id, &web);
        // Pages can't reach Surf here, so WebView2's own password saving does that part.
        if let Ok(s) = unsafe { web.webview().Settings() }.and_then(|s| windows::core::Interface::cast::<ICoreWebView2Settings4>(&s)) {
            unsafe {
                let _ = s.SetIsPasswordAutosaveEnabled(true);
                let _ = s.SetIsGeneralAutofillEnabled(true);
            }
        }
        if let Ok(w8) = windows::core::Interface::cast::<ICoreWebView2_8>(&web.webview()) {
            let s = self.clone();
            let handler = IsDocumentPlayingAudioChangedEventHandler::create(Box::new(move |sender, _| {
                if let Some(w) = sender.and_then(|w| windows::core::Interface::cast::<ICoreWebView2_8>(&w).ok()) {
                    let mut on = BOOL::default();
                    let _ = unsafe { w.IsDocumentPlayingAudio(&mut on) };
                    s.send(Ev::Audio(id, on.as_bool()));
                }
                Ok(())
            }));
            let mut token = 0;
            let _ = unsafe { w8.add_IsDocumentPlayingAudioChanged(&handler, &mut token) };
        }
        *web_cell.borrow_mut() = None;
        Ok(View::new(web))
    }
}

/// A file name that is safe and not taken yet: "a.pdf", then "a (1).pdf".
fn free_name(dir: &Path, name: &str) -> PathBuf {
    let clean: String = name.chars().map(|c| if "<>:\"/\\|?*".contains(c) || c.is_control() { '_' } else { c }).collect();
    let clean = clean.trim_matches(['.', ' ']);
    let clean = if clean.is_empty() { "download" } else { clean };
    let (stem, ext) = match clean.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() && e.len() < 12 => (s, format!(".{e}")),
        _ => (clean, String::new()),
    };
    let stem: String = stem.chars().take(150).collect();
    (0..).map(|n| dir.join(if n == 0 { format!("{stem}{ext}") } else { format!("{stem} ({n}){ext}") })).find(|p| !p.exists()).unwrap()
}

/// The main window, by its handle, so views can be made after the window has moved into `App`.
struct Parent(isize);

impl wry::raw_window_handle::HasWindowHandle for Parent {
    fn window_handle(&self) -> std::result::Result<wry::raw_window_handle::WindowHandle<'_>, wry::raw_window_handle::HandleError> {
        use wry::raw_window_handle::*;
        let h = Win32WindowHandle::new(std::num::NonZeroIsize::new(self.0).ok_or(HandleError::Unavailable)?);
        // SAFETY: the window outlives every view, which all close with the program.
        Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Win32(h)) })
    }
}

pub struct Host {
    s: Rc<Shared>,
    pub rules: Rc<RefCell<Rules>>,
    parent: Parent,
}

impl Host {
    pub fn new(window: &Window, web_dir: &Path, private: bool, proxy: Proxy, engine: shield::Shared) -> Self {
        use tao::platform::windows::WindowExtWindows;
        // A private window gets a folder of its own, emptied when it closes.
        // InPrivate keeps nothing, but WebView2 still wants a folder, apart from the normal one.
        let dir = if private { web_dir.with_file_name("web-private") } else { web_dir.to_path_buf() };
        let rules = Rc::new(RefCell::new(Rules::default()));
        let s = Rc::new(Shared { proxy, rules: rules.clone(), engine, context: RefCell::new(wry::WebContext::new(Some(dir))), private, loading: RefCell::default() });
        Host { s, rules, parent: Parent(window.hwnd() as isize) }
    }

    pub fn own(&self, html: &str, pop: bool) -> wry::Result<View> {
        let proxy = self.s.proxy.clone();
        let mut ctx = self.s.context.borrow_mut();
        let web = WebViewBuilder::new_with_web_context(&mut ctx)
            .with_html(html)
            .with_background_color(if pop { (29, 33, 43, 255) } else { (10, 11, 15, 255) })
            .with_ipc_handler(move |r| {
                let m = r.into_body();
                let _ = proxy.send_event(if pop { Ev::Pop(m) } else { Ev::Ui(m) });
            })
            .with_navigation_handler(|u| u.starts_with("about:") || u.starts_with("data:"))
            .with_browser_accelerator_keys(false)
            .with_default_context_menus(false)
            .with_devtools(cfg!(debug_assertions))
            .with_visible(!pop)
            .build_as_child(&self.parent)?;
        drop(ctx);
        shortcuts(&web, self.s.proxy.clone());
        Ok(View::new(web))
    }

    pub fn page(&self, id: u64, url: &str) -> wry::Result<View> {
        self.s.page(id, url, &self.parent)
    }

    pub fn drop_view(&self, v: View) {
        drop(v);
    }

    pub fn raise(&self, pop: &View) {
        let _ = unsafe { SetWindowPos(pop.web.hwnd(), Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
    }

    pub fn place(&self, v: &View, (x, y, w, h): (f64, f64, f64, f64), show: bool) {
        let _ = v.web.set_bounds(Rect { position: LogicalPosition::new(x, y).into(), size: LogicalSize::new(w, h).into() });
        let _ = v.web.set_visible(show);
    }

    pub fn place_pop(&self, v: &View, (x, y, w, h): (f64, f64, f64, f64), _: (f64, f64), show: bool, _: bool) {
        self.place(v, (x, y, w, h), show);
        if show {
            self.raise(v);
        }
    }

    pub fn cookies(&self, _: bool) {}

    pub fn dark(&self, _: bool) {}

    pub fn lists(&self, _: Vec<(String, String)>, _: &Path) {}

    /// Cookies, cache and everything else sites have stored; `any` is a view of the same profile.
    pub fn wipe(&self, any: &View) {
        let _ = any.web.clear_all_browsing_data();
    }
}
