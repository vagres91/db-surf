//! Linux side: GTK 3 and WebKitGTK. The views sit in one `gtk::Overlay`; margins place them,
//! so GTK itself keeps them in step while the window is being resized.

use crate::{Ev, Proxy, Rules, shield, store};
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::{CString, c_char};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tao::platform::unix::WindowExtUnix;
use tao::window::{Icon, Window, WindowBuilder};
use javascriptcore::ValueExt as _;
use webkit2gtk::{PrintOperationExt as _, SettingsExt as _};
use webkit2gtk::*;
use webkit2gtk_sys as ffi;
use wry::{WebViewBuilder, WebViewBuilderExtUnix, WebViewExtUnix};

/// WebKit refuses a compiled list with more rules than this.
const RULES_MAX: usize = 149_000;
const EDGE: f64 = 5.0;
/// Runs in a script world of its own, so pages can neither see it nor send messages through it.
const WATCH: &str = r#"(()=>{let n=0;const s=(t,u)=>{if(u&&/^http/.test(u)&&n++<400)webkit.messageHandlers.surf.postMessage(t+' '+u)};
addEventListener('error',(e)=>{const t=e.target;if(t&&t.tagName)s(t.tagName,t.currentSrc||t.src||t.href)},true);
addEventListener('load',()=>{for(const f of document.querySelectorAll('iframe'))s('IFRAME',f.src)});
if(top!==self)return;addEventListener('load',()=>{const l=[...document.querySelectorAll('link[rel~=icon],link[rel="shortcut icon"],link[rel=apple-touch-icon]')].map(e=>e.href).filter(h=>/^https?:/.test(h));if(l[0])webkit.messageHandlers.surf.postMessage('ICON '+l[0])});let last='';const grab=(f)=>{const ps=[...(f||document).querySelectorAll('input[type=password]')].filter(p=>p.value);if(!ps.length)return;const p=ps[ps.length-1],ins=[...(f||document).querySelectorAll('input')];let u='';for(let i=ins.indexOf(p)-1;i>=0;i--){const x=ins[i];if(/^(text|email|tel|)$/.test(x.type||'')&&x.value){u=x.value;break}}const m=JSON.stringify({u,p:p.value});if(m!==last){last=m;webkit.messageHandlers.surf.postMessage('LOGIN '+m)}};
addEventListener('submit',e=>grab(e.target),true);addEventListener('click',e=>{const b=e.target.closest&&e.target.closest('button,input[type=submit],[role=button]');if(b)grab(b.form||b.closest('form'))},true);addEventListener('keydown',e=>{if(e.key==='Enter'&&e.target.type==='password')grab(e.target.form)},true)})()"#;

pub fn next_id() -> u64 {
    static N: AtomicU64 = AtomicU64::new(1);
    N.fetch_add(1, Ordering::Relaxed)
}

/// One web view and the box that places it.
///
/// Pages are made straight from WebKit, in a context of our own: that is what lets Surf turn
/// on the sandbox and keep private sessions in memory. Surf's own two views come from wry.
pub struct View {
    w: webkit2gtk::WebView,
    slot: gtk::Box,
    _wry: Option<wry::WebView>,
}

impl View {
    pub fn load(&self, url: &str) {
        self.w.load_uri(url);
    }
    pub fn reload(&self) {
        self.w.reload();
    }
    pub fn mute(&self, on: bool) {
        self.w.set_is_muted(on);
    }
    /// On Linux the whole program prefers dark at once; see `Host::dark`.
    pub fn dark(&self, _: bool) {}
    pub fn stop(&self) {
        self.w.stop_loading();
    }
    pub fn back(&self) {
        self.w.go_back();
    }
    pub fn fwd(&self) {
        self.w.go_forward();
    }
    pub fn zoom(&self, z: f64) {
        self.w.set_zoom_level(z);
    }
    pub fn focus(&self) {
        self.w.grab_focus();
    }
    pub fn print(&self) {
        PrintOperation::new(&self.w).run_dialog(self.w.toplevel().and_downcast_ref::<gtk::Window>());
    }
    pub fn url(&self) -> String {
        self.w.uri().unwrap_or_default().into()
    }
    pub fn eval(&self, js: &str) {
        match &self._wry {
            // wry keeps the script until its view has loaded.
            Some(v) => _ = v.evaluate_script(js),
            None => self.eval_then(js, |_| ()),
        }
    }
    /// Runs a script and passes on its result as JSON.
    pub fn eval_then(&self, js: &str, then: impl FnOnce(String) + Send + 'static) {
        self.w.evaluate_javascript(js, None, None, gio::Cancellable::NONE, move |r| {
            then(r.ok().and_then(|v| v.to_json(0)).unwrap_or_default().into());
        });
    }
    /// Runs a fill script where the page's own scripts can't see it.
    pub fn fill(&self, js: &str) {
        self.w.evaluate_javascript(js, Some("surf"), None, gio::Cancellable::NONE, |_| ());
    }
    /// Finds text: `step` 0 starts a search (or ends it when `text` is empty), 1 and -1 move on.
    pub fn find(&self, text: &str, step: i32) {
        let Some(f) = self.w.find_controller() else { return };
        match step {
            1 => f.search_next(),
            -1 => f.search_previous(),
            _ if text.is_empty() => f.search_finish(),
            _ => f.search(text, (FindOptions::CASE_INSENSITIVE | FindOptions::WRAP_AROUND).bits(), 1000),
        }
    }
}

/// Compiled filter lists. They live as long as the program does.
type Filters = Rc<RefCell<Vec<(String, *mut ffi::WebKitUserContentFilter)>>>;

/// Everything a page view needs, shared so that a page can open another one by itself.
struct Shared {
    overlay: gtk::Overlay,
    window: gtk::ApplicationWindow,
    /// The one session all tabs share; a private window has a memory-only one.
    context: webkit2gtk::WebContext,
    proxy: Proxy,
    rules: Rc<RefCell<Rules>>,
    filters: Filters,
    generation: Cell<u32>,
    engine: shield::Shared,
    adopted: RefCell<HashMap<u64, View>>,
    /// Where the floating panel goes: x, y, width, height, and its distance from the right and bottom edges.
    pop_rect: Cell<Option<(f64, f64, f64, f64, Option<f64>, Option<f64>)>>,
}

pub struct Host {
    s: Rc<Shared>,
    pub rules: Rc<RefCell<Rules>>,
}

/// GStreamer's decoders that run on the graphics card: VA-API, the older vaapi plugin, Vulkan and NVIDIA.
const GPU_DECODERS: &[&str] = &[
    "vah264dec", "vah265dec", "vavp8dec", "vavp9dec", "vaav1dec", "vampeg2dec", "vah264lpdec", "vah265lpdec",
    "vaapidecodebin", "vaapih264dec", "vaapih265dec", "vaapivp8dec", "vaapivp9dec", "vaapiav1dec", "vaapimpeg2dec",
    "vulkanh264dec", "vulkanh265dec", "vulkanav1dec", "vulkanvp9dec",
    "nvh264dec", "nvh265dec", "nvvp8dec", "nvvp9dec", "nvav1dec", "nvmpeg2videodec",
];

pub fn before(hw_video: bool) {
    // Videos are decoded by the processor unless the person turns the graphics card on in settings.
    // On many computers (older Intel graphics among them) these decoders hand out frames in
    // the wrong order: the first video plays, and after a few tabs new ones stop on a spinning loader.
    if !hw_video {
        let mut ranks: Vec<String> = GPU_DECODERS.iter().map(|d| format!("{d}:NONE")).collect();
        // The person's own choices come last, so they still win.
        if let Some(own) = std::env::var_os("GST_PLUGIN_FEATURE_RANK") {
            ranks.push(own.to_string_lossy().into_owned());
        }
        // SAFETY: called at the very start of main, before Surf starts any thread.
        unsafe { std::env::set_var("GST_PLUGIN_FEATURE_RANK", ranks.join(",")) };
    }
    // WebKitGTK leaves out the video player's own HLS and DASH support unless asked. Sites that
    // take Surf for Safari hand the <video> an .m3u8 address straight away, and without it the
    // player spins forever. GStreamer plays those streams when this is on. Set before any view exists.
    for k in ["WEBKIT_GST_ENABLE_HLS_SUPPORT", "WEBKIT_GST_ENABLE_DASH_SUPPORT"] {
        if std::env::var_os(k).is_none() {
            // SAFETY: called at the very start of main, before Surf starts any thread.
            unsafe { std::env::set_var(k, "1") };
        }
    }
    // KDE and GNOME match a window to db-surf.desktop, and so to its icon, by this name.
    glib::set_prgname(Some("db-surf"));
    glib::set_application_name("Surf");
}

pub fn window(b: WindowBuilder) -> WindowBuilder {
    b
}

/// Surf draws its own title bar, so GTK must say so before the window first appears.
pub fn undecorate(w: &Window) {
    w.gtk_window().set_decorated(false);
}

/// gtk-nocsd (preloaded on some KDE desktops) makes every GTK window ask the desktop for a
/// frame, which would give Surf a second title bar. Surf starts itself again without it.
pub fn without_nocsd() {
    let Some(pre) = std::env::var_os("LD_PRELOAD") else { return };
    let pre = pre.to_string_lossy().into_owned();
    if !pre.contains("nocsd") {
        return;
    }
    let rest: Vec<&str> = pre.split([' ', ':']).filter(|p| !p.is_empty() && !p.contains("nocsd")).collect();
    let Ok(exe) = std::env::current_exe() else { return };
    let mut c = std::process::Command::new(exe);
    c.args(std::env::args_os().skip(1)).env_remove("GTK_CSD");
    if rest.is_empty() { c.env_remove("LD_PRELOAD") } else { c.env("LD_PRELOAD", rest.join(":")) };
    use std::os::unix::process::CommandExt;
    let e = c.exec(); // only returns if it failed
    eprintln!("surf: could not restart without gtk-nocsd: {e}");
}

pub fn icon() -> Option<Icon> {
    Icon::from_rgba(include_bytes!("../assets/icon-64.rgba").to_vec(), 64, 64).ok()
}

pub fn fatal(text: &str) {
    eprintln!("{text}");
}

/// Room for the floating panel's shadow, where the desktop can blend it.
pub fn pad() -> f64 {
    if gdk::Screen::default().is_some_and(|s| s.is_composited()) { 14.0 } else { 0.0 }
}

pub fn tick(_: &Window, _: &Proxy, _: bool) -> Option<Duration> {
    None
}

pub fn downloads() -> PathBuf {
    store::downloads()
}

pub fn open_path(p: &Path) {
    let _ = gio::AppInfo::launch_default_for_uri(&gio::File::for_path(p).uri(), None::<&gio::AppLaunchContext>);
}

/// Shows a download in the file manager instead of running it.
pub fn show_file(p: &Path) {
    let uri = gio::File::for_path(p).uri();
    let args = (vec![uri.to_string()], String::new()).to_variant();
    let asked = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).and_then(|b| {
        b.call_sync(Some("org.freedesktop.FileManager1"), "/org/freedesktop/FileManager1", "org.freedesktop.FileManager1", "ShowItems", Some(&args), None, gio::DBusCallFlags::NONE, 3000, gio::Cancellable::NONE)
    });
    if asked.is_err() {
        open_path(p.parent().unwrap_or(p));
    }
}

pub fn copy(text: &str) {
    gtk::Clipboard::get(&gdk::SELECTION_CLIPBOARD).set_text(text);
}

/// Asks for a file to read. Blocks until the person has picked one.
pub fn pick_file(title: &str, pattern: &str) -> Option<PathBuf> {
    let d = gtk::FileChooserNative::new(Some(title), None::<&gtk::Window>, gtk::FileChooserAction::Open, Some("Open"), Some("Cancel"));
    let f = gtk::FileFilter::new();
    f.add_pattern(pattern);
    f.set_name(Some(pattern));
    d.add_filter(f);
    let r = d.run();
    (r == gtk::ResponseType::Accept).then(|| d.filename()).flatten()
}

pub fn make_default() {
    let _ = std::process::Command::new("xdg-settings").args(["set", "default-web-browser", "db-surf.desktop"]).spawn();
}

/// WebKit's own sandbox needs bubblewrap, and where that can't run every page would crash.
fn sandbox_works() -> bool {
    let ok = |c: &str, a: &[&str]| std::process::Command::new(c).args(a).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success());
    ok("bwrap", &["--unshare-user", "--unshare-pid", "--unshare-net", "--ro-bind", "/", "/", "--proc", "/proc", "true"]) && ok("xdg-dbus-proxy", &["--version"])
}

fn slot() -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Vertical, 0)
}

fn action(k: &gdk::EventKey) -> Option<Ev> {
    let s = k.state();
    let (ctrl, shift, alt) = (s.contains(gdk::ModifierType::CONTROL_MASK), s.contains(gdk::ModifierType::SHIFT_MASK), s.contains(gdk::ModifierType::MOD1_MASK));
    let name = k.keyval().name()?;
    crate::keys(ctrl, shift, alt, &name.to_lowercase())
}

impl Shared {
    fn send(&self, e: Ev) {
        let _ = self.proxy.send_event(e);
    }

    /// Window edges resize, and the top right corner brings back the buttons in full screen.
    fn pointer(self: &Rc<Self>, w: &webkit2gtk::WebView, is_page: bool) {
        let edge = |win: &gtk::ApplicationWindow, w: &webkit2gtk::WebView, x: f64, y: f64| -> Option<(gdk::WindowEdge, &'static str)> {
            let state = win.window()?.state();
            if state.intersects(gdk::WindowState::FULLSCREEN | gdk::WindowState::MAXIMIZED) {
                return None;
            }
            let (x, y) = w.translate_coordinates(win, x as i32, y as i32)?;
            let (x, y, r, b) = (x as f64, y as f64, win.allocated_width() as f64 - EDGE, win.allocated_height() as f64 - EDGE);
            use gdk::WindowEdge::*;
            Some(match (x < EDGE, x > r, y < EDGE, y > b) {
                (true, _, true, _) => (NorthWest, "nw-resize"),
                (_, true, true, _) => (NorthEast, "ne-resize"),
                (true, _, _, true) => (SouthWest, "sw-resize"),
                (_, true, _, true) => (SouthEast, "se-resize"),
                (true, ..) => (West, "w-resize"),
                (_, true, ..) => (East, "e-resize"),
                (_, _, true, _) => (North, "n-resize"),
                (_, _, _, true) => (South, "s-resize"),
                _ => return None,
            })
        };
        w.add_events(gdk::EventMask::POINTER_MOTION_MASK | gdk::EventMask::BUTTON_PRESS_MASK | gdk::EventMask::SCROLL_MASK | gdk::EventMask::SMOOTH_SCROLL_MASK);
        // Alt and the mouse wheel go through the tabs: down to the next one, up to the one before.
        let (s, acc) = (Rc::downgrade(self), Cell::new(0.0));
        w.connect_scroll_event(move |_, e| {
            let Some(s) = s.upgrade() else { return glib::Propagation::Proceed };
            if !e.state().contains(gdk::ModifierType::MOD1_MASK) {
                acc.set(0.0);
                return glib::Propagation::Proceed;
            }
            let dy = match e.direction() {
                gdk::ScrollDirection::Down => 1.0,
                gdk::ScrollDirection::Up => -1.0,
                gdk::ScrollDirection::Smooth => e.delta().1,
                _ => 0.0,
            };
            // A touchpad sends many small steps; one tab per notch's worth.
            let a = acc.get() + dy;
            if a.abs() >= 1.0 {
                acc.set(0.0);
                s.send(Ev::Key(if a > 0.0 { "next" } else { "prev" }));
            } else {
                acc.set(a);
            }
            glib::Propagation::Stop
        });
        let (s, was, hot) = (Rc::downgrade(self), Cell::new(false), Cell::new(false));
        w.connect_motion_notify_event(move |w, e| {
            let Some(s) = s.upgrade() else { return glib::Propagation::Proceed };
            let (x, y) = e.position();
            let full = s.window.window().is_some_and(|w| w.state().contains(gdk::WindowState::FULLSCREEN));
            let near = full && w.translate_coordinates(&s.window, x as i32, y as i32).is_some_and(|(x, y)| x > s.window.allocated_width() - 200 && y < 110);
            if near != hot.replace(near) {
                s.send(Ev::Hot(near));
            }
            let at = edge(&s.window, w, x, y);
            if at.is_some() || was.get() {
                if let Some(g) = w.window() {
                    g.set_cursor(at.and_then(|(_, n)| gdk::Cursor::from_name(&g.display(), n)).as_ref());
                }
            }
            was.set(at.is_some());
            if at.is_some() { glib::Propagation::Stop } else { glib::Propagation::Proceed }
        });
        let s = Rc::downgrade(self);
        w.connect_button_press_event(move |w, e| {
            let Some(s) = s.upgrade() else { return glib::Propagation::Proceed };
            if is_page {
                s.send(Ev::Press);
                // The side buttons of a mouse.
                if let Some(k) = match e.button() { 8 => Some("back"), 9 => Some("fwd"), _ => None } {
                    s.send(Ev::Key(k));
                    return glib::Propagation::Stop;
                }
            }
            let (x, y) = e.position();
            if let (1, Some((d, _))) = (e.button(), edge(&s.window, w, x, y)) {
                let (rx, ry) = e.root();
                s.window.begin_resize_drag(d, 1, rx as i32, ry as i32, e.time());
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
    }

    fn page(self: &Rc<Self>, id: u64, url: Option<&str>, opener: Option<&webkit2gtk::WebView>) -> View {
        let slot = slot();
        self.overlay.add_overlay(&slot);
        let b = webkit2gtk::WebView::builder().user_content_manager(&UserContentManager::new());
        let w = match opener {
            Some(o) => b.related_view(o),
            None => b.web_context(&self.context),
        }
        .build();
        slot.pack_start(&w, true, true, 0);
        w.show();
        if let Some(s) = WebViewExt::settings(&w) {
            s.set_enable_developer_extras(true);
            s.set_javascript_can_access_clipboard(true);
            s.set_default_charset("utf-8");
            s.set_enable_media_stream(true);
            s.set_enable_webrtc(true);
            s.set_enable_encrypted_media(true);
            s.set_enable_mediasource(true);
            s.set_enable_media_capabilities(true);
            s.set_enable_media(true);
            s.set_enable_webgl(true);
            s.set_enable_back_forward_navigation_gestures(true);
            s.set_enable_smooth_scrolling(true);
            s.set_enable_page_cache(true);
            s.set_javascript_can_open_windows_automatically(false);
            s.set_media_playback_requires_user_gesture(false);
        }
        self.pointer(&w, true);
        self.wire(id, &w);
        if let Some(u) = url {
            self.filter(&w, u, &Cell::new(None));
            w.load_uri(u);
        }
        View { w, slot, _wry: None }
    }

    /// Puts the filter lists on a view, or takes them off, before the site at `url` loads.
    fn filter(&self, w: &webkit2gtk::WebView, url: &str, now: &Cell<Option<u32>>) {
        let want = if self.rules.borrow().on(url) { self.generation.get() } else { u32::MAX };
        if now.replace(Some(want)) == Some(want) {
            return;
        }
        let Some(m) = w.user_content_manager() else { return };
        m.remove_all_filters();
        if want != u32::MAX {
            for (_, f) in self.filters.borrow().iter() {
                // SAFETY: both pointers are alive, and the manager takes a reference of its own.
                unsafe { ffi::webkit_user_content_manager_add_filter(m.as_ptr(), *f) };
            }
        }
    }

    fn wire(self: &Rc<Self>, id: u64, w: &webkit2gtk::WebView) {
        if let Some(m) = w.user_content_manager() {
            m.register_script_message_handler_in_world("surf", "surf");
            m.add_script(&UserScript::for_world(WATCH, UserContentInjectedFrames::AllFrames, UserScriptInjectionTime::Start, "surf", &[], &[]));
            m.add_script(&UserScript::for_world(store::DARK_JS, UserContentInjectedFrames::TopFrame, UserScriptInjectionTime::Start, "surf", &[], &[]));
            let (s, v) = (self.clone(), w.downgrade());
            m.connect_script_message_received(Some("surf"), move |_, r| {
                let (Some(text), Some(v)) = (r.js_value().map(|v| v.to_string()), v.upgrade()) else { return };
                let page = v.uri().unwrap_or_default();
                let Some((tag, url)) = text.split_once(' ') else { return };
                if tag == "ICON" {
                    if url.len() < 2000 {
                        s.send(Ev::Icon(id, url.to_string()));
                    }
                    return;
                }
                if tag == "LOGIN" {
                    // The address is the view's own, never one the page could claim.
                    if let Ok(m) = serde_json::from_str::<serde_json::Value>(url) {
                        let (user, pass) = (m["u"].as_str().unwrap_or("").to_string(), m["p"].as_str().unwrap_or("").to_string());
                        s.send(Ev::Login { id, url: page.to_string(), user, pass });
                    }
                    return;
                }
                let kind = match tag { "IMG" => "image", "SCRIPT" => "script", "LINK" => "stylesheet", "IFRAME" => "sub_frame", "VIDEO" | "AUDIO" | "SOURCE" => "media", _ => "other" };
                if s.rules.borrow().on(&page) && shield::blocks(&s.engine, url, &page, kind) {
                    s.send(Ev::Blocked { id, host: store::host_of(url) });
                }
            });
        }

        let nav = {
            let s = self.clone();
            move |w: &webkit2gtk::WebView, loading: bool| {
                s.send(Ev::Nav { id, url: w.uri().unwrap_or_default().into(), loading, back: w.can_go_back(), fwd: w.can_go_forward() });
            }
        };
        let (s, n, now) = (self.clone(), nav.clone(), Cell::new(None));
        w.connect_load_changed(move |w, e| {
            if matches!(e, LoadEvent::Started | LoadEvent::Redirected) {
                // https in place of http, and no trackers in the address: the engine has only just started, so the old request stops here.
                if let Some((u, _)) = store::rewrite(&w.uri().unwrap_or_default()) {
                    w.stop_loading();
                    w.load_uri(&u);
                    return;
                }
            }
            if e != LoadEvent::Finished {
                s.filter(w, &w.uri().unwrap_or_default(), &now);
            }
            n(w, e != LoadEvent::Finished);
            if e == LoadEvent::Finished {
                s.send(Ev::Done(id));
            }
        });
        w.connect_uri_notify(move |w| nav(w, w.is_loading()));
        let s = self.clone();
        w.connect_title_notify(move |w| s.send(Ev::Title(id, w.title().unwrap_or_default().into())));

        let s = self.clone();
        w.connect_load_failed(move |_, _, _, e| {
            // Stopped by the user, or turned into a download: not an error worth a page.
            if !e.matches(NetworkError::Cancelled) && !e.matches(PolicyError::FrameLoadInterruptedByPolicyChange) && !e.matches(PluginError::WillHandleLoad) {
                s.send(Ev::Failed(id, e.message().into()));
            }
            true
        });
        let s = self.clone();
        w.connect_load_failed_with_tls_errors(move |_, uri, _, _| {
            s.send(Ev::Failed(id, format!("{} could not prove who it is, so Surf didn't open it. Its security certificate is not valid.", store::host_of(uri))));
            true
        });
        let s = self.clone();
        w.connect_web_process_terminated(move |_, _| s.send(Ev::Crashed(id)));
        let s = self.clone();
        w.connect_is_playing_audio_notify(move |w| s.send(Ev::Audio(id, w.is_playing_audio())));

        let s = self.clone();
        w.connect_enter_fullscreen(move |_| {
            s.send(Ev::Video(true));
            false
        });
        let s = self.clone();
        w.connect_leave_fullscreen(move |_| {
            s.send(Ev::Video(false));
            false
        });

        // A link or script that opens a window gets a new tab that still knows its opener.
        let s = self.clone();
        w.connect_create(move |w, a| {
            if !a.is_user_gesture() {
                return None;
            }
            let new = next_id();
            let view = s.page(new, None, Some(w));
            let widget = view.w.clone().upcast::<gtk::Widget>();
            s.adopted.borrow_mut().insert(new, view);
            s.send(Ev::Adopt(new));
            Some(widget)
        });

        let s = self.clone();
        w.connect_decide_policy(move |_, d, kind| {
            match kind {
                PolicyDecisionType::NavigationAction => {
                    let Some(mut a) = d.downcast_ref::<NavigationPolicyDecision>().and_then(|d| d.navigation_action()) else { return false };
                    let url = a.request().and_then(|r| r.uri()).unwrap_or_default().to_string();
                    let link = a.navigation_type() == NavigationType::LinkClicked;
                    let ctrl = a.modifiers() & gdk::ModifierType::CONTROL_MASK.bits() != 0;
                    if link && (a.mouse_button() == 2 || ctrl) {
                        d.ignore();
                        s.send(Ev::Open { url, background: true });
                        return true;
                    }
                    let scheme = url.split(':').next().unwrap_or("").to_ascii_lowercase();
                    if !["http", "https", "about", "blob", "data", "file", "javascript"].contains(&scheme.as_str()) {
                        // mailto:, magnet: and friends belong to other programs, and only a click may start one.
                        if a.is_user_gesture() && !a.is_redirect() {
                            let _ = gio::AppInfo::launch_default_for_uri(&url, None::<&gio::AppLaunchContext>);
                        }
                        d.ignore();
                        return true;
                    }
                    false
                }
                PolicyDecisionType::Response => {
                    let r = d.downcast_ref::<ResponsePolicyDecision>();
                    if r.is_some_and(|r| !r.is_mime_type_supported()) {
                        d.download();
                        return true;
                    }
                    false
                }
                _ => false,
            }
        });

        let win = self.window.clone();
        w.connect_permission_request(move |w, r| {
            let what = if let Some(m) = r.downcast_ref::<UserMediaPermissionRequest>() {
                match (m.is_for_audio_device(), m.is_for_video_device()) {
                    (true, true) => "use your camera and microphone",
                    (_, true) => "use your camera",
                    _ => "use your microphone",
                }
            } else if r.is::<GeolocationPermissionRequest>() {
                "know where you are"
            } else if r.is::<NotificationPermissionRequest>() {
                "show notifications"
            } else if r.is::<PointerLockPermissionRequest>() {
                r.allow();
                return true;
            } else {
                r.deny();
                return true;
            };
            let host = store::host_of(&w.uri().unwrap_or_default());
            let d = gtk::MessageDialog::new(Some(&win), gtk::DialogFlags::MODAL, gtk::MessageType::Question, gtk::ButtonsType::None, &format!("{host} wants to {what}"));
            d.add_button("Block", gtk::ResponseType::No);
            d.add_button("Allow", gtk::ResponseType::Yes);
            d.set_default_response(gtk::ResponseType::No);
            let r = r.clone();
            d.connect_response(move |d, a| {
                if a == gtk::ResponseType::Yes { r.allow() } else { r.deny() }
                d.close();
            });
            d.show_all();
            true
        });
    }

    fn downloads(self: &Rc<Self>) {
        let s = self.clone();
        self.context.connect_download_started(move |_, d| {
            let id = store::now_ms() * 1000 + next_id() % 1000;
            let path = Rc::new(RefCell::new(PathBuf::new()));
            let tell = {
                let (s, path) = (s.clone(), path.clone());
                move |d: &Download, state: &'static str| {
                    let p = path.borrow();
                    let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    let total = d.response().map_or(0, |r| r.content_length());
                    let size = if state == "busy" { total } else { d.received_data_length() };
                    let pct = if state == "busy" && total > 0 { (d.estimated_progress() * 100.0) as u64 } else { 0 };
                    s.send(Ev::Download { id, name, path: p.to_string_lossy().into_owned(), size, pct, state });
                }
            };
            let (t, p) = (tell.clone(), path.clone());
            d.connect_decide_destination(move |d, name| {
                *p.borrow_mut() = free_name(&downloads(), name);
                d.set_destination(&p.borrow().to_string_lossy());
                t(d, "busy");
                true
            });
            let (t, last) = (tell.clone(), Cell::new(Instant::now()));
            d.connect_received_data(move |d, _| {
                if last.get().elapsed() > Duration::from_millis(400) {
                    last.set(Instant::now());
                    t(d, "busy");
                }
            });
            let failed = Rc::new(Cell::new(false));
            let f = failed.clone();
            d.connect_failed(move |_, _| f.set(true));
            d.connect_finished(move |d| {
                if !path.borrow().as_os_str().is_empty() {
                    tell(d, if failed.get() { "failed" } else { "done" });
                }
            });
        });
    }
}

/// A file name that is safe and not taken yet: "a.pdf", then "a (1).pdf".
fn free_name(dir: &Path, name: &str) -> PathBuf {
    let clean: String = name.chars().map(|c| if c == '/' || c.is_control() { '_' } else { c }).collect();
    let clean = clean.trim_start_matches('.').trim();
    let clean = if clean.is_empty() { "download" } else { clean };
    // File systems stop at 255 bytes, and the tail holds the type.
    let (stem, ext) = match clean.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() && e.len() < 12 => (s, format!(".{e}")),
        _ => (clean, String::new()),
    };
    let mut cut = stem.len().min(200);
    while !stem.is_char_boundary(cut) {
        cut -= 1;
    }
    let stem = &stem[..cut];
    (0..).map(|n| dir.join(if n == 0 { format!("{stem}{ext}") } else { format!("{stem} ({n}){ext}") })).find(|p| !p.exists()).unwrap()
}

impl Host {
    pub fn new(window: &Window, web_dir: &Path, private: bool, proxy: Proxy, engine: shield::Shared) -> Self {
        let overlay = gtk::Overlay::new();
        if let Some(v) = window.default_vbox() {
            v.pack_start(&overlay, true, true, 0);
        }
        overlay.show();
        let context = if private {
            webkit2gtk::WebContext::new_ephemeral()
        } else {
            let data = web_dir.to_string_lossy();
            let m = WebsiteDataManager::builder().base_data_directory(data.as_ref()).base_cache_directory(web_dir.join("cache").to_string_lossy().as_ref()).build();
            if let Some(c) = m.cookie_manager() {
                let _ = std::fs::create_dir_all(web_dir);
                c.set_persistent_storage(&web_dir.join("cookies.sqlite").to_string_lossy(), CookiePersistentStorage::Sqlite);
            }
            webkit2gtk::WebContext::builder().website_data_manager(&m).build()
        };
        if let Some(m) = context.website_data_manager() {
            m.set_itp_enabled(true);
        }
        // This has to come before the first page.
        if sandbox_works() {
            context.set_sandbox_enabled(true);
        } else {
            eprintln!("surf: bubblewrap can't run here, so pages open without WebKit's extra sandbox");
        }
        let rules = Rc::new(RefCell::new(Rules::default()));
        let gtk_window = window.gtk_window().clone();
        let s = Rc::new(Shared {
            overlay,
            window: gtk_window.clone(),
            context,
            proxy,
            rules: rules.clone(),
            filters: Rc::default(),
            generation: Cell::new(0),
            engine,
            adopted: RefCell::default(),
            pop_rect: Cell::new(None),
        });
        s.downloads();
        let h = Host { s: s.clone(), rules };
        gtk_window.connect_key_press_event(move |_, k| match action(k) {
            Some(e) => {
                s.send(e);
                glib::Propagation::Stop
            }
            None => glib::Propagation::Proceed,
        });
        h
    }

    /// Surf's own views: the window itself, and the floating panel.
    pub fn own(&self, html: &str, pop: bool) -> wry::Result<View> {
        let slot = slot();
        if pop {
            self.s.overlay.add_overlay(&slot);
            // GTK would size the panel by its content; Surf knows the exact rectangle.
            let (s, mine) = (Rc::downgrade(&self.s), slot.clone());
            self.s.overlay.connect_get_child_position(move |o, c| {
                let (Some(s), true) = (s.upgrade(), c == mine.upcast_ref::<gtk::Widget>()) else { return None };
                let (x, y, w, h, r, b) = s.pop_rect.get()?;
                let (ow, oh) = (o.allocated_width() as f64, o.allocated_height() as f64);
                let x = r.map_or(x, |r| ow - r);
                let y = b.map_or(y, |b| oh - b);
                Some(gtk::Allocation::new(x as i32, y as i32, w.max(1.0) as i32, h.max(1.0) as i32))
            });
        } else {
            self.s.overlay.add(&slot);
        }
        let proxy = self.s.proxy.clone();
        // Kept apart from the pages: a process and a memory-only session of its own.
        let web = WebViewBuilder::new()
            .with_incognito(true)
            .with_html(html)
            .with_transparent(pop)
            .with_background_color(if pop { (0, 0, 0, 0) } else { (10, 11, 15, 255) })
            .with_ipc_handler(move |r| {
                let m = r.into_body();
                let _ = proxy.send_event(if pop { Ev::Pop(m) } else { Ev::Ui(m) });
            })
            .with_navigation_handler(|u| u.starts_with("about:"))
            .with_devtools(cfg!(debug_assertions))
            .build_gtk(&slot)?;
        let w = web.webview();
        w.set_hexpand(true);
        w.set_vexpand(true);
        self.s.pointer(&w, false);
        slot.show();
        Ok(View { w, slot, _wry: Some(web) })
    }

    pub fn page(&self, id: u64, url: &str) -> wry::Result<View> {
        Ok(self.s.page(id, Some(url), None))
    }

    /// Cookies, cache and everything else sites have stored.
    pub fn wipe(&self, _: &View) {
        if let Some(m) = self.s.context.website_data_manager() {
            m.clear(WebsiteDataTypes::ALL, glib::TimeSpan::from_seconds(0), gio::Cancellable::NONE, |_| ());
        }
    }

    pub fn adopted(&self, id: u64) -> Option<View> {
        self.s.adopted.borrow_mut().remove(&id)
    }

    pub fn drop_view(&self, v: View) {
        self.s.overlay.remove(&v.slot);
    }

    pub fn raise(&self, pop: &View) {
        self.s.overlay.reorder_overlay(&pop.slot, -1);
    }

    pub fn place(&self, v: &View, (x, y, ..): (f64, f64, f64, f64), show: bool) {
        v.slot.set_margin_start(x as i32);
        v.slot.set_margin_top(y as i32);
        v.slot.set_visible(show);
    }

    pub fn place_pop(&self, v: &View, (x, y, w, h): (f64, f64, f64, f64), (win_w, win_h): (f64, f64), show: bool, right: bool) {
        // Held by the nearest side, so it stays put while the window changes size.
        let (from_right, from_bottom) = (right.then(|| win_w - x), (y > win_h / 2.0).then(|| win_h - y));
        self.s.pop_rect.set(Some((x, y, w, h.min(win_h), from_right, from_bottom)));
        v.slot.set_visible(show);
        self.raise(v);
        self.s.overlay.queue_resize();
    }

    /// Pages are told to prefer dark while websites follow the dark theme.
    pub fn dark(&self, on: bool) {
        if let Some(g) = gtk::Settings::default() {
            g.set_gtk_application_prefer_dark_theme(on);
        }
    }

    pub fn cookies(&self, block_cross_site: bool) {
        if let Some(c) = self.s.context.cookie_manager() {
            c.set_accept_policy(if block_cross_site { CookieAcceptPolicy::NoThirdParty } else { CookieAcceptPolicy::Always });
        }
    }

    /// Hands the lists to WebKit, which compiles each one once and then reuses the result.
    pub fn lists(&self, lists: Vec<(String, String)>, dir: &Path) {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let path = dir.join("filters");
        let _ = std::fs::create_dir_all(&path);
        let Ok(cpath) = CString::new(path.to_string_lossy().as_bytes()) else { return };
        // SAFETY: the path is a valid string; the store is kept for the rest of the program.
        let store = unsafe { ffi::webkit_user_content_filter_store_new(cpath.as_ptr()) };
        let names: Vec<String> = lists.iter().map(|(n, _)| n.clone()).collect();
        self.s.filters.borrow_mut().retain(|(n, _)| names.contains(n));
        self.s.generation.set(self.s.generation.get() + 1);
        for (name, text) in lists {
            let mut h = DefaultHasher::new();
            (env!("CARGO_PKG_VERSION"), &text).hash(&mut h);
            let mark = path.join(format!("{name}.hash"));
            let hash = format!("{:x}", h.finish());
            let fresh = std::fs::read_to_string(&mark).is_ok_and(|m| m == hash);
            let job = Job { s: self.s.clone(), store, name: name.clone(), mark, hash };
            if fresh {
                job.load(text);
            } else {
                job.compile(text);
            }
        }
    }
}

/// One list on its way through WebKit's filter store.
struct Job {
    s: Rc<Shared>,
    store: *mut ffi::WebKitUserContentFilterStore,
    name: String,
    mark: PathBuf,
    hash: String,
}

type Then = Box<dyn FnOnce(*mut gio::ffi::GAsyncResult)>;

unsafe extern "C" fn done(_: *mut glib::gobject_ffi::GObject, r: *mut gio::ffi::GAsyncResult, data: glib::ffi::gpointer) {
    // SAFETY: `data` is the box handed over in `Job`, and GIO calls back exactly once.
    let f = unsafe { Box::from_raw(data as *mut Then) };
    f(r);
}

impl Job {
    fn ready(self, f: *mut ffi::WebKitUserContentFilter) {
        let _ = std::fs::write(&self.mark, &self.hash);
        let mut all = self.s.filters.borrow_mut();
        all.retain(|(n, _)| *n != self.name);
        all.push((self.name, f));
        self.s.generation.set(self.s.generation.get() + 1);
    }

    fn load(self, text: String) {
        let Ok(id) = CString::new(self.name.as_str()) else { return };
        let store = self.store;
        let then: Then = Box::new(move |r| {
            // SAFETY: `r` belongs to this store's load call; a null filter means it isn't there.
            let f = unsafe { ffi::webkit_user_content_filter_store_load_finish(self.store, r, std::ptr::null_mut()) };
            if f.is_null() { self.compile(text) } else { self.ready(f) }
        });
        // SAFETY: the store is alive and `done` takes the box back.
        unsafe { ffi::webkit_user_content_filter_store_load(store, id.as_ptr() as *const c_char, std::ptr::null_mut(), Some(done), Box::into_raw(Box::new(then)) as _) };
    }

    fn compile(self, text: String) {
        glib::spawn_future_local(async move {
            let json = gio::spawn_blocking(move || shield::webkit_json(&text, RULES_MAX)).await;
            let (Ok(Some(json)), Ok(id)) = (json, CString::new(self.name.as_str())) else { return };
            let bytes = glib::Bytes::from_owned(json.into_bytes());
            let store = self.store;
            let then: Then = Box::new(move |r| {
                let mut err = std::ptr::null_mut();
                // SAFETY: `r` belongs to this store's save call, and `err` is ours to free.
                let f = unsafe { ffi::webkit_user_content_filter_store_save_finish(self.store, r, &mut err) };
                if f.is_null() {
                    let why: Option<glib::Error> = unsafe { (!err.is_null()).then(|| glib::translate::from_glib_full(err)) };
                    eprintln!("surf: WebKit could not compile the {} list: {why:?}", self.name);
                } else {
                    self.ready(f);
                }
            });
            use glib::translate::ToGlibPtr;
            // SAFETY: as above; WebKit keeps its own reference to the bytes.
            unsafe { ffi::webkit_user_content_filter_store_save(store, id.as_ptr() as *const c_char, bytes.to_glib_none().0, std::ptr::null_mut(), Some(done), Box::into_raw(Box::new(then)) as _) };
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn download_names() {
        let d = std::env::temp_dir().join(format!("surf-names-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        assert_eq!(free_name(&d, "../../etc/passwd"), d.join("_.._etc_passwd"));
        assert_eq!(free_name(&d, ""), d.join("download"));
        std::fs::write(d.join("a.tar"), "").unwrap();
        assert_eq!(free_name(&d, "a.tar"), d.join("a (1).tar"));
        assert!(free_name(&d, &"ş".repeat(400)).file_name().unwrap().len() <= 220);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
