//! Brings bookmarks, history and passwords over from other browsers on this computer.
//!
//! Chrome, Brave, Edge, Vivaldi and Chromium are read straight from their profile folders,
//! including snap and flatpak installs. Their passwords are decrypted with the key those
//! browsers keep in the system keyring. Firefox keeps its passwords in a form only Firefox
//! reads, so for Firefox (and whenever a key can't be reached) Surf takes the CSV file every
//! browser can export.

use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub struct Source {
    pub id: String,
    pub name: String,
    pub firefox: bool,
    /// The profile folder: "Default" for Chromium browsers, the profile for Firefox.
    pub dir: PathBuf,
    /// The Chromium name used in the keyring, such as "Chrome" or "Brave".
    keyname: &'static str,
}

#[derive(Default)]
pub struct Found {
    pub bookmarks: Vec<(String, String)>,
    pub history: Vec<(String, String, u64)>,
    pub logins: Vec<(String, String, String)>,
    /// Passwords that were there but could not be decrypted.
    pub locked: usize,
}

fn home() -> PathBuf {
    dirs::home_dir().unwrap_or_default()
}

fn chromium_roots() -> Vec<(&'static str, &'static str, PathBuf)> {
    let mut v = vec![];
    #[cfg(target_os = "linux")]
    {
        let h = home();
        let c = dirs::config_dir().unwrap_or_else(|| h.join(".config"));
        for (n, k, p) in [
            ("Chrome", "Chrome", c.join("google-chrome")),
            ("Chromium", "Chromium", c.join("chromium")),
            ("Brave", "Brave", c.join("BraveSoftware/Brave-Browser")),
            ("Edge", "Microsoft Edge", c.join("microsoft-edge")),
            ("Vivaldi", "Vivaldi", c.join("vivaldi")),
            ("Opera", "Chromium", c.join("opera")),
            ("Brave (snap)", "Brave", h.join("snap/brave/current/.config/BraveSoftware/Brave-Browser")),
            ("Chromium (snap)", "Chromium", h.join("snap/chromium/common/chromium")),
            ("Chrome (flatpak)", "Chrome", h.join(".var/app/com.google.Chrome/config/google-chrome")),
            ("Chromium (flatpak)", "Chromium", h.join(".var/app/org.chromium.Chromium/config/chromium")),
            ("Brave (flatpak)", "Brave", h.join(".var/app/com.brave.Browser/config/BraveSoftware/Brave-Browser")),
            ("Ungoogled Chromium", "Chromium", h.join(".var/app/io.github.ungoogled_software.ungoogled_chromium/config/chromium")),
        ] {
            v.push((n, k, p));
        }
    }
    #[cfg(windows)]
    {
        let l = dirs::data_local_dir().unwrap_or_default();
        for (n, k, p) in [
            ("Chrome", "Chrome", l.join("Google/Chrome/User Data")),
            ("Brave", "Brave", l.join("BraveSoftware/Brave-Browser/User Data")),
            ("Edge", "Microsoft Edge", l.join("Microsoft/Edge/User Data")),
            ("Vivaldi", "Vivaldi", l.join("Vivaldi/User Data")),
            ("Chromium", "Chromium", l.join("Chromium/User Data")),
        ] {
            v.push((n, k, p));
        }
    }
    v
}

fn firefox_roots() -> Vec<(&'static str, PathBuf)> {
    let h = home();
    #[cfg(windows)]
    return vec![("Firefox", dirs::data_dir().unwrap_or_default().join("Mozilla/Firefox/Profiles"))];
    #[cfg(not(windows))]
    vec![
        ("Firefox", h.join(".mozilla/firefox")),
        ("Firefox (snap)", h.join("snap/firefox/common/.mozilla/firefox")),
        ("Firefox (flatpak)", h.join(".var/app/org.mozilla.firefox/.mozilla/firefox")),
        ("LibreWolf", h.join(".librewolf")),
        ("LibreWolf (flatpak)", h.join(".var/app/io.gitlab.librewolf-community/.librewolf")),
        ("Waterfox (flatpak)", h.join(".var/app/net.waterfox.waterfox/.waterfox")),
    ]
}

/// Every browser profile on this computer that has something to bring over.
pub fn sources() -> Vec<Source> {
    let mut out = vec![];
    for (name, keyname, root) in chromium_roots() {
        let Ok(rd) = std::fs::read_dir(&root) else { continue };
        let mut profiles: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| {
            let n = p.file_name().unwrap_or_default().to_string_lossy();
            (n == "Default" || n.starts_with("Profile ")) && (p.join("Bookmarks").exists() || p.join("History").exists() || p.join("Login Data").exists())
        }).collect();
        profiles.sort();
        let many = profiles.len() > 1;
        for p in profiles {
            let pn = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
            out.push(Source { id: format!("c:{}", p.display()), name: if many { format!("{name}, {pn}") } else { name.into() }, firefox: false, dir: p, keyname });
        }
    }
    for (name, root) in firefox_roots() {
        let Ok(rd) = std::fs::read_dir(&root) else { continue };
        let mut profiles: Vec<(u64, PathBuf)> = rd.flatten().map(|e| e.path()).filter(|p| p.join("places.sqlite").exists()).map(|p| {
            let size = std::fs::metadata(p.join("places.sqlite")).map_or(0, |m| m.len());
            (size, p)
        }).collect();
        // The busiest profile first; a fresh empty one is barely 5 MB.
        profiles.sort_by(|a, b| b.0.cmp(&a.0));
        let many = profiles.len() > 1;
        for (_, p) in profiles {
            let pn = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
            out.push(Source { id: format!("f:{}", p.display()), name: if many { format!("{name}, {}", pn.split_once('.').map_or(pn.as_str(), |x| x.1)) } else { name.into() }, firefox: true, dir: p, keyname: "" });
        }
    }
    out
}

pub fn listed() -> Value {
    json!(sources().iter().map(|s| json!({"id": s.id, "name": s.name, "firefox": s.firefox})).collect::<Vec<_>>())
}

/// Opens a copy, because the browser may be running and holding a lock on the file.
fn open_copy(src: &Path) -> Option<(Connection, PathBuf)> {
    let tmp = std::env::temp_dir().join(format!("surf-import-{}-{}", std::process::id(), crate::store::now_ms()));
    std::fs::create_dir_all(&tmp).ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o700));
    }
    let name = src.file_name()?;
    std::fs::copy(src, tmp.join(name)).ok()?;
    for ext in ["-wal", "-shm"] {
        let side = PathBuf::from(format!("{}{ext}", src.display()));
        if side.exists() {
            let _ = std::fs::copy(&side, tmp.join(format!("{}{ext}", name.to_string_lossy())));
        }
    }
    let c = Connection::open_with_flags(tmp.join(name), OpenFlags::SQLITE_OPEN_READ_WRITE).ok()?;
    Some((c, tmp))
}

fn read_db<T>(src: &Path, f: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Option<T> {
    let (c, tmp) = open_copy(src)?;
    let r = f(&c).ok();
    drop(c);
    let _ = std::fs::remove_dir_all(tmp);
    r
}

const HISTORY_MAX: usize = 5000;

pub fn read(s: &Source) -> Found {
    let mut f = Found::default();
    if s.firefox {
        f.bookmarks = read_db(&s.dir.join("places.sqlite"), |c| {
            let mut q = c.prepare("SELECT p.url, COALESCE(b.title, p.title, '') FROM moz_bookmarks b JOIN moz_places p ON p.id = b.fk WHERE b.type = 1 AND p.url LIKE 'http%' ORDER BY b.dateAdded")?;
            q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
        }).unwrap_or_default();
        f.history = read_db(&s.dir.join("places.sqlite"), |c| {
            let mut q = c.prepare("SELECT url, COALESCE(title, ''), last_visit_date FROM moz_places WHERE last_visit_date IS NOT NULL AND url LIKE 'http%' AND hidden = 0 ORDER BY last_visit_date DESC LIMIT ?1")?;
            q.query_map([HISTORY_MAX as i64], |r| Ok((r.get(0)?, r.get(1)?, (r.get::<_, i64>(2)? / 1000).max(0) as u64)))?.collect()
        }).unwrap_or_default();
        f.locked = usize::from(s.dir.join("logins.json").exists());
        return f;
    }
    if let Some(b) = std::fs::read(s.dir.join("Bookmarks")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) {
        fn walk(n: &Value, out: &mut Vec<(String, String)>) {
            if n["type"] == "url" {
                if let Some(u) = n["url"].as_str().filter(|u| u.starts_with("http")) {
                    out.push((u.into(), n["name"].as_str().unwrap_or("").into()));
                }
            }
            for c in n["children"].as_array().into_iter().flatten() {
                walk(c, out);
            }
        }
        for root in ["bookmark_bar", "other", "synced"] {
            walk(&b["roots"][root], &mut f.bookmarks);
        }
    }
    f.history = read_db(&s.dir.join("History"), |c| {
        let mut q = c.prepare("SELECT url, title, last_visit_time FROM urls WHERE hidden = 0 AND url LIKE 'http%' ORDER BY last_visit_time DESC LIMIT ?1")?;
        // Chromium counts microseconds from 1601.
        q.query_map([HISTORY_MAX as i64], |r| Ok((r.get(0)?, r.get(1)?, ((r.get::<_, i64>(2)? / 1000) - 11_644_473_600_000).max(0) as u64)))?.collect()
    }).unwrap_or_default();
    let rows: Vec<(String, String, Vec<u8>)> = read_db(&s.dir.join("Login Data"), |c| {
        let mut q = c.prepare("SELECT origin_url, username_value, password_value FROM logins WHERE blacklisted_by_user = 0")?;
        q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect()
    }).unwrap_or_default();
    // Newer Chromium puts a hash of the site in front of each password.
    let version: i64 = read_db(&s.dir.join("Login Data"), |c| c.query_row("SELECT value FROM meta WHERE key = 'version'", [], |r| r.get::<_, String>(0)).map(|v| v.parse().unwrap_or(0))).unwrap_or(0);
    if !rows.is_empty() {
        let keys = crypt::keys(s);
        for (url, user, blob) in rows {
            match crypt::decrypt(&keys, &blob, version >= 24) {
                Some(p) if !p.is_empty() => f.logins.push((url, user, p)),
                Some(_) => {}
                None => f.locked += 1,
            }
        }
    }
    f
}

mod crypt {
    use super::Source;

    pub struct Keys {
        #[cfg(target_os = "linux")]
        v10: [u8; 16],
        #[cfg(target_os = "linux")]
        v11: Option<[u8; 16]>,
        #[cfg(windows)]
        aes: Option<Vec<u8>>,
    }

    #[cfg(target_os = "linux")]
    fn derive(password: &[u8]) -> [u8; 16] {
        let mut k = [0u8; 16];
        pbkdf2::pbkdf2_hmac::<sha1::Sha1>(password, b"saltysalt", 1, &mut k);
        k
    }

    /// The password Chromium keeps in the Secret Service, or in KWallet.
    #[cfg(target_os = "linux")]
    fn safe_storage(keyname: &str) -> Option<String> {
        use std::collections::HashMap;
        let app = match keyname { "Chrome" => "chrome", "Brave" => "brave", "Microsoft Edge" => "microsoft-edge", "Vivaldi" => "vivaldi", _ => "chromium" };
        if let Ok(ss) = dbus_secret_service::SecretService::connect(dbus_secret_service::EncryptionType::Plain) {
            for attrs in [HashMap::from([("application", app)]), HashMap::from([("xdg:schema", "chrome_libsecret_os_crypt_password_v2"), ("application", app)])] {
                if let Ok(found) = ss.search_items(attrs) {
                    let _ = ss.unlock_all(&found.locked.iter().collect::<Vec<_>>());
                    for item in found.unlocked.iter().chain(found.locked.iter()) {
                        if let Ok(s) = item.get_secret() {
                            return String::from_utf8(s).ok();
                        }
                    }
                }
            }
        }
        kwallet(&format!("{keyname} Keys"), &format!("{keyname} Safe Storage"))
    }

    #[cfg(target_os = "linux")]
    fn kwallet(folder: &str, key: &str) -> Option<String> {
        use gtk::gio;
        use gtk::glib::Variant;
        use gtk::prelude::ToVariant;
        let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).ok()?;
        for (name, path) in [("org.kde.kwalletd6", "/modules/kwalletd6"), ("org.kde.kwalletd5", "/modules/kwalletd5")] {
            let call = |method: &str, args: Variant| bus.call_sync(Some(name), path, "org.kde.KWallet", method, Some(&args), None, gio::DBusCallFlags::NONE, 30_000, gio::Cancellable::NONE).ok();
            let Some(wallet) = call("localWallet", ().to_variant()).and_then(|v| v.child_value(0).get::<String>()) else { continue };
            let Some(handle) = call("open", (wallet, 0i64, "Surf").to_variant()).and_then(|v| v.child_value(0).get::<i32>()) else { continue };
            if handle < 0 {
                continue;
            }
            if let Some(p) = call("readPassword", (handle, folder, key, "Surf").to_variant()).and_then(|v| v.child_value(0).get::<String>()).filter(|p| !p.is_empty()) {
                return Some(p);
            }
        }
        None
    }

    #[cfg(target_os = "linux")]
    pub fn keys(s: &Source) -> Keys {
        Keys { v10: derive(b"peanuts"), v11: safe_storage(s.keyname).map(|p| derive(p.as_bytes())) }
    }

    #[cfg(target_os = "linux")]
    pub fn decrypt(k: &Keys, blob: &[u8], hashed: bool) -> Option<String> {
        use aes::cipher::{BlockDecryptMut, KeyIvInit, block_padding::Pkcs7};
        let (key, data) = match blob.get(..3) {
            Some(b"v10") => (Some(k.v10), &blob[3..]),
            Some(b"v11") => (k.v11, &blob[3..]),
            _ => return String::from_utf8(blob.to_vec()).ok(),
        };
        let try_key = |key: &[u8; 16]| -> Option<Vec<u8>> {
            cbc::Decryptor::<aes::Aes128>::new(key.into(), &[b' '; 16].into()).decrypt_padded_vec_mut::<Pkcs7>(data).ok()
        };
        // Some builds mark data v11 although it was made with the fixed key, so try both.
        let plain = key.and_then(|k| try_key(&k)).or_else(|| try_key(&k.v10))?;
        let plain = if hashed && plain.len() >= 32 { &plain[32..] } else { &plain[..] };
        String::from_utf8(plain.to_vec()).ok()
    }

    #[cfg(windows)]
    fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
        use windows::Win32::Foundation::{HLOCAL, LocalFree};
        use windows::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CryptUnprotectData};
        let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
        let mut out = CRYPT_INTEGER_BLOB::default();
        unsafe {
            CryptUnprotectData(&input, None, None, None, None, 0, &mut out).ok()?;
            let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
            let _ = LocalFree(Some(HLOCAL(out.pbData as _)));
            Some(v)
        }
    }

    #[cfg(windows)]
    pub fn keys(s: &Source) -> Keys {
        use base64::{Engine as _, engine::general_purpose::STANDARD};
        let state = s.dir.parent().map(|p| p.join("Local State"));
        let aes = state.and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()).and_then(|v| v["os_crypt"]["encrypted_key"].as_str().and_then(|k| STANDARD.decode(k).ok())).and_then(|k| k.strip_prefix(b"DPAPI").map(|k| k.to_vec())).and_then(|k| unprotect(&k));
        Keys { aes }
    }

    #[cfg(windows)]
    pub fn decrypt(k: &Keys, blob: &[u8], hashed: bool) -> Option<String> {
        use aes_gcm::aead::{Aead, KeyInit};
        let plain = match blob.get(..3) {
            // v20 is tied to Chrome itself; only Chrome can read it.
            Some(b"v10") => {
                let key = k.aes.as_ref()?;
                let (nonce, data) = blob[3..].split_at_checked(12)?;
                aes_gcm::Aes256Gcm::new_from_slice(key).ok()?.decrypt(nonce.into(), data).ok()?
            }
            Some(b"v20") => return None,
            _ => unprotect(blob)?,
        };
        let plain = if hashed && plain.len() >= 32 { &plain[32..] } else { &plain[..] };
        String::from_utf8(plain.to_vec()).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn chromium_profile() {
        use aes::cipher::{BlockEncryptMut, KeyIvInit, block_padding::Pkcs7};
        let d = std::env::temp_dir().join(format!("surf-imp-{}", std::process::id()));
        let p = d.join("Default");
        std::fs::create_dir_all(&p).unwrap();
        std::fs::write(p.join("Bookmarks"), r#"{"roots":{"bookmark_bar":{"children":[{"type":"url","name":"Ex","url":"https://example.com/"},{"type":"folder","children":[{"type":"url","name":"In","url":"https://in.example/"}]}]},"other":{"children":[]}}}"#).unwrap();
        let c = Connection::open(p.join("History")).unwrap();
        c.execute_batch("CREATE TABLE urls(url TEXT, title TEXT, last_visit_time INTEGER, hidden INTEGER); INSERT INTO urls VALUES('https://a.example/','A',13350000000000000,0);").unwrap();
        drop(c);
        let mut k = [0u8; 16];
        pbkdf2::pbkdf2_hmac::<sha1::Sha1>(b"peanuts", b"saltysalt", 1, &mut k);
        let mut plain = vec![7u8; 32];
        plain.extend_from_slice(b"hunter2");
        let enc = cbc::Encryptor::<aes::Aes128>::new(&k.into(), &[b' '; 16].into()).encrypt_padded_vec_mut::<Pkcs7>(&plain);
        let blob = [b"v10".as_slice(), &enc].concat();
        let c = Connection::open(p.join("Login Data")).unwrap();
        c.execute_batch("CREATE TABLE logins(origin_url TEXT, username_value TEXT, password_value BLOB, blacklisted_by_user INTEGER); CREATE TABLE meta(key TEXT, value TEXT); INSERT INTO meta VALUES('version','40');").unwrap();
        c.execute("INSERT INTO logins VALUES('https://site.example/login','ada',?1,0)", [blob]).unwrap();
        drop(c);
        let s = Source { id: "t".into(), name: "T".into(), firefox: false, dir: p, keyname: "Chromium" };
        let f = read(&s);
        assert_eq!(f.bookmarks.len(), 2);
        assert_eq!(f.history[0].2, 1_705_526_400_000);
        assert_eq!(f.logins, vec![("https://site.example/login".into(), "ada".into(), "hunter2".into())]);
        std::fs::remove_dir_all(d).unwrap();
    }
}
