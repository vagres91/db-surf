//! Everything Surf remembers, as small JSON files in the user's data folder.
//! A private window opens the same store but never writes to it.

use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

const HISTORY_MAX: usize = 5000;
const DOWNLOADS_MAX: usize = 100;

pub struct Store {
    pub dir: PathBuf,
    private: bool,
    pub set: Value,
    pub marks: Vec<Value>,
    pub hist: Vec<Value>, // newest first
    pub dls: Vec<Value>,  // newest first
    pub off: Vec<String>, // sites where the shield is off
    pub count: Value,     // {day, n}
    last_t: u64,
    /// Visits not written yet: history is written at most every few seconds, not per page.
    pub hist_dirty: bool,
    pub hist_saved: Instant,
    /// The newest entry read from the file, so that visits from another window are kept.
    seen_t: u64,
}

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

pub fn data_dir() -> PathBuf {
    std::env::var_os("SURF_DATA").map(PathBuf::from).unwrap_or_else(|| {
        dirs::data_local_dir().unwrap_or_else(std::env::temp_dir).join("db-surf")
    })
}

fn defaults() -> Value {
    json!({
        "theme": "dark", "webdark": true, "waves": true, "count": true, "start": "new", "block": true,
        "level": "standard", "cookies": true, "clear": false, "engine": "DuckDuckGo", "wide": false,
        "frame": "surf", "fill": true, "https": true, "cleanurl": true, "sleep": true, "hwvideo": false
    })
}

impl Store {
    pub fn open(private: bool) -> Self {
        let dir = data_dir();
        let _ = std::fs::create_dir_all(&dir);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
        }
        let read = |name: &str| -> Value {
            std::fs::read(dir.join(name)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null)
        };
        let list = |name: &str| read(name).as_array().cloned().unwrap_or_default();
        let mut set = defaults();
        if let Some(saved) = read("settings.json").as_object() {
            for (k, v) in saved {
                // Ignore anything unknown or of the wrong type, so a damaged file can't break Surf.
                if set.get(k).is_some_and(|d| std::mem::discriminant(d) == std::mem::discriminant(v)) {
                    set[k] = v.clone();
                }
            }
        }
        let mut s = Store {
            private,
            set,
            marks: list("bookmarks.json"),
            hist: list("history.json"),
            dls: list("downloads.json"),
            off: list("sites-off.json").iter().filter_map(|v| v.as_str().map(String::from)).collect(),
            count: read("blocked.json"),
            last_t: 0,
            hist_dirty: false,
            hist_saved: Instant::now(),
            seen_t: 0,
            dir,
        };
        s.seen_t = s.hist.iter().filter_map(|h| h["t"].as_u64()).max().unwrap_or(0);
        if private {
            s.marks.clear();
            s.hist.clear();
            s.dls.clear();
        }
        for d in s.dls.iter_mut().filter(|d| d["state"] == "busy") {
            d["state"] = json!("failed"); // Surf closed before it finished
        }
        s
    }

    /// Writes to a temporary file first, so a crash can't leave half a file behind.
    pub fn save(&self, name: &str, v: &Value) {
        if self.private {
            return;
        }
        let tmp = self.dir.join(format!("{name}.tmp"));
        if std::fs::write(&tmp, v.to_string()).and_then(|_| std::fs::rename(&tmp, self.dir.join(name))).is_err() {
            eprintln!("surf: could not save {name}");
        }
    }

    pub fn session(&self) -> Value {
        std::fs::read(self.dir.join("session.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null)
    }

    pub fn on(&self, key: &str) -> bool {
        self.set[key].as_bool().unwrap_or(false)
    }

    pub fn change(&mut self, key: &str, v: &Value) -> bool {
        let known = self.set.get(key).is_some_and(|d| std::mem::discriminant(d) == std::mem::discriminant(v));
        if known && self.set[key] != *v {
            self.set[key] = v.clone();
            self.save("settings.json", &self.set);
            return true;
        }
        false
    }

    /// A millisecond stamp that is never handed out twice; it doubles as the entry's id.
    pub fn stamp(&mut self) -> u64 {
        let newest = |l: &[Value], k: &str| l.first().and_then(|v| v[k].as_u64()).unwrap_or(0);
        let last = self.last_t.max(newest(&self.hist, "t")).max(newest(&self.dls, "id"));
        self.last_t = now_ms().max(last + 1);
        self.last_t
    }

    pub fn visit(&mut self, url: &str, title: &str) {
        if self.private || !url.starts_with("http") {
            return;
        }
        if self.hist.first().is_some_and(|h| h["url"] == url) {
            self.hist[0]["title"] = json!(title);
        } else {
            let t = self.stamp();
            self.hist.insert(0, json!({"url": url, "title": title, "t": t}));
            self.hist.truncate(HISTORY_MAX);
        }
        self.hist_dirty = true;
    }

    pub fn save_hist(&mut self) {
        (self.hist_dirty, self.hist_saved) = (false, Instant::now());
        if self.private {
            return;
        }
        // Another Surf window may have written visits of its own since this one last looked.
        let disk = std::fs::read(self.dir.join("history.json")).ok().and_then(|b| serde_json::from_slice::<Vec<Value>>(&b).ok()).unwrap_or_default();
        let theirs: Vec<Value> = disk.into_iter().filter(|h| h["t"].as_u64().is_some_and(|t| t > self.seen_t) && !self.hist.iter().any(|m| m["t"] == h["t"] && m["url"] == h["url"])).collect();
        if !theirs.is_empty() {
            self.hist.extend(theirs);
            self.hist.sort_by_key(|h| std::cmp::Reverse(h["t"].as_u64().unwrap_or(0)));
            self.hist.truncate(HISTORY_MAX);
        }
        self.seen_t = self.seen_t.max(self.hist.iter().filter_map(|h| h["t"].as_u64()).max().unwrap_or(0));
        self.save("history.json", &json!(self.hist));
    }

    pub fn marked(&self, url: &str) -> bool {
        self.marks.iter().any(|m| m["url"] == url)
    }

    pub fn toggle_mark(&mut self, url: &str, title: &str) {
        if self.marked(url) {
            self.marks.retain(|m| m["url"] != url);
        } else {
            self.marks.push(json!({"url": url, "title": title}));
        }
        self.save("bookmarks.json", &json!(self.marks));
    }

    pub fn save_dls(&mut self) {
        self.dls.truncate(DOWNLOADS_MAX);
        self.save("downloads.json", &json!(self.dls));
    }

    pub fn site_on(&self, host: &str) -> bool {
        !self.off.iter().any(|h| h == host)
    }

    pub fn toggle_site(&mut self, host: &str) {
        if self.site_on(host) {
            self.off.push(host.into());
        } else {
            self.off.retain(|h| h != host);
        }
        self.save("sites-off.json", &json!(self.off));
    }

    pub fn today(&self) -> u64 {
        if self.count["day"] == json!(now_ms() / 86_400_000) { self.count["n"].as_u64().unwrap_or(0) } else { 0 }
    }

    pub fn add_blocked(&mut self, n: u64) {
        self.count = json!({"day": now_ms() / 86_400_000, "n": self.today() + n});
    }

    /// Bookmarks first, then history, matching every word that was typed.
    /// What to offer under the address box: sites whose name starts with what was typed
    /// (from bookmarks, history, then well-known sites), then pages that contain the words.
    pub fn suggest(&self, text: &str) -> Vec<Value> {
        let q = text.trim().to_lowercase();
        let words: Vec<&str> = q.split_whitespace().collect();
        if words.is_empty() {
            return vec![];
        }
        let bare = |u: &str| host_of(u).trim_start_matches("www.").trim_start_matches("m.").to_string();
        let mut out: Vec<Value> = vec![];
        let key = |u: &str| match url::Url::parse(u) {
            Ok(x) if x.path() == "/" && x.query().is_none() => format!("home:{}", bare(u)),
            _ => u.to_string(),
        };
        let add = |url: String, title: String, out: &mut Vec<Value>| {
            if out.len() < 6 && !out.iter().any(|o| key(o["url"].as_str().unwrap_or("")) == key(&url)) {
                out.push(json!({"url": url, "title": title}));
            }
        };
        let mine: Vec<&Value> = self.marks.iter().chain(self.hist.iter()).collect();
        // 1. Sites you know, by the start of their name: "git" finds github.com.
        if words.len() == 1 && !q.contains(' ') {
            let mut seen = std::collections::HashSet::new();
            for m in &mine {
                let u = m["url"].as_str().unwrap_or("");
                let h = bare(u);
                if h.starts_with(&q) && seen.insert(h.clone()) {
                    let home = format!("https://{}/", host_of(u));
                    let title = if u.trim_end_matches('/') == home.trim_end_matches('/') { m["title"].as_str().unwrap_or(&h).to_string() } else { h.clone() };
                    add(home, title, &mut out);
                }
            }
            for (h, title) in POPULAR {
                if h.starts_with(&q) || title.to_lowercase().starts_with(&q) {
                    add(format!("https://{h}/"), title.to_string(), &mut out);
                }
            }
        }
        // 2. Pages whose title or address holds every word.
        for m in &mine {
            let hay = format!("{} {}", m["title"].as_str().unwrap_or(""), m["url"].as_str().unwrap_or("")).to_lowercase();
            if words.iter().all(|w| hay.contains(w)) {
                add(m["url"].as_str().unwrap_or("").to_string(), m["title"].as_str().unwrap_or("").to_string(), &mut out);
            }
        }
        out
    }
}

/// Well-known sites offered while typing, before they are in the history.
const POPULAR: &[(&str, &str)] = &[
    ("google.com", "Google"), ("youtube.com", "YouTube"), ("github.com", "GitHub"), ("gitlab.com", "GitLab"), ("gmail.com", "Gmail"), ("mail.google.com", "Gmail"),
    ("drive.google.com", "Google Drive"), ("docs.google.com", "Google Docs"), ("maps.google.com", "Google Maps"), ("translate.google.com", "Google Translate"),
    ("wikipedia.org", "Wikipedia"), ("tr.wikipedia.org", "Vikipedi"), ("reddit.com", "Reddit"), ("x.com", "X"), ("twitter.com", "X (Twitter)"), ("instagram.com", "Instagram"),
    ("facebook.com", "Facebook"), ("whatsapp.com", "WhatsApp"), ("web.whatsapp.com", "WhatsApp Web"), ("telegram.org", "Telegram"), ("web.telegram.org", "Telegram Web"),
    ("discord.com", "Discord"), ("twitch.tv", "Twitch"), ("kick.com", "Kick"), ("netflix.com", "Netflix"), ("spotify.com", "Spotify"), ("open.spotify.com", "Spotify Web"),
    ("linkedin.com", "LinkedIn"), ("tiktok.com", "TikTok"), ("pinterest.com", "Pinterest"), ("amazon.com", "Amazon"), ("amazon.com.tr", "Amazon Türkiye"),
    ("stackoverflow.com", "Stack Overflow"), ("chatgpt.com", "ChatGPT"), ("claude.ai", "Claude"), ("gemini.google.com", "Gemini"), ("duckduckgo.com", "DuckDuckGo"),
    ("bing.com", "Bing"), ("outlook.com", "Outlook"), ("office.com", "Microsoft 365"), ("apple.com", "Apple"), ("icloud.com", "iCloud"), ("microsoft.com", "Microsoft"),
    ("steampowered.com", "Steam"), ("store.steampowered.com", "Steam Store"), ("epicgames.com", "Epic Games"), ("figma.com", "Figma"), ("notion.so", "Notion"),
    ("trello.com", "Trello"), ("canva.com", "Canva"), ("dropbox.com", "Dropbox"), ("medium.com", "Medium"), ("npmjs.com", "npm"), ("crates.io", "crates.io"),
    ("docs.rs", "Docs.rs"), ("rust-lang.org", "Rust"), ("python.org", "Python"), ("archlinux.org", "Arch Linux"), ("debian.org", "Debian"), ("ubuntu.com", "Ubuntu"),
    ("kde.org", "KDE"), ("brave.com", "Brave"), ("mozilla.org", "Mozilla"), ("protonmail.com", "Proton Mail"), ("proton.me", "Proton"),
    ("trendyol.com", "Trendyol"), ("hepsiburada.com", "Hepsiburada"), ("n11.com", "n11"), ("sahibinden.com", "Sahibinden"), ("yemeksepeti.com", "Yemeksepeti"),
    ("getir.com", "Getir"), ("eksisozluk.com", "Ekşi Sözlük"), ("hurriyet.com.tr", "Hürriyet"), ("sozcu.com.tr", "Sözcü"), ("ntv.com.tr", "NTV"),
    ("turkiye.gov.tr", "e-Devlet"), ("mhrs.gov.tr", "MHRS"), ("ziraatbank.com.tr", "Ziraat Bankası"), ("isbank.com.tr", "İş Bankası"), ("garantibbva.com.tr", "Garanti BBVA"),
    ("akakce.com", "Akakçe"), ("letgo.com", "letgo"), ("blutv.com", "BluTV"), ("exxen.com", "Exxen"), ("disneyplus.com", "Disney+"), ("primevideo.com", "Prime Video"),
];

/// Turns what was typed into an address: a real address as it is, anything else as a search.
pub fn resolve(text: &str, engine: &str) -> String {
    let t = text.trim();
    let lower = t.to_ascii_lowercase();
    if ["http://", "https://", "file://"].iter().any(|p| lower.starts_with(p)) && url::Url::parse(t).is_ok() {
        return t.into();
    }
    if t.starts_with('/') && std::path::Path::new(t).is_file() {
        if let Ok(u) = url::Url::from_file_path(t) {
            return u.into();
        }
    }
    if !t.contains(char::is_whitespace) && !t.contains('@') {
        let host = t.split(['/', '?', '#']).next().unwrap_or("");
        let name = host.rsplit_once(':').filter(|(_, p)| p.parse::<u16>().is_ok()).map_or(host, |(n, _)| n);
        let ip = name.parse::<std::net::Ipv4Addr>().is_ok() || (name.starts_with('[') && name.ends_with(']'));
        if name == "localhost" || name.ends_with(".localhost") || ip {
            return format!("http://{t}");
        }
        let tld = name.rsplit('.').next().unwrap_or("");
        let dotted = name.contains('.') && name.split('.').all(|p| !p.is_empty());
        if dotted && tld.chars().count() >= 2 && !tld.chars().all(|c| c.is_ascii_digit()) && url::Url::parse(&format!("https://{t}")).is_ok() {
            return format!("https://{t}");
        }
    }
    let base = match engine {
        "Google" => "https://www.google.com/search?q=",
        "Brave Search" => "https://search.brave.com/search?q=",
        _ => "https://duckduckgo.com/?q=",
    };
    format!("{base}{}", url::form_urlencoded::byte_serialize(t.as_bytes()).collect::<String>())
}

/// The Downloads folder, made if it is missing.
pub fn downloads() -> PathBuf {
    let d = dirs::download_dir().or_else(|| dirs::home_dir().map(|h| h.join("Downloads"))).unwrap_or_else(std::env::temp_dir);
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn host_of(u: &str) -> String {
    url::Url::parse(u).ok().and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_string())).unwrap_or_default()
}

/// What Surf does to an address before it is opened.
#[derive(Default)]
pub struct Privacy {
    pub clean: bool,
    pub https: bool,
    /// Sites that answered only over plain http, or sent Surf back to it.
    pub plain: std::collections::HashSet<String>,
    last: Option<(String, std::time::Instant)>,
    /// Sites just moved to https, until they answer.
    pub moved: std::collections::HashSet<String>,
}

pub static PRIVACY: std::sync::Mutex<Option<Privacy>> = std::sync::Mutex::new(None);

/// Query parameters that only exist to follow people from site to site.
const TRACKING: &[&str] = &["fbclid", "gclid", "dclid", "gbraid", "wbraid", "msclkid", "mc_eid", "mc_cid", "igshid", "igsh", "yclid", "twclid", "ttclid", "_hsenc", "_hsmi", "__hsfp", "__hssc", "__hstc", "mkt_tok", "oly_anon_id", "oly_enc_id", "vero_id", "vero_conv", "rb_clickid", "s_cid", "ml_subscriber", "ml_subscriber_hash", "srsltid", "_openstat", "wickedid", "ck_subscriber_id", "si", "ref_src", "ref_url"];

fn tracking(key: &str, host: &str) -> bool {
    let k = key.to_ascii_lowercase();
    if k.starts_with("utm_") {
        return true;
    }
    // "si" and "ref_src" mean something else on most sites; strip them only where they are trackers.
    match k.as_str() {
        "si" => ["youtube.com", "youtu.be", "open.spotify.com"].iter().any(|h| host == *h || host.ends_with(&format!(".{h}"))),
        "ref_src" | "ref_url" => host == "twitter.com" || host == "x.com" || host.ends_with(".twitter.com"),
        _ => TRACKING.contains(&k.as_str()),
    }
}

/// The address without its tracking parameters, if it had any.
pub fn clean_url(u: &str) -> Option<String> {
    let mut url = url::Url::parse(u).ok()?;
    if !matches!(url.scheme(), "http" | "https") || url.query().is_none() {
        return None;
    }
    let host = url.host_str().unwrap_or("").trim_start_matches("www.").to_string();
    let pairs: Vec<(String, String)> = url.query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
    let kept: Vec<&(String, String)> = pairs.iter().filter(|(k, _)| !tracking(k, &host)).collect();
    if kept.len() == pairs.len() {
        return None;
    }
    if kept.is_empty() {
        url.set_query(None);
    } else {
        url.query_pairs_mut().clear().extend_pairs(kept.iter().map(|(k, v)| (k.as_str(), v.as_str())));
    }
    Some(url.to_string())
}

fn local(host: &str) -> bool {
    host == "localhost" || host.ends_with(".local") || host.ends_with(".localhost") || host.ends_with(".internal") || host.ends_with(".lan") || host.parse::<std::net::IpAddr>().is_ok() || host.starts_with('[') || !host.contains('.')
}

/// The address Surf opens instead, if any: https in place of http, and no trackers.
/// The flag says whether it was moved to https.
pub fn rewrite(u: &str) -> Option<(String, bool)> {
    let mut g = PRIVACY.lock().ok()?;
    let p = g.as_mut()?;
    let mut out = if p.clean { clean_url(u) } else { None };
    let mut up = false;
    let cur = out.clone().unwrap_or_else(|| u.to_string());
    if p.https && cur.starts_with("http://") {
        let host = host_of(&cur);
        let now = std::time::Instant::now();
        // Sent back to http right after an upgrade: the site has no https, so leave it be.
        let again = p.last.as_ref().is_some_and(|(h, t)| *h == host && now.duration_since(*t).as_secs() < 5);
        if again {
            p.plain.insert(host.clone());
        }
        if !local(&host) && !p.plain.contains(&host) {
            p.moved.insert(host.clone());
            p.last = Some((host, now));
            out = Some(format!("https://{}", &cur[7..]));
            up = true;
        }
    }
    out.map(|o| (o, up))
}

/// Called when an address failed to open. If Surf had moved it to https,
/// the site is remembered as http-only and its http address comes back.
pub fn upgrade_failed(u: &str) -> Option<String> {
    let rest = u.strip_prefix("https://")?;
    let host = host_of(u);
    let mut g = PRIVACY.lock().ok()?;
    let p = g.as_mut()?;
    if !p.moved.remove(&host) {
        return None;
    }
    p.plain.insert(host);
    Some(format!("http://{rest}"))
}

/// The site answered over https, so it stays there.
pub fn upgrade_worked(u: &str) {
    if let Ok(mut g) = PRIVACY.lock() {
        if let Some(p) = g.as_mut() {
            p.moved.remove(&host_of(u));
        }
    }
}

/// Websites follow Surf's dark theme.
pub static DARK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg_attr(not(windows), allow(dead_code))]
pub fn dark() -> bool {
    DARK.load(std::sync::atomic::Ordering::Relaxed)
}

/// Runs in every page's top frame. A site that has a dark look of its own keeps it; a light one
/// is turned dark, with its pictures and videos turned back so they keep their colours.
/// It is on while the engine tells pages to prefer dark, which Surf does only while this is on.
pub const DARK_JS: &str = r#"(()=>{if(window.__surfDark||window.top!==window)return;const mq=matchMedia('(prefers-color-scheme: dark)');let on=mq.matches,st=null;
const lum=c=>{const m=(c||'').match(/[\d.]+/g);if(!m||m.length<3)return -1;if(m.length>3&&+m[3]<.1)return -1;return(.2126*m[0]+.7152*m[1]+.0722*m[2])/255};
const light=()=>{const d=document.documentElement,b=document.body;let l=lum(getComputedStyle(d).backgroundColor);if(l<0&&b)l=lum(getComputedStyle(b).backgroundColor);if(l<0)l=/dark/.test(getComputedStyle(d).colorScheme||'')?0:1;return l>.5};
const css='html{filter:invert(.93) hue-rotate(180deg)!important;background:#fff!important;min-height:100%}img,video,picture,canvas,embed,object,iframe,svg image,[style*="background-image"],[role=img]{filter:invert(1) hue-rotate(180deg)!important}img img,picture img,[style*="background-image"] img{filter:none!important}';
const apply=()=>{const d=document.documentElement;if(!d)return;if(on&&!st&&light()){st=document.createElement('style');st.id='surf-dark';st.textContent=css;d.appendChild(st)}};
window.__surfDark=v=>{on=v;if(!v&&st){st.remove();st=null}else apply()};
document.addEventListener('DOMContentLoaded',apply);addEventListener('load',()=>setTimeout(apply,60));mq.addEventListener('change',e=>window.__surfDark(e.matches));if(document.readyState!=='loading')apply()})();"#;

pub fn set_privacy(clean: bool, https: bool) {
    if let Ok(mut g) = PRIVACY.lock() {
        let p = g.get_or_insert_with(Privacy::default);
        (p.clean, p.https) = (clean, https);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_and_searches() {
        let r = |t| resolve(t, "DuckDuckGo");
        assert_eq!(r("example.com"), "https://example.com");
        assert_eq!(r("example.com:8443/a?b=c d"), "https://duckduckgo.com/?q=example.com%3A8443%2Fa%3Fb%3Dc+d");
        assert_eq!(r("example.com:8443/a?b=c"), "https://example.com:8443/a?b=c");
        assert_eq!(r("localhost:3000/x"), "http://localhost:3000/x");
        assert_eq!(r("192.168.1.1"), "http://192.168.1.1");
        assert_eq!(r("HTTP://a.b/"), "HTTP://a.b/");
        assert_eq!(r("3.14"), "https://duckduckgo.com/?q=3.14");
        assert_eq!(r("nedir bu?"), "https://duckduckgo.com/?q=nedir+bu%3F");
        assert_eq!(r("javascript:alert(1)"), "https://duckduckgo.com/?q=javascript%3Aalert%281%29");
        assert_eq!(resolve("a & b", "Google"), "https://www.google.com/search?q=a+%26+b");
    }

    #[test]
    fn hosts() {
        assert_eq!(host_of("https://www.example.com:80/x"), "example.com");
        assert_eq!(host_of("about:blank"), "");
    }

    #[test]
    fn rewrites() {
        set_privacy(true, true);
        assert_eq!(clean_url("https://a.com/x?utm_source=n&id=3&fbclid=z").as_deref(), Some("https://a.com/x?id=3"));
        assert_eq!(clean_url("https://a.com/x?utm_source=n").as_deref(), Some("https://a.com/x"));
        assert_eq!(clean_url("https://a.com/x?si=1"), None);
        assert_eq!(clean_url("https://youtu.be/abc?si=1").as_deref(), Some("https://youtu.be/abc"));
        assert_eq!(rewrite("http://example.org/a?gclid=1"), Some(("https://example.org/a".into(), true)));
        assert_eq!(rewrite("http://127.0.0.1:8123/"), None);
        assert_eq!(rewrite("http://router/"), None);
        // Bounced back to http straight away: left alone after that.
        assert_eq!(rewrite("http://example.org/a"), None);
        assert_eq!(rewrite("http://example.org/b"), None);
    }

    #[test]
    fn suggests_sites() {
        let mut s = Store::open(true);
        s.hist = vec![json!({"url": "https://www.youtube.com/watch?v=1", "title": "A video", "t": 1})];
        let g = s.suggest("git");
        assert_eq!(g[0]["url"], "https://github.com/");
        let y = s.suggest("you");
        assert!(y[0]["url"].as_str().unwrap().contains("youtube.com/"));
        assert_eq!(y.iter().filter(|h| h["url"].as_str().unwrap().ends_with("youtube.com/")).count(), 1);
        assert!(s.suggest("video").iter().any(|h| h["url"] == "https://www.youtube.com/watch?v=1"));
    }
}
