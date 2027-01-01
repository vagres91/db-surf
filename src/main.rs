//! Surf: one window, one bar on the left, pages next to it.
//!
//! Three kinds of web view share the window. The *ui* view fills it and draws the bar, the
//! title bar and Surf's own pages. Each tab has a *page* view over the content area. A small
//! *pop* view floats on top for the address box and menus. Only ui and pop can talk to this
//! program; pages get no bridge at all.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(target_os = "linux")]
mod appmenu;
mod import;
mod instance;
#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(windows, path = "windows.rs")]
mod plat;
mod shield;
mod store;
mod vault;

use plat::{Host, View};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};
use store::{Store, host_of};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::window::{Fullscreen, ResizeDirection, Window, WindowBuilder};

const TITLE_H: f64 = 30.0;
/// Background tabs that keep their page in memory; the rest sleep until they are opened again.
const AWAKE: usize = 3;
/// A background tab left alone this long goes to sleep too.
const SLEEP_AFTER: Duration = Duration::from_secs(10 * 60);
/// The bar is drawn at most this often, however busy the pages are.
const FRAME: Duration = Duration::from_millis(30);

pub enum Ev {
    Ui(String),
    Pop(String),
    /// The page's address or loading state changed.
    Nav { id: u64, url: String, loading: bool, back: bool, fwd: bool },
    Title(u64, String),
    /// The address of the site's own icon, as the page names it.
    Icon(u64, String),
    /// Sound started or stopped in a tab.
    Audio(u64, bool),
    /// The page's process died.
    Crashed(u64),
    /// Open this address in the tab instead: https, or without trackers.
    Redirect(u64, String),
    /// A choice from the menus in the desktop's top bar.
    Menu(String),
    /// The page finished loading, so it belongs in the history.
    Done(u64),
    Blocked { id: u64, host: String },
    Failed(u64, String),
    /// A link or script asked for a new tab.
    Open { url: String, background: bool },
    /// A page opened a window of its own that is waiting in `Host::adopted`.
    #[cfg(target_os = "linux")]
    Adopt(u64),
    Key(&'static str),
    Pick(usize),
    /// The pointer is (or no longer is) near the window buttons' corner.
    Hot(bool),
    Press,
    Video(bool),
    Download { id: u64, name: String, path: String, size: u64, pct: u64, state: &'static str },
    Reader(u64, String),
    /// A page sent a sign-in form with a password in it.
    Login { id: u64, url: String, user: String, pass: String },
    /// What was read from another browser, in the background.
    Imported(String, import::Found),
    News(shield::News),
    /// Another start of Surf passed its addresses on.
    Remote(Vec<String>),
}

pub type Proxy = EventLoopProxy<Ev>;

/// What a page view needs to know about protection while it loads.
#[derive(Default)]
pub struct Rules {
    pub block: bool,
    pub off: HashSet<String>,
}

impl Rules {
    pub fn on(&self, url: &str) -> bool {
        self.block && !self.off.contains(&host_of(url))
    }
}

struct Tab {
    id: u64,
    /// One of Surf's own pages, shown instead of the site.
    page: Option<String>,
    /// The Surf page this tab started from, so Back can return to it.
    from: Option<String>,
    view: Option<View>,
    url: String,
    title: String,
    loading: bool,
    icon: Option<String>,
    pinned: bool,
    muted: bool,
    audio: bool,
    crashed: Option<Instant>,
    back: bool,
    fwd: bool,
    blocked: Vec<String>,
    error: Option<String>,
    reader: Option<Value>,
    zoom: f64,
    /// When this tab was last the one on screen.
    used: Instant,
}

impl Tab {
    fn new(page: &str) -> Self {
        Tab { id: plat::next_id(), page: Some(page.into()), from: None, view: None, url: String::new(), title: String::new(), loading: false, icon: None, pinned: false, muted: false, audio: false, crashed: None, back: false, fwd: false, blocked: vec![], error: None, reader: None, zoom: 1.0, used: Instant::now() }
    }
    fn name(&self) -> String {
        match self.page.as_deref() {
            Some("new") => "New tab".into(),
            Some(p) => p[..1].to_uppercase() + &p[1..],
            None if self.title.is_empty() => host_of(&self.url),
            None => self.title.clone(),
        }
    }
    fn site_visible(&self) -> bool {
        self.page.is_none() && self.error.is_none() && self.reader.is_none()
    }
    /// A site tab whose page was let go to save memory; it loads again when opened.
    fn asleep(&self) -> bool {
        self.page.is_none() && self.view.is_none() && self.error.is_none() && !self.url.is_empty()
    }
}

struct App {
    window: Window,
    host: Host,
    ui: View,
    pop: View,
    proxy: Proxy,
    store: Store,
    private: bool,
    /// A window of its own, made by dragging a tab out: it leaves the session and the
    /// hand-over of addresses to the main window.
    extra: bool,
    tabs: Vec<Tab>,
    cur: u64,
    closed: Vec<String>,
    popped: Option<&'static str>,
    pop_h: f64,
    /// Room around the floating panel for its shadow, where the desktop can draw one.
    pad: f64,
    pop_gone: Option<(&'static str, Instant)>,
    dl_dot: bool,
    video: bool,
    lists: String,
    shared: shield::Shared,
    vault: Result<vault::Vault, String>,
    /// A password waiting for "Save", with the site it belongs to.
    offer: Option<(String, String, String)>,
    note: String,
    sources: Value,
    dirty: bool,
    /// Changes that can wait a moment to be drawn, like the blocked count.
    soon: bool,
    unsaved_count: bool,
    quit: bool,
}

const READER: &str = r#"(()=>{const len=(e)=>(e.innerText||'').trim().length;let best=null,top=0;
for(const e of document.querySelectorAll('article,main,section,div,td')){let n=0;for(const c of e.children){if(c.tagName==='P')n+=len(c);else for(const g of c.children)if(g.tagName==='P')n+=len(g)/2}if(n>top){top=n;best=e}}
const parts=[];if(best&&top>200)for(const e of best.querySelectorAll('p,h2,h3,li,blockquote,pre')){if(e.closest('nav,footer,aside,form')||e.parentElement.closest('p,li,blockquote,pre'))continue;const x=(e.innerText||'').trim();if(x)parts.push([{H2:'H',H3:'H',LI:'L',BLOCKQUOTE:'B',PRE:'C'}[e.tagName]||'P',x.slice(0,20000)]);if(parts.length>3000)break}
const h=document.querySelector('h1');return{title:((h&&h.innerText)||document.title).trim().slice(0,300),parts}})()"#;

impl App {
    fn tab(&self) -> &Tab {
        self.tabs.iter().find(|t| t.id == self.cur).unwrap_or(&self.tabs[0])
    }
    fn tab_mut(&mut self) -> &mut Tab {
        let i = self.tabs.iter().position(|t| t.id == self.cur).unwrap_or(0);
        &mut self.tabs[i]
    }
    fn by_id(&mut self, id: u64) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }
    /// Whether Surf draws the title bar itself, instead of the desktop.
    fn own_frame(&self) -> bool {
        self.store.set["frame"] == "surf"
    }
    fn full(&self) -> bool {
        self.window.fullscreen().is_some()
    }
    fn size(&self) -> (f64, f64) {
        let s: LogicalSize<f64> = self.window.inner_size().to_logical(self.window.scale_factor());
        (s.width, s.height)
    }
    fn origin(&self) -> (f64, f64) {
        if self.video {
            return (0.0, 0.0);
        }
        (if self.store.on("wide") { 264.0 } else { 64.0 }, if self.full() || !self.own_frame() { 0.0 } else { TITLE_H })
    }

    // ---- drawing ----

    fn state(&self) -> Value {
        let t = self.tab();
        let page = |p: &str| t.page.as_deref() == Some(p);
        json!({
            "tabs": self.tabs.iter().map(|t| json!({"id": t.id, "page": t.page, "url": t.url, "title": t.name(), "loading": t.loading, "icon": t.icon, "pinned": t.pinned, "muted": t.muted, "audio": t.audio, "asleep": t.asleep()})).collect::<Vec<_>>(),
            "tab": {
                "id": t.id, "page": t.page, "url": t.url, "title": t.name(), "loading": t.loading && t.page.is_none(),
                "back": self.can_back(), "fwd": self.can_fwd(), "blocked": t.blocked, "error": t.error, "reader": t.reader, "pinned": t.pinned, "muted": t.muted, "audio": t.audio,
            },
            "set": self.store.set, "wide": self.store.on("wide"), "priv": self.private, "full": self.full(), "video": self.video,
            "pop": self.popped, "marked": self.store.marked(&t.url), "siteOn": self.store.site_on(&host_of(&t.url)),
            "marks": self.store.marks,
            "hist": if page("history") { &self.store.hist[..self.store.hist.len().min(500)] } else { &[] },
            "dls": self.store.dls, "dlDot": self.dl_dot, "today": self.store.today(), "lists": self.lists,
            "ver": env!("CARGO_PKG_VERSION"), "pad": self.pad,
            "vault": if page("settings") { self.vault.as_ref().map(|v| v.summary()).unwrap_or_else(|e| json!({"error": e})) } else { Value::Null },
            "offer": self.offer.as_ref().map(|(u, user, _)| json!({"host": host_of(u), "user": user})),
            "fillable": self.vault.as_ref().map_or(0, |v| if t.page.is_none() { v.logins_for(&t.url).len() } else { 0 }),
            "cardCount": self.vault.as_ref().map_or(0, |v| v.cards.len()),
            "logins": if self.popped == Some("logins") { self.vault.as_ref().map(|v| v.logins_for(&t.url).iter().map(|l| json!({"id": l["id"], "user": l["user"]})).collect::<Vec<_>>()).unwrap_or_default() } else { vec![] },
            "cardList": if self.popped == Some("cards") { self.vault.as_ref().map(|v| v.summary()["cards"].clone()).unwrap_or_default() } else { Value::Null },
            "sources": self.sources, "note": self.note,
        })
    }

    fn draw(&mut self) {
        let js = format!("window.draw&&draw({})", self.state());
        self.ui.eval(&js);
        if self.popped.is_some() {
            self.pop.eval(&js);
        }
        let title = if self.private { format!("{} (private) - Surf", self.tab().name()) } else { format!("{} - Surf", self.tab().name()) };
        self.window.set_title(&title);
    }

    fn layout(&mut self) {
        let (w, h) = self.size();
        let (x, y) = self.origin();
        // On Windows a page swallows the mouse, so a thin edge stays free for resizing.
        let edge = if cfg!(windows) && !self.full() && !self.window.is_maximized() && !self.video { 4.0 } else { 0.0 };
        self.host.place(&self.ui, (0.0, 0.0, w, h), true);
        for t in &self.tabs {
            if let Some(v) = &t.view {
                let show = t.id == self.cur && t.site_visible();
                self.host.place(v, (x, y, (w - x - edge).max(1.0), (h - y - edge).max(1.0)), show);
            }
        }
        let ph = self.pop_h.max(20.0);
        let rect = match self.popped {
            Some("find") => (x + 10.0, y + 12.0, (w - x - 20.0).min(520.0), ph),
            Some("text") => (w - 370.0, y + 12.0, 350.0, ph),
            Some("dl") => (x + 10.0, y + 12.0, 340.0, ph),
            Some("shield") => (x + 10.0, h - 10.0 - ph, 340.0, ph),
            Some("menu") => (x + 10.0, h - 10.0 - ph, 270.0, ph),
            Some("save" | "logins" | "cards") => (w - 360.0, y + 12.0, 340.0, ph),
            Some("win") => (w - 112.0, 12.0, 94.0, ph),
            _ => (0.0, 0.0, 10.0, 10.0),
        };
        let r = (rect.0 - self.pad, rect.1 - self.pad, rect.2 + 2.0 * self.pad, rect.3 + 2.0 * self.pad);
        self.host.place_pop(&self.pop, r, (w, h), self.popped.is_some(), self.popped == Some("win"));
    }

    fn refresh(&mut self) {
        self.wake();
        self.nap();
        self.layout();
        self.dirty = true;
    }

    // ---- sleeping tabs ----

    /// The tab on screen always has its page.
    fn wake(&mut self) {
        let t = self.tab_mut();
        t.used = Instant::now();
        if t.asleep() {
            let (id, url) = (t.id, t.url.clone());
            self.load(id, &url);
        }
    }

    /// Lets go of the pages of background tabs nobody is looking at: each one is a whole web
    /// process, and they are what makes a computer slow down with many tabs open.
    fn nap(&mut self) {
        if !self.store.on("sleep") {
            return;
        }
        let cur = self.cur;
        let mut awake: Vec<usize> = (0..self.tabs.len())
            .filter(|&i| {
                let t = &self.tabs[i];
                t.id != cur && t.page.is_none() && t.view.is_some() && !t.audio
            })
            .collect();
        awake.sort_by_key(|&i| std::cmp::Reverse(self.tabs[i].used));
        let tired: Vec<usize> = awake.iter().enumerate().filter(|(n, i)| *n >= AWAKE || self.tabs[**i].used.elapsed() > SLEEP_AFTER).map(|(_, i)| *i).collect();
        for i in tired {
            let t = &mut self.tabs[i];
            if let Some(v) = t.view.take() {
                self.host.drop_view(v);
            }
            (t.loading, t.back, t.fwd) = (false, false, false);
            self.dirty = true;
        }
    }

    // ---- floating panel ----

    fn show_pop(&mut self, kind: &'static str) {
        self.popped = Some(kind);
        self.pop_h = 60.0;
        self.pop_gone = None;
        self.refresh();
        let js = format!("window.draw&&(draw({}),show({}))", self.state(), json!(kind));
        self.pop.eval(&js);
        if kind != "win" {
            self.pop.focus();
        }
    }

    fn hide_pop(&mut self, refocus: bool) {
        if let Some(k) = self.popped.take() {
            self.pop_gone = Some((k, Instant::now()));
            if k == "text" {
                self.with_view(|v| v.find("", 0));
            }
            self.refresh();
            if refocus && k != "win" {
                self.focus();
            }
        }
    }

    fn toggle_pop(&mut self, kind: &'static str) {
        // Pressing the button first takes the focus away and closes the panel; that press must not open it again.
        let just_closed = self.pop_gone.is_some_and(|(k, t)| k == kind && t.elapsed() < Duration::from_millis(350));
        if self.popped == Some(kind) {
            self.hide_pop(true);
        } else if !just_closed {
            self.show_pop(kind);
        }
        self.pop_gone = None;
    }

    fn focus(&self) {
        let t = self.tab();
        match &t.view {
            Some(v) if t.site_visible() => v.focus(),
            _ => self.ui.focus(),
        }
    }

    // ---- tabs ----

    fn with_view(&self, f: impl FnOnce(&View)) {
        let t = self.tab();
        if let (Some(v), None) = (&t.view, &t.page) {
            f(v);
        }
    }

    fn can_back(&self) -> bool {
        let t = self.tab();
        t.reader.is_some() || (t.page.is_none() && (t.back || t.from.is_some()))
    }
    fn can_fwd(&self) -> bool {
        let t = self.tab();
        if t.page.is_some() { t.view.is_some() && t.page == t.from } else { t.fwd }
    }

    fn add(&mut self, page: &str) {
        let t = Tab::new(page);
        self.cur = t.id;
        self.tabs.push(t);
        self.refresh();
        self.focus();
    }

    fn open(&mut self, url: &str, background: bool) {
        let mut t = Tab::new("new");
        t.page = None;
        t.url = url.into();
        let id = t.id;
        // A new tab belongs next to the one it came from.
        let at = self.tabs.iter().position(|t| t.id == self.cur).map_or(self.tabs.len(), |i| i + 1);
        self.tabs.insert(at, t);
        self.load(id, url);
        if !background {
            self.cur = id;
        }
        self.refresh();
        self.save_session();
        if !background {
            self.focus();
        }
    }

    /// A tab that comes back from the last session: it loads only once it is opened.
    fn restore(&mut self, url: &str, title: &str, pinned: bool) {
        let mut t = Tab::new("new");
        (t.page, t.url, t.title, t.pinned) = (None, url.into(), title.into(), pinned);
        t.used = Instant::now() - SLEEP_AFTER;
        self.cur = t.id;
        self.tabs.push(t);
    }

    /// Moves a tab to another place in the list. Pinned tabs stay together at the top.
    fn move_tab(&mut self, id: u64, to: usize) {
        let Some(i) = self.tabs.iter().position(|t| t.id == id) else { return };
        let t = self.tabs.remove(i);
        let pins = self.tabs.iter().take_while(|t| t.pinned).count();
        let at = if t.pinned { to.min(pins) } else { to.clamp(pins, self.tabs.len()) };
        self.tabs.insert(at, t);
        self.save_session();
        self.refresh();
    }

    /// Opens a tab in a window of its own, where it was dropped, and takes it from this one.
    fn tear(&mut self, id: u64, at: Option<(i64, i64)>) {
        let Some(t) = self.tabs.iter().find(|t| t.id == id) else { return };
        if self.tabs.len() < 2 || t.page.is_some() || t.url.is_empty() {
            return;
        }
        let url = t.url.clone();
        let Ok(exe) = std::env::current_exe() else { return };
        let mut c = std::process::Command::new(exe);
        c.arg(if self.private { "--private" } else { "--window" });
        if let Some((x, y)) = at {
            c.arg(format!("--at={x},{y}"));
        }
        if c.arg(&url).spawn().is_ok() {
            self.close(id);
            // It lives on in the other window, so it isn't a closed tab here.
            if self.closed.last() == Some(&url) {
                self.closed.pop();
            }
        }
    }

    /// Sends a tab to a site, making its page view the first time.
    fn load(&mut self, id: u64, url: &str) {
        let fixed = store::rewrite(url).map(|(u, _)| u);
        let url = fixed.as_deref().unwrap_or(url);
        let Some(i) = self.tabs.iter().position(|t| t.id == id) else { return };
        let t = &mut self.tabs[i];
        if t.page.is_some() {
            t.from = t.page.take();
        }
        (t.url, t.title, t.loading, t.error, t.reader) = (url.into(), String::new(), true, None, None);
        t.blocked.clear();
        match &t.view {
            Some(v) => {
                v.load(url);
            }
            None => match self.host.page(id, url) {
                Ok(v) => {
                    t.view = Some(v);
                    self.host.raise(&self.pop);
                }
                Err(e) => {
                    t.loading = false;
                    t.error = Some(e.to_string());
                }
            },
        }
        self.save_session();
    }

    fn go(&mut self, text: &str) {
        let url = store::resolve(text, self.store.set["engine"].as_str().unwrap_or(""));
        self.load(self.cur, &url);
        self.refresh();
        self.focus();
    }

    fn page(&mut self, page: &str) {
        if !["new", "bookmarks", "history", "downloads", "settings"].contains(&page) {
            return;
        }
        if page == "downloads" {
            self.dl_dot = false;
        }
        if self.tab().page.is_some() || page == "new" {
            let t = self.tab_mut();
            if t.page.is_none() {
                // Home keeps the site around: Forward goes back to it.
                t.from = Some(page.into());
            }
            t.page = Some(page.into());
            (t.reader, t.error) = (None, None);
            if t.from.is_some() {
                t.from = Some(page.into());
            }
            self.refresh();
            self.focus();
        } else if let Some(id) = self.tabs.iter().find(|t| t.page.as_deref() == Some(page)).map(|t| t.id) {
            self.pick(id);
        } else {
            self.add(page);
        }
    }

    fn pick(&mut self, id: u64) {
        if self.by_id(id).is_some() {
            self.cur = id;
            self.refresh();
            self.focus();
            self.save_session();
        }
    }

    fn close(&mut self, id: u64) {
        let Some(i) = self.tabs.iter().position(|t| t.id == id) else { return };
        let was_empty = self.tabs.len() == 1 && self.tabs[0].page.as_deref() == Some("new");
        if was_empty {
            self.quit = true;
            return;
        }
        let t = self.tabs.remove(i);
        if t.url.starts_with("http") {
            self.closed.push(t.url.clone());
        }
        if let Some(v) = t.view {
            self.host.drop_view(v);
        }
        if self.tabs.is_empty() {
            self.add("new");
        } else if self.cur == id {
            self.cur = self.tabs[i.min(self.tabs.len() - 1)].id;
            self.refresh();
            self.focus();
        }
        self.dirty = true;
        self.save_session();
    }

    fn step(&mut self, d: isize) {
        let n = self.tabs.len() as isize;
        let i = self.tabs.iter().position(|t| t.id == self.cur).unwrap_or(0) as isize;
        self.pick(self.tabs[(i + d).rem_euclid(n) as usize].id);
    }

    fn save_session(&self) {
        if self.extra {
            return;
        }
        let titles: Vec<String> = self.tabs.iter().filter(|t| t.page.is_none()).map(|t| t.title.clone()).collect();
        let urls: Vec<&str> = self.tabs.iter().filter(|t| t.page.is_none()).map(|t| t.url.as_str()).collect();
        let at = self.tabs.iter().filter(|t| t.page.is_none()).position(|t| t.id == self.cur);
        let pinned: Vec<&str> = self.tabs.iter().filter(|t| t.page.is_none() && t.pinned).map(|t| t.url.as_str()).collect();
        self.store.save("session.json", &json!({"urls": urls, "titles": titles, "at": at, "pinned": pinned}));
    }

    fn back(&mut self) {
        let t = self.tab_mut();
        if t.reader.take().is_some() || t.page.is_some() {
        } else if t.back {
            t.error = None;
            if let Some(v) = &t.view {
                v.back();
            }
        } else if t.from.is_some() {
            t.page = t.from.clone();
            t.error = None;
        }
        self.refresh();
    }

    fn fwd(&mut self) {
        if !self.can_fwd() {
            return;
        }
        let t = self.tab_mut();
        if t.page.is_some() {
            t.page = None;
        } else if let Some(v) = &t.view {
            v.fwd();
        }
        self.refresh();
    }

    fn reload(&mut self) {
        let t = self.tab_mut();
        if t.page.is_some() {
            return;
        }
        t.reader = None;
        let url = t.url.clone();
        if t.error.take().is_some() || t.view.is_none() {
            let id = t.id;
            self.load(id, &url);
        } else if let Some(v) = &t.view {
            if t.loading {
                v.stop();
                t.loading = false;
            } else {
                v.reload();
            }
        }
        self.refresh();
    }

    fn zoom(&mut self, f: impl Fn(f64) -> f64) {
        let t = self.tab_mut();
        if let (Some(v), None) = (&t.view, &t.page) {
            t.zoom = f(t.zoom).clamp(0.3, 4.0);
            v.zoom(t.zoom);
        }
    }

    fn set_full(&mut self, on: bool) {
        self.window.set_fullscreen(on.then_some(Fullscreen::Borderless(None)));
        if self.popped == Some("win") {
            self.hide_pop(false);
        }
        self.refresh();
    }

    fn sync_rules(&self) {
        let mut r = self.host.rules.borrow_mut();
        r.block = self.store.on("block");
        r.off = self.store.off.iter().cloned().collect();
    }

    fn update_lists(&self, force: bool) {
        let level = self.store.set["level"].as_str().unwrap_or("standard").to_string();
        let proxy = self.proxy.clone();
        shield::start(self.store.dir.clone(), level, force, self.shared.clone(), move |n| {
            let _ = proxy.send_event(Ev::News(n));
        });
    }

    fn wipe(&mut self) {
        self.store.hist.clear();
        self.store.save_hist();
        self.host.wipe(&self.ui);
    }

    // ---- commands from the bar and the panel ----

    fn command(&mut self, raw: &str, from_pop: bool) {
        let Ok(m) = serde_json::from_str::<Value>(raw) else { return };
        let (c, v) = (m["c"].as_str().unwrap_or(""), &m["v"]);
        let text = v.as_str().unwrap_or("");
        let num = v.as_u64().unwrap_or(0);
        // Most choices close the panel they were made in.
        if from_pop && !["ready", "size", "blur", "unpop", "cold", "q", "find", "findnext", "findprev", "site", "pop", "min"].contains(&c) {
            if self.popped == Some("save") && c != "savepw" && c != "neverpw" {
                self.offer = None;
            }
            self.hide_pop(false);
        }
        match c {
            "ready" => self.dirty = true,
            "size" => {
                self.pop_h = v.as_f64().unwrap_or(60.0) - 2.0 * self.pad;
                self.layout();
            }
            "blur" | "press" if self.popped != Some("save") => self.hide_pop(false),
            "savepw" => {
                if let (Some((url, user, pass)), Ok(v)) = (self.offer.take(), self.vault.as_mut()) {
                    v.put_login(&url, &user, &pass);
                    v.save();
                }
                self.dirty = true;
            }
            "neverpw" => {
                if let (Some((url, ..)), Ok(v)) = (self.offer.take(), self.vault.as_mut()) {
                    v.never.push(host_of(&url));
                    v.save();
                }
            }
            "nopw" => {
                self.offer = None;
                self.hide_pop(true);
            }
            "fillpw" => {
                let n = self.vault.as_ref().map_or(0, |v| v.logins_for(&self.tab().url).len());
                if num > 0 || n == 1 {
                    self.fill_login(if num > 0 { Some(num) } else { None });
                } else if n > 1 {
                    self.show_pop("logins");
                }
            }
            "pin" => {
                let id = if num > 0 { num } else { self.cur };
                if let Some(i) = self.tabs.iter().position(|t| t.id == id) {
                    let mut t = self.tabs.remove(i);
                    t.pinned = !t.pinned;
                    // Pinned tabs sit together at the top.
                    let at = self.tabs.iter().take_while(|t| t.pinned).count();
                    self.tabs.insert(at, t);
                    self.save_session();
                    self.refresh();
                }
            }
            "mute" => {
                let id = if num > 0 { num } else { self.cur };
                if let Some(t) = self.by_id(id) {
                    t.muted = !t.muted;
                    let m = t.muted;
                    if let Some(v) = &t.view {
                        v.mute(m);
                    }
                    self.dirty = true;
                }
            }
            "dup" => {
                let t = self.tab();
                if t.page.is_none() {
                    let url = t.url.clone();
                    self.open(&url, false);
                }
            }
            "fillcard" => {
                if num > 0 {
                    self.fill_card(num);
                } else {
                    self.show_pop("cards");
                }
            }
            "reveal" => {
                if let Some(p) = self.vault.as_ref().ok().and_then(|v| v.secret(num)) {
                    self.ui.eval(&format!("revealed({num},{})", json!(p)));
                }
            }
            "copypw" => {
                if let Some(p) = self.vault.as_ref().ok().and_then(|v| v.secret(num)) {
                    plat::copy(&p);
                    self.note = "Password copied.".into();
                    self.dirty = true;
                }
            }
            "delpw" => {
                if let Ok(v) = self.vault.as_mut() {
                    v.remove(num);
                }
                self.dirty = true;
            }
            "unnever" => {
                if let Ok(v) = self.vault.as_mut() {
                    v.never.retain(|h| h != text);
                    v.save();
                }
                self.dirty = true;
            }
            "addcard" => {
                self.note = match self.vault.as_mut().map_err(|e| e.as_str()).and_then(|vt| vt.put_card(v)) {
                    Ok(()) => "Card saved.".into(),
                    Err(e) => e.into(),
                };
                self.dirty = true;
            }
            "csv" => {
                if let Some(path) = plat::pick_file("Choose the passwords file you exported", "*.csv") {
                    let text = std::fs::read_to_string(&path).unwrap_or_default();
                    self.note = match self.vault.as_mut().map_err(|e| e.clone()).and_then(|v| v.import_csv(&text)) {
                        Ok(n) => format!("{n} passwords imported. You can delete the CSV file now, it is not encrypted."),
                        Err(e) => e,
                    };
                    self.dirty = true;
                }
            }
            "sources" => {
                self.sources = import::listed();
                self.dirty = true;
            }
            "import" => {
                if let Some(src) = import::sources().into_iter().find(|s| s.id == text) {
                    self.note = format!("Reading {}…", src.name);
                    self.dirty = true;
                    let proxy = self.proxy.clone();
                    std::thread::spawn(move || {
                        let f = import::read(&src);
                        let _ = proxy.send_event(Ev::Imported(src.name.clone(), f));
                    });
                }
            }
            "cold" if self.popped == Some("win") => self.hide_pop(false),
            "unpop" => self.hide_pop(true),
            "pop" => {
                if let Some(k) = ["find", "menu", "shield", "dl"].into_iter().find(|k| *k == text) {
                    if k == "dl" {
                        self.dl_dot = false;
                    }
                    self.toggle_pop(k);
                }
            }
            "q" => {
                let hits = if self.private { vec![] } else { self.store.suggest(text) };
                let js = format!("found({})", json!(hits));
                if from_pop { self.pop.eval(&js) } else { self.ui.eval(&js) }
            }
            "find" => self.with_view(|w| w.find(text, 0)),
            "findnext" => self.with_view(|w| w.find("", 1)),
            "findprev" => self.with_view(|w| w.find("", -1)),
            "go" => self.go(text),
            "new" => self.add("new"),
            "page" => self.page(text),
            "section" => {
                self.note.clear();
                if text == "import" {
                    self.sources = import::listed();
                }
                self.page("settings");
                self.ui.eval(&format!("section({})", json!(text)));
            }
            "pick" => self.pick(num),
            "wheel" => self.step(if v.as_i64() == Some(-1) { -1 } else { 1 }),
            "move" => self.move_tab(v[0].as_u64().unwrap_or(0), v[1].as_u64().unwrap_or(0) as usize),
            "tear" => {
                let at = v[1].as_f64().zip(v[2].as_f64()).map(|(x, y)| (x as i64, y as i64));
                self.tear(v[0].as_u64().unwrap_or(0), at);
            }
            "close" => self.close(num),
            "back" => self.back(),
            "fwd" => self.fwd(),
            "reload" => self.reload(),
            "star" => self.star(),
            "unmark" => {
                self.store.marks.retain(|b| b["url"] != text);
                self.store.save("bookmarks.json", &json!(self.store.marks));
                self.dirty = true;
            }
            "unhist" => {
                self.store.hist.retain(|h| h["t"] != num);
                self.store.save_hist();
                self.dirty = true;
            }
            "clearhist" => {
                self.store.hist.clear();
                self.store.save_hist();
                self.dirty = true;
            }
            "undl" => {
                self.store.dls.retain(|d| d["id"] != num);
                self.store.save_dls();
                self.dirty = true;
            }
            "opendl" => {
                if let Some(d) = self.store.dls.iter().find(|d| d["id"] == num && d["state"] == "done") {
                    plat::show_file(&PathBuf::from(d["path"].as_str().unwrap_or("")));
                }
            }
            "folder" => plat::open_path(&plat::downloads()),
            "site" => {
                let host = host_of(&self.tab().url);
                if !self.store.on("block") {
                    self.store.change("block", &json!(true));
                    if !self.store.site_on(&host) {
                        self.store.toggle_site(&host);
                    }
                } else if !host.is_empty() {
                    self.store.toggle_site(&host);
                }
                self.sync_rules();
                self.tab_mut().blocked.clear();
                self.with_view(|w| w.reload());
                self.dirty = true;
            }
            "wide" => {
                let on = !self.store.on("wide");
                self.store.change("wide", &json!(on));
                self.refresh();
            }
            "set" => self.setting(v[0].as_str().unwrap_or(""), &v[1]),
            "priv" => {
                if let Ok(exe) = std::env::current_exe() {
                    let _ = std::process::Command::new(exe).arg("--private").spawn();
                }
            }
            "reader" => self.reader(),
            "print" => self.with_view(|w| w.print()),
            "lists" => {
                self.lists = "Updating…".into();
                self.dirty = true;
                self.update_lists(true);
            }
            "wipe" => {
                self.wipe();
                self.dirty = true;
            }
            "default" => plat::make_default(),
            "min" => self.window.set_minimized(true),
            "max" => self.window.set_maximized(!self.window.is_maximized()),
            "full" => self.set_full(!self.full()),
            "quit" => self.quit = true,
            "drag" => {
                let _ = self.window.drag_window();
            }
            "edge" => {
                use ResizeDirection::*;
                let d = match text { "n" => North, "s" => South, "w" => West, "e" => East, "nw" => NorthWest, "ne" => NorthEast, "sw" => SouthWest, _ => SouthEast };
                let _ = self.window.drag_resize_window(d);
            }
            _ => {}
        }
    }

    fn setting(&mut self, key: &str, v: &Value) {
        if !self.store.change(key, v) {
            return;
        }
        match key {
            "block" => {
                self.sync_rules();
                self.with_view(|w| w.reload());
            }
            "level" => self.update_lists(false),
            "cookies" => self.host.cookies(self.store.on("cookies")),
            "https" | "cleanurl" => store::set_privacy(self.store.on("cleanurl"), self.store.on("https")),
            "theme" | "webdark" => self.web_dark(),
            "frame" => {
                self.window.set_decorations(!self.own_frame());
                self.refresh();
            }
            _ => {}
        }
        self.dirty = true;
    }

    /// Websites go dark with Surf's dark theme, unless that is switched off.
    fn web_dark(&self) {
        let on = self.store.set["theme"].as_str() == Some("dark") && self.store.on("webdark");
        store::DARK.store(on, std::sync::atomic::Ordering::Relaxed);
        self.host.dark(on);
        for t in &self.tabs {
            if let Some(v) = &t.view {
                v.dark(on);
            }
        }
    }

    fn fill_login(&mut self, id: Option<u64>) {
        let url = self.tab().url.clone();
        let Ok(v) = self.vault.as_mut() else { return };
        let list = v.logins_for(&url);
        let Some(l) = (match id { Some(id) => list.into_iter().find(|l| l["id"] == id), None => list.into_iter().next() }) else { return };
        let (lid, js) = (l["id"].as_u64().unwrap_or(0), vault::fill_script(Some((l["user"].as_str().unwrap_or(""), l["pass"].as_str().unwrap_or(""))), None));
        v.used(lid);
        self.with_view(|w| w.fill(&js));
    }

    fn fill_card(&mut self, id: u64) {
        let Some(js) = self.vault.as_ref().ok().and_then(|v| v.card(id)).map(|c| vault::fill_script(None, Some(c))) else { return };
        self.with_view(|w| w.fill(&js));
    }

    fn star(&mut self) {
        let t = self.tab();
        if t.page.is_none() && !self.private {
            let (u, n) = (t.url.clone(), t.name());
            self.store.toggle_mark(&u, &n);
            self.dirty = true;
        }
    }

    fn reader(&mut self) {
        let id = self.cur;
        if self.tab_mut().reader.take().is_some() {
            self.refresh();
            return;
        }
        let proxy = self.proxy.clone();
        self.with_view(|w| {
            w.eval_then(READER, move |r| {
                let _ = proxy.send_event(Ev::Reader(id, r));
            });
        });
    }

    fn key(&mut self, k: &str) {
        match k {
            "new" => self.add("new"),
            "close" => self.close(self.cur),
            "reopen" => {
                if let Some(u) = self.closed.pop() {
                    self.open(&u, false);
                }
            }
            "reload" => self.reload(),
            "address" => {
                if self.store.on("wide") && !self.video {
                    self.ui.focus();
                    self.ui.eval("focusAddress()");
                } else if self.popped != Some("find") {
                    self.show_pop("find");
                }
            }
            "find" if self.tab().site_visible() => self.show_pop("text"),
            "next" => self.step(1),
            "prev" => self.step(-1),
            "back" => self.back(),
            "fwd" => self.fwd(),
            "full" => self.set_full(!self.full()),
            "in" => self.zoom(|z| z * 1.1),
            "out" => self.zoom(|z| z / 1.1),
            "one" => self.zoom(|_| 1.0),
            "star" => self.star(),
            "print" => self.command(r#"{"c":"print"}"#, false),
            "private" => self.command(r#"{"c":"priv"}"#, false),
            "history" => self.page("history"),
            "downloads" => self.page("downloads"),
            "quit" => self.quit = true,
            _ => {}
        }
    }

    fn event(&mut self, ev: Ev) {
        match ev {
            Ev::Ui(m) => self.command(&m, false),
            Ev::Pop(m) => self.command(&m, true),
            Ev::Nav { id, url, loading, back, fwd } => {
                let cur = self.cur;
                let Some(t) = self.by_id(id) else { return };
                if loading && !t.loading {
                    t.blocked.clear();
                }
                let moved = !url.is_empty() && url != "about:blank" && t.url != url;
                if moved {
                    if host_of(&t.url) != host_of(&url) {
                        t.icon = None;
                    }
                    t.url = url;
                }
                if loading && t.error.take().is_some() | t.reader.take().is_some() && id == cur {
                    self.layout();
                }
                let t = self.by_id(id).unwrap();
                (t.loading, t.back, t.fwd) = (loading, back, fwd);
                self.dirty = true;
                if moved {
                    self.save_session();
                }
            }
            Ev::Audio(id, on) => {
                if let Some(t) = self.by_id(id) {
                    t.audio = on;
                    self.dirty = true;
                }
            }
            Ev::Crashed(id) => {
                let Some(t) = self.by_id(id) else { return };
                // Bring it back once by itself; if it dies again straight away, say so.
                if t.crashed.is_some_and(|at| at.elapsed() < Duration::from_secs(20)) {
                    (t.error, t.loading) = (Some("The page stopped working. It may need more memory than is free.".into()), false);
                } else {
                    t.crashed = Some(Instant::now());
                    let url = t.url.clone();
                    self.load(id, &url);
                }
                self.refresh();
            }
            Ev::Menu(cmd) => match cmd.split_once(':') {
                Some(("k", k)) => self.key(k),
                Some((c, v)) => self.command(&json!({"c": c, "v": v}).to_string(), false),
                None => self.command(&json!({"c": cmd}).to_string(), false),
            },
            Ev::Redirect(id, url) => {
                self.load(id, &url);
                self.refresh();
            }
            Ev::Icon(id, icon) => {
                if let Some(t) = self.by_id(id) {
                    t.icon = Some(icon);
                    self.dirty = true;
                }
            }
            Ev::Title(id, title) => {
                let Some(t) = self.by_id(id) else { return };
                if title.is_empty() || t.title == title {
                    return;
                }
                t.title = title;
                let (url, name, ready) = (t.url.clone(), t.name(), !t.loading);
                if ready && self.store.hist.first().is_some_and(|h| h["url"] == url.as_str()) {
                    self.store.visit(&url, &name);
                }
                self.dirty = true;
            }
            Ev::Done(id) => {
                let Some(t) = self.by_id(id) else { return };
                if t.error.is_none() {
                    store::upgrade_worked(&t.url.clone());
                    let (url, name) = (t.url.clone(), t.name());
                    self.store.visit(&url, &name);
                    // Fill a saved sign-in right away, but only over a secure connection.
                    let safe = url.starts_with("https://") || ["localhost", "127.0.0.1"].contains(&host_of(&url).as_str());
                    if safe && id == self.cur && self.store.on("fill") && self.vault.as_ref().is_ok_and(|v| !v.logins_for(&url).is_empty()) {
                        self.fill_login(None);
                    }
                    // The title is known now, for a tab that comes back asleep next time.
                    self.save_session();
                }
                self.dirty = true;
            }
            Ev::Blocked { id, host } => {
                let Some(t) = self.by_id(id) else { return };
                if t.blocked.len() < 999 {
                    t.blocked.push(host);
                    self.store.add_blocked(1);
                    self.unsaved_count = true;
                    self.soon = true;
                }
            }
            Ev::Failed(id, why) => {
                let url = self.by_id(id).map(|t| t.url.clone()).unwrap_or_default();
                if let Some(plain) = store::upgrade_failed(&url) {
                    self.load(id, &plain);
                    self.refresh();
                    return;
                }
                if let Some(t) = self.by_id(id) {
                    (t.error, t.loading) = (Some(why), false);
                    self.refresh();
                }
            }
            Ev::Open { url, background } => self.open(&url, background),
            #[cfg(target_os = "linux")]
            Ev::Adopt(id) => {
                if let Some(view) = self.host.adopted(id) {
                    let mut t = Tab::new("new");
                    (t.id, t.page, t.loading, t.view) = (id, None, true, Some(view));
                    t.url = t.view.as_ref().map(|v| v.url()).unwrap_or_default();
                    let at = self.tabs.iter().position(|t| t.id == self.cur).map_or(self.tabs.len(), |i| i + 1);
                    self.tabs.insert(at, t);
                    self.cur = id;
                    self.host.raise(&self.pop);
                    self.refresh();
                    self.focus();
                }
            }
            Ev::Login { id, url, user, pass } => {
                let Ok(v) = self.vault.as_ref() else { return };
                let host = host_of(&url);
                if pass.len() > 1000 || user.len() > 500 || v.never.contains(&host) || v.knows(&url, &user, &pass) || self.private {
                    return;
                }
                self.offer = Some((url, user, pass));
                if id == self.cur {
                    self.show_pop("save");
                }
            }
            Ev::Imported(name, f) => {
                let (nb, nh) = (f.bookmarks.len(), f.history.len());
                for (u, t) in f.bookmarks {
                    if !self.store.marked(&u) {
                        self.store.marks.push(json!({"url": u, "title": t}));
                    }
                }
                self.store.save("bookmarks.json", &json!(self.store.marks));
                let mut seen: HashSet<String> = self.store.hist.iter().filter_map(|h| h["url"].as_str().map(String::from)).collect();
                for (u, t, at) in f.history {
                    if seen.insert(u.clone()) {
                        self.store.hist.push(json!({"url": u, "title": t, "t": at}));
                    }
                }
                self.store.hist.sort_by_key(|h| std::cmp::Reverse(h["t"].as_u64().unwrap_or(0)));
                self.store.hist.truncate(5000);
                self.store.save_hist();
                let np = self.vault.as_mut().map_or(0, |v| v.import_logins(f.logins));
                let mut note = format!("From {name}: {nb} bookmarks, {nh} history entries, {np} new passwords.");
                if f.locked > 0 {
                    note += &format!(" {} passwords stay locked in {name}. Export them there as a CSV file and use Import passwords from a file.", if name.starts_with("Firefox") || name.starts_with("LibreWolf") { "Its".to_string() } else { f.locked.to_string() });
                }
                self.note = note;
                self.dirty = true;
            }
            Ev::Key(k) => self.key(k),
            Ev::Pick(n) => {
                let i = if n == 9 { self.tabs.len() - 1 } else { n - 1 };
                if let Some(id) = self.tabs.get(i).map(|t| t.id) {
                    self.pick(id);
                }
            }
            Ev::Hot(on) => {
                if on && self.full() && !self.video && self.popped.is_none() {
                    self.show_pop("win");
                } else if !on && self.popped == Some("win") {
                    self.hide_pop(false);
                }
            }
            Ev::Press => {
                if !matches!(self.popped, Some("win" | "text")) {
                    self.hide_pop(false);
                }
            }
            Ev::Video(on) => {
                self.video = on;
                self.refresh();
            }
            Ev::Download { id, name, path, size, pct, state } => {
                let d = json!({"id": id, "name": name, "path": path, "size": size, "pct": pct, "state": state});
                match self.store.dls.iter_mut().find(|x| x["id"] == id) {
                    Some(x) => *x = d,
                    None if state == "busy" => {
                        self.store.dls.insert(0, d);
                        self.dl_dot = self.tab().page.as_deref() != Some("downloads");
                    }
                    None => return, // removed from the list while it was running
                }
                if state != "busy" || pct == 0 {
                    self.store.save_dls();
                }
                self.dirty = true;
            }
            Ev::Reader(id, raw) => {
                if let (Some(t), Ok(v)) = (self.by_id(id), serde_json::from_str::<Value>(&raw)) {
                    let parts: Vec<Value> = v["parts"].as_array().cloned().unwrap_or_default().into_iter().filter(|p| p[0].is_string() && p[1].is_string()).collect();
                    t.reader = Some(json!({"title": v["title"].as_str().unwrap_or(""), "parts": parts}));
                    self.refresh();
                    self.focus();
                }
            }
            Ev::News(shield::News::Ready { note, lists }) => {
                self.lists = note;
                self.host.lists(lists, &self.store.dir);
                self.dirty = true;
            }
            Ev::News(shield::News::Failed) => {
                self.lists = "Could not reach the list servers. The lists you have stay in use.".into();
                self.dirty = true;
            }
            Ev::Remote(urls) => {
                if urls.is_empty() {
                    self.add("new");
                }
                for u in urls {
                    let u = store::resolve(&u, "");
                    self.open(&u, false);
                }
                self.window.set_minimized(false);
                self.window.set_focus();
            }
        }
    }
}

/// The shortcuts people know from other browsers. `key` is a lower-case key name.
pub fn keys(ctrl: bool, shift: bool, alt: bool, key: &str) -> Option<Ev> {
    let k = match (ctrl, shift, alt, key) {
        (true, false, false, "t") => "new",
        (true, false, false, "w" | "f4") => "close",
        (true, true, false, "t") => "reopen",
        (true, _, false, "r") | (false, false, false, "f5") => "reload",
        (true, false, false, "l") | (false, false, true, "d") | (false, false, false, "f6") => "address",
        (true, false, false, "f") => "find",
        (true, false, false, "tab" | "page_down" | "next") => "next",
        (true, true, false, "tab" | "iso_left_tab") | (true, false, false, "page_up" | "prior") => "prev",
        (false, false, true, "left") => "back",
        (false, false, true, "right") => "fwd",
        (false, false, false, "f11") => "full",
        (true, _, false, "plus" | "equal" | "kp_add") => "in",
        (true, _, false, "minus" | "kp_subtract") => "out",
        (true, false, false, "0" | "kp_0") => "one",
        (true, false, false, "d") => "star",
        (true, false, false, "p") => "print",
        (true, true, false, "n" | "p") => "private",
        (true, false, false, "h") => "history",
        (true, false, false, "j") => "downloads",
        (true, false, false, "q") => "quit",
        (true, false, false, d) if d.len() == 1 && ("1"..="9").contains(&d) => return Some(Ev::Pick(d.parse().ok()?)),
        _ => return None,
    };
    Some(Ev::Key(k))
}

/// One of the two views Surf draws itself.
fn own_html(pop: bool) -> String {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let css = include_str!("../ui/style.css")
        .replace("%FONT%", &STANDARD.encode(include_bytes!("../ui/dm-sans.woff2")))
        .replace("%FONTX%", &STANDARD.encode(include_bytes!("../ui/dm-sans-ext.woff2")));
    include_str!("../ui/index.html")
        .replace("%CSS%", &css)
        .replace("%POP%", if pop { "true" } else { "false" })
        .replace("%WIN%", if cfg!(windows) { "true" } else { "false" })
        .replace("%JS%", include_str!("../ui/app.js"))
}

fn main() {
    let (mut private, mut extra, mut at) = (false, false, None);
    let mut urls = vec![];
    for a in std::env::args().skip(1) {
        match a.as_str() {
            "--private" => private = true,
            "--window" => extra = true,
            _ if a.starts_with("--at=") => {
                at = a[5..].split_once(',').and_then(|(x, y)| Some((x.parse::<i32>().ok()?, y.parse::<i32>().ok()?)));
            }
            "--version" => return println!("Surf {}", env!("CARGO_PKG_VERSION")),
            "--help" => return println!("Usage: db-surf [--private] [address ...]"),
            _ if a.starts_with('-') => {}
            _ => urls.push(a),
        }
    }
    // The main window takes in what later starts hand over; extra windows stay out of that.
    let main_window = !private && !extra;
    if main_window && instance::hand_over(&store::data_dir(), &urls) {
        return;
    }
    let store = Store::open(private);
    let own_frame = store.set["frame"] == "surf";
    if own_frame {
        plat::without_nocsd();
    }
    plat::before(store.on("hwvideo"));
    let web_dir = store.dir.join("web");
    if main_window && (store.on("clear") || store.dir.join("wipe").exists()) {
        let _ = std::fs::remove_dir_all(&web_dir);
        let _ = std::fs::remove_file(store.dir.join("wipe"));
    }

    let event_loop = EventLoopBuilder::<Ev>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let window = plat::window(WindowBuilder::new().with_title("Surf").with_decorations(!own_frame).with_visible(false).with_inner_size(LogicalSize::new(1280.0, 820.0)).with_min_inner_size(LogicalSize::new(520.0, 420.0)).with_window_icon(plat::icon()))
        .build(&event_loop)
        .expect("Surf could not open a window");
    if let Some((x, y)) = at {
        // Centred on the spot where the tab was dropped (desktops that allow it).
        window.set_outer_position(tao::dpi::PhysicalPosition::new(x - 300, y - 40));
    }
    if main_window {
        instance::listen(&store.dir, proxy.clone());
    }

    let shared: shield::Shared = Arc::new(RwLock::new(None));
    let host = Host::new(&window, &web_dir, private, proxy.clone(), shared.clone());
    let made = host.own(&own_html(false), false).and_then(|ui| host.own(&own_html(true), true).map(|pop| (ui, pop)));
    let (ui, pop) = match made {
        Ok(v) => v,
        Err(e) => return plat::fatal(&format!("Surf could not start its web engine.\n\n{e}")),
    };
    host.cookies(store.on("cookies"));
    // Shown only now: KDE decides on its own frame when a window first appears.
    if own_frame {
        plat::undecorate(&window);
    }
    window.set_visible(true);
    #[cfg(target_os = "linux")]
    {
        use tao::platform::unix::WindowExtUnix;
        appmenu::start(window.gtk_window(), proxy.clone());
    }
    let mut app = App {
        window, host, ui, pop, proxy, private, extra, tabs: vec![], cur: 0, closed: vec![], popped: None, pop_h: 60.0, pad: plat::pad(), pop_gone: None, dl_dot: false, video: false,
        lists: "Reading the lists…".into(), shared, vault: vault::Vault::open(&store.dir, private), offer: None, note: String::new(), sources: Value::Null, dirty: true, soon: false, unsaved_count: false, quit: false, store,
    };
    app.sync_rules();
    store::set_privacy(app.store.on("cleanurl"), app.store.on("https"));
    app.web_dark();
    app.update_lists(false);

    let last = app.store.session();
    let pinned: Vec<&str> = last["pinned"].as_array().into_iter().flatten().filter_map(|u| u.as_str()).collect();
    let all = main_window && app.store.set["start"] == "last";
    if main_window {
        // Pinned tabs always come back; the rest only when Surf is set to reopen them. They
        // come back asleep, so only the tab on screen loads at the start.
        let mut rest = pinned.clone();
        let titles = last["titles"].as_array().cloned().unwrap_or_default();
        for (n, u) in last["urls"].as_array().into_iter().flatten().enumerate() {
            let Some(u) = u.as_str() else { continue };
            let pin = rest.iter().position(|p| *p == u).map(|i| rest.remove(i)).is_some();
            if pin || all {
                app.restore(u, titles.get(n).and_then(|t| t.as_str()).unwrap_or(""), pin);
            }
        }
        if all {
            if let Some(id) = last["at"].as_u64().and_then(|i| app.tabs.get(i as usize)).map(|t| t.id) {
                app.cur = id;
            }
        }
        if !app.tabs.is_empty() {
            app.refresh();
        }
        app.save_session();
    }
    for u in &urls {
        let u = store::resolve(u, app.store.set["engine"].as_str().unwrap_or(""));
        app.open(&u, false);
    }
    if app.tabs.is_empty() {
        app.add("new");
    }

    let mut saved = Instant::now();
    let mut drawn = Instant::now();
    let mut napped = Instant::now();
    event_loop.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(ev) => app.event(ev),
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => app.quit = true,
            Event::WindowEvent { event: WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. }, .. } => app.refresh(),
            _ => {}
        }
        if app.soon && !app.dirty {
            if drawn.elapsed() >= Duration::from_millis(250) {
                app.dirty = true;
            } else {
                *flow = ControlFlow::WaitUntil(drawn + Duration::from_millis(250));
            }
        }
        // Loading pages send a stream of small changes; they are drawn together.
        if app.dirty && drawn.elapsed() < FRAME && !app.quit {
            *flow = ControlFlow::WaitUntil(drawn + FRAME);
        } else if app.dirty {
            (app.dirty, app.soon) = (false, false);
            drawn = Instant::now();
            app.draw();
        }
        if napped.elapsed() > Duration::from_secs(60) {
            napped = Instant::now();
            app.nap();
        }
        if app.store.hist_dirty && (app.quit || app.store.hist_saved.elapsed() > Duration::from_secs(5)) {
            app.store.save_hist();
        }
        if app.unsaved_count && (app.quit || saved.elapsed() > Duration::from_secs(10)) {
            app.unsaved_count = false;
            saved = Instant::now();
            app.store.save("blocked.json", &app.store.count);
        }
        if app.quit {
            app.save_session();
            if app.store.hist_dirty {
                app.store.save_hist();
            }
            if main_window {
                instance::forget(&app.store.dir);
                if app.store.on("clear") {
                    app.store.hist.clear();
                    app.store.save_hist();
                    // The engine still holds its files; what can't go now goes at the next start.
                    let _ = std::fs::write(app.store.dir.join("wipe"), "");
                    app.tabs.clear();
                    let _ = std::fs::remove_dir_all(app.store.dir.join("web"));
                }
            }
            *flow = ControlFlow::Exit;
            return;
        }
        // Wake up for the sleeping tabs' check, and to write history that is waiting.
        let mut next = napped + Duration::from_secs(61);
        if app.store.hist_dirty {
            next = next.min(app.store.hist_saved + Duration::from_secs(5));
        }
        *flow = match *flow {
            ControlFlow::WaitUntil(t) if t < next => ControlFlow::WaitUntil(t),
            _ => ControlFlow::WaitUntil(next),
        };
        if let Some(again) = plat::tick(&app.window, &app.proxy, app.full()) {
            let at = Instant::now() + again;
            *flow = match *flow {
                ControlFlow::WaitUntil(t) if t < at => ControlFlow::WaitUntil(t),
                _ => ControlFlow::WaitUntil(at),
            };
        }
    });
}
