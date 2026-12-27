//! Surf's menus in the desktop's top bar (KDE's global menu).
//! The menu is served over D-Bus as com.canonical.dbusmenu, and the window tells
//! the desktop where to find it: on Wayland through KDE's appmenu protocol,
//! on X11 through two window properties.

use crate::{Ev, Proxy};
use dbus::arg::{PropMap, RefArg, Variant};
use dbus::blocking::Connection;
use dbus_crossroads::Crossroads;
use gtk::prelude::*;
use std::collections::HashMap;

const PATH: &str = "/MenuBar";

/// One entry: its text, the command it sends, and its keyboard shortcut.
struct Item {
    label: &'static str,
    cmd: &'static str,
    keys: &'static [&'static str],
    kids: Vec<Item>,
}

const fn it(label: &'static str, cmd: &'static str, keys: &'static [&'static str]) -> Item {
    Item { label, cmd, keys, kids: Vec::new() }
}
const SEP: Item = it("", "", &[]);

fn menu(label: &'static str, kids: Vec<Item>) -> Item {
    Item { label, cmd: "", keys: &[], kids }
}

/// The menus. A command starting with "k:" is a keyboard command, the rest are UI commands.
fn tree() -> Vec<Item> {
    vec![
        menu("_File", vec![
            it("New _tab", "k:new", &["Control", "t"]),
            it("New _private window", "k:private", &["Control", "Shift", "n"]),
            it("_Reopen closed tab", "k:reopen", &["Control", "Shift", "t"]),
            SEP,
            it("_Print…", "k:print", &["Control", "p"]),
            SEP,
            it("_Close tab", "k:close", &["Control", "w"]),
            it("_Quit", "k:quit", &["Control", "q"]),
        ]),
        menu("_Edit", vec![
            it("_Find in page…", "k:find", &["Control", "f"]),
            it("Go to _address", "k:address", &["Control", "l"]),
            SEP,
            it("Fill _password", "fillpw", &[]),
            it("Fill _card", "fillcard", &[]),
        ]),
        menu("_View", vec![
            it("_Reload", "k:reload", &["Control", "r"]),
            SEP,
            it("Zoom _in", "k:in", &["Control", "plus"]),
            it("Zoom _out", "k:out", &["Control", "minus"]),
            it("_Actual size", "k:one", &["Control", "0"]),
            SEP,
            it("Reader _view", "reader", &[]),
            it("_Widen or narrow the bar", "wide", &[]),
            it("_Full screen", "k:full", &["F11"]),
        ]),
        menu("Hi_story", vec![
            it("_Back", "k:back", &["Alt", "Left"]),
            it("_Forward", "k:fwd", &["Alt", "Right"]),
            SEP,
            it("Show _history", "k:history", &["Control", "h"]),
        ]),
        menu("_Bookmarks", vec![it("_Bookmark this page", "k:star", &["Control", "d"]), it("Show _bookmarks", "page:bookmarks", &[])]),
        menu("_Tabs", vec![
            it("_Next tab", "k:next", &["Control", "Tab"]),
            it("_Previous tab", "k:prev", &["Control", "Shift", "Tab"]),
            SEP,
            it("Pin or _unpin tab", "pin", &[]),
            it("_Mute or unmute tab", "mute", &[]),
            it("_Duplicate tab", "dup", &[]),
        ]),
        menu("T_ools", vec![
            it("_Shields for this site", "pop:shield", &[]),
            it("_Downloads", "k:downloads", &["Control", "j"]),
            it("_Passwords", "section:passwords", &[]),
            it("Payment _cards", "section:cards", &[]),
            it("_Import from another browser", "section:import", &[]),
            SEP,
            it("S_ettings", "section:look", &[]),
        ]),
        menu("_Help", vec![it("_About Surf", "section:about", &[])]),
    ]
}

/// Numbers every entry: id 0 is the root, then depth first.
fn flatten<'a>(items: &'a [Item], out: &mut Vec<(i32, i32, &'a Item)>, parent: i32) {
    for i in items {
        let id = out.len() as i32 + 1;
        out.push((id, parent, i));
        flatten(&i.kids, out, id);
    }
}

fn v<T: RefArg + 'static>(x: T) -> Variant<Box<dyn RefArg>> {
    Variant(Box::new(x))
}

fn props(i: &Item) -> PropMap {
    let mut m = PropMap::new();
    if i.label.is_empty() {
        m.insert("type".into(), v("separator".to_string()));
        return m;
    }
    m.insert("label".into(), v(i.label.to_string()));
    m.insert("enabled".into(), v(true));
    m.insert("visible".into(), v(true));
    if !i.kids.is_empty() {
        m.insert("children-display".into(), v("submenu".to_string()));
    }
    if !i.keys.is_empty() {
        m.insert("shortcut".into(), v(vec![i.keys.iter().map(|k| k.to_string()).collect::<Vec<_>>()]));
    }
    m
}

type Layout = (i32, PropMap, Vec<Variant<Box<dyn RefArg>>>);

fn layout(all: &[(i32, i32, &Item)], id: i32, depth: i32) -> Layout {
    let p = if id == 0 {
        let mut m = PropMap::new();
        m.insert("children-display".into(), v("submenu".to_string()));
        m
    } else {
        all.iter().find(|e| e.0 == id).map(|e| props(e.2)).unwrap_or_default()
    };
    let kids = if depth == 0 {
        vec![]
    } else {
        all.iter().filter(|e| e.1 == id).map(|e| v(layout(all, e.0, depth - 1))).collect()
    };
    (id, p, kids)
}

/// Serves the menu and points the window at it.
pub fn start(window: &gtk::ApplicationWindow, proxy: Proxy) {
    let conn = match Connection::new_session() {
        Ok(c) => c,
        Err(e) => return eprintln!("surf: no session bus for the top bar menu: {e}"),
    };
    let name = conn.unique_name().to_string();
    std::thread::spawn(move || serve(conn, proxy));
    let w = window.clone();
    let announce = move || {
        if let Some(gw) = w.window() {
            announce(&gw, &name);
        }
    };
    if window.is_realized() {
        announce();
    }
    window.connect_map(move |_| announce());
}

fn serve(conn: Connection, proxy: Proxy) {
    let items: &'static [Item] = Box::leak(tree().into_boxed_slice());
    let mut flat = Vec::new();
    flatten(items, &mut flat, 0);
    let flat: &'static [(i32, i32, &'static Item)] = Box::leak(flat.into_boxed_slice());
    let mut cr = Crossroads::new();
    let iface = cr.register("com.canonical.dbusmenu", move |b| {
        b.property("Version").get(|_, _| Ok(3u32));
        b.property("TextDirection").get(|_, _| Ok("ltr".to_string()));
        b.property("Status").get(|_, _| Ok("normal".to_string()));
        b.property("IconThemePath").get(|_, _| Ok(Vec::<String>::new()));
        b.signal::<(u32, i32), _>("LayoutUpdated", ("revision", "parent"));
        b.method("GetLayout", ("parentId", "recursionDepth", "propertyNames"), ("revision", "layout"), move |_, _, (parent, depth, _names): (i32, i32, Vec<String>)| {
            Ok((1u32, layout(flat, parent, if depth < 0 { 99 } else { depth })))
        });
        b.method("GetGroupProperties", ("ids", "propertyNames"), ("properties",), move |_, _, (ids, _names): (Vec<i32>, Vec<String>)| {
            let list: Vec<(i32, PropMap)> = flat.iter().filter(|e| ids.is_empty() || ids.contains(&e.0)).map(|e| (e.0, props(e.2))).collect();
            Ok((list,))
        });
        b.method("GetProperty", ("id", "name"), ("value",), move |_, _, (id, name): (i32, String)| {
            let mut p = flat.iter().find(|e| e.0 == id).map(|e| props(e.2)).unwrap_or_default();
            Ok((p.remove(&name).unwrap_or_else(|| v(String::new())),))
        });
        let px = proxy.clone();
        b.method("Event", ("id", "eventId", "data", "timestamp"), (), move |_, _, (id, event, _d, _t): (i32, String, Variant<Box<dyn RefArg>>, u32)| {
            if event == "clicked" {
                if let Some(e) = flat.iter().find(|e| e.0 == id).filter(|e| !e.2.cmd.is_empty()) {
                    let _ = px.send_event(Ev::Menu(e.2.cmd.to_string()));
                }
            }
            Ok(())
        });
        let px = proxy.clone();
        b.method("EventGroup", ("events",), ("idErrors",), move |_, _, (events,): (Vec<(i32, String, Variant<Box<dyn RefArg>>, u32)>,)| {
            for (id, event, ..) in events {
                if event == "clicked" {
                    if let Some(e) = flat.iter().find(|e| e.0 == id).filter(|e| !e.2.cmd.is_empty()) {
                        let _ = px.send_event(Ev::Menu(e.2.cmd.to_string()));
                    }
                }
            }
            Ok((Vec::<i32>::new(),))
        });
        b.method("AboutToShow", ("id",), ("needUpdate",), |_, _, (_id,): (i32,)| Ok((false,)));
        b.method("AboutToShowGroup", ("ids",), ("updatesNeeded", "idErrors"), |_, _, (_ids,): (Vec<i32>,)| Ok((Vec::<i32>::new(), Vec::<i32>::new())));
    });
    cr.insert(PATH, &[iface], ());
    if let Err(e) = cr.serve(&conn) {
        eprintln!("surf: the top bar menu stopped: {e}");
    }
}

fn announce(gw: &gtk::gdk::Window, name: &str) {
    let display = gw.display();
    let kind = display.type_().name();
    if kind.contains("Wayland") {
        if let Err(e) = wayland(gw, name) {
            eprintln!("surf: couldn't hand the menu to the top bar: {e}");
        }
    } else if kind.contains("X11") {
        x11(gw, name);
    }
}

fn x11(gw: &gtk::gdk::Window, name: &str) {
    use gtk::glib::translate::ToGlibPtr;
    for (prop, value) in [("_KDE_NET_WM_APPMENU_SERVICE_NAME", name), ("_KDE_NET_WM_APPMENU_OBJECT_PATH", PATH)] {
        let atom = gtk::gdk::Atom::intern(prop);
        let kind = gtk::gdk::Atom::intern("STRING");
        // SAFETY: the window is alive and the data outlives the call.
        unsafe {
            gdk_sys::gdk_property_change(gw.to_glib_none().0, atom.to_glib_none().0, kind.to_glib_none().0, 8, gdk_sys::GDK_PROP_MODE_REPLACE, value.as_ptr(), value.len() as i32);
        }
    }
}

struct State;
impl wayland_client::Dispatch<wayland_client::protocol::wl_registry::WlRegistry, wayland_client::globals::GlobalListContents> for State {
    fn event(_: &mut Self, _: &wayland_client::protocol::wl_registry::WlRegistry, _: wayland_client::protocol::wl_registry::Event, _: &wayland_client::globals::GlobalListContents, _: &wayland_client::Connection, _: &wayland_client::QueueHandle<Self>) {}
}
use wayland_protocols_plasma::appmenu::client::{org_kde_kwin_appmenu::OrgKdeKwinAppmenu, org_kde_kwin_appmenu_manager::OrgKdeKwinAppmenuManager};
wayland_client::delegate_noop!(State: ignore OrgKdeKwinAppmenuManager);
wayland_client::delegate_noop!(State: ignore OrgKdeKwinAppmenu);

// Menus already handed over, so a window shown again doesn't announce twice.
thread_local!(static DONE: std::cell::RefCell<HashMap<usize, OrgKdeKwinAppmenu>> = std::cell::RefCell::new(HashMap::new()));

fn wayland(gw: &gtk::gdk::Window, name: &str) -> Result<(), String> {
    use gtk::glib::translate::ToGlibPtr;
    use wayland_client::{Proxy as _, protocol::wl_surface::WlSurface};
    let gd = gw.display();
    let gdp: *mut gdk_sys::GdkDisplay = gd.to_glib_none().0;
    let display = gdp as *mut gdk_wayland_sys::GdkWaylandDisplay;
    let gwp: *mut gdk_sys::GdkWindow = gw.to_glib_none().0;
    let win = gwp as *mut gdk_wayland_sys::GdkWaylandWindow;
    // SAFETY: GDK said these are Wayland objects, and it keeps them alive with the window.
    let (wl_display, wl_surface) = unsafe { (gdk_wayland_sys::gdk_wayland_display_get_wl_display(display), gdk_wayland_sys::gdk_wayland_window_get_wl_surface(win)) };
    if wl_display.is_null() || wl_surface.is_null() {
        return Err("no Wayland surface yet".into());
    }
    let key = wl_surface as usize;
    if DONE.with(|d| d.borrow().contains_key(&key)) {
        return Ok(());
    }
    // SAFETY: the display stays open for as long as GTK runs, which is longer than this connection is used.
    let backend = unsafe { wayland_backend::client::Backend::from_foreign_display(wl_display as *mut _) };
    let conn = wayland_client::Connection::from_backend(backend);
    let (globals, mut queue) = wayland_client::globals::registry_queue_init::<State>(&conn).map_err(|e| e.to_string())?;
    let qh = queue.handle();
    let manager: OrgKdeKwinAppmenuManager = globals.bind(&qh, 1..=2, ()).map_err(|_| "the desktop has no global menu (org_kde_kwin_appmenu)".to_string())?;
    // SAFETY: the pointer is GDK's live wl_surface for this window.
    let id = unsafe { wayland_backend::client::ObjectId::from_ptr(WlSurface::interface(), wl_surface as *mut _) }.map_err(|e| e.to_string())?;
    let surface = WlSurface::from_id(&conn, id).map_err(|e| e.to_string())?;
    let menu = manager.create(&surface, &qh, ());
    menu.set_address(name.to_string(), PATH.to_string());
    queue.roundtrip(&mut State).map_err(|e| e.to_string())?;
    DONE.with(|d| d.borrow_mut().insert(key, menu));
    // The connection and queue only wrap GDK's; keeping them costs nothing.
    std::mem::forget((queue, manager, conn));
    Ok(())
}
