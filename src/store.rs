//! Everything Surf remembers, as small JSON files in the user's data folder.
//! A private window opens the same store but never writes to it.

use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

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
        "theme": "dark", "waves": true, "count": true, "start": "new", "block": true,
        "level": "standard", "cookies": true, "clear": false, "engine": "DuckDuckGo", "wide": false,
        "frame": "surf", "fill": true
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
            dir,
        };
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
        self.save_hist();
    }

    pub fn save_hist(&self) {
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
    pub fn suggest(&self, text: &str) -> Vec<Value> {
        let words: Vec<String> = text.to_lowercase().split_whitespace().map(String::from).collect();
        if words.is_empty() {
            return vec![];
        }
        let mut out: Vec<Value> = vec![];
        for m in self.marks.iter().chain(self.hist.iter()) {
            let hay = format!("{} {}", m["title"].as_str().unwrap_or(""), m["url"].as_str().unwrap_or("")).to_lowercase();
            if words.iter().all(|w| hay.contains(w)) && !out.iter().any(|o| o["url"] == m["url"]) {
                out.push(json!({"url": m["url"], "title": m["title"]}));
                if out.len() == 5 {
                    break;
                }
            }
        }
        out
    }
}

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
}
