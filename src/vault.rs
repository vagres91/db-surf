//! Saved passwords and payment cards.
//!
//! They live in one file, encrypted with XChaCha20-Poly1305. The key is random and kept in the
//! system's keyring (KWallet or GNOME Keyring through the Secret Service, Credential Manager on
//! Windows). Only where no keyring exists does the key sit in a file next to the vault, readable
//! by the user alone; the settings page then says so. Card security codes are never stored.

use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

const FILE: &str = "vault.bin";
const KEY_FILE: &str = "vault.key";
const MAGIC: &[u8] = b"SURFV1";

pub struct Vault {
    path: PathBuf,
    key: [u8; 32],
    /// Where the key is kept, for the settings page.
    pub keeper: &'static str,
    pub logins: Vec<Value>,
    pub cards: Vec<Value>,
    pub never: Vec<String>,
    private: bool,
}

fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).expect("the system has no random numbers");
    b
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(s: &str) -> Option<[u8; 32]> {
    let s = s.trim();
    if s.len() != 64 {
        return None;
    }
    let mut k = [0u8; 32];
    for (i, k) in k.iter_mut().enumerate() {
        *k = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(k)
}

fn keyring() -> Option<keyring::Entry> {
    keyring::Entry::new("Surf", "vault key").ok()
}

/// Finds the key, or makes one. `has_vault` says whether data encrypted with an old key exists.
fn load_key(dir: &Path, has_vault: bool) -> Result<([u8; 32], &'static str), String> {
    let file = dir.join(KEY_FILE);
    if let Some(k) = std::fs::read_to_string(&file).ok().and_then(|s| unhex(&s)) {
        return Ok((k, "a file in Surf's folder, because this computer has no keyring"));
    }
    if std::env::var_os("SURF_NO_KEYRING").is_none() {
        if let Some(e) = keyring() {
            match e.get_password() {
                Ok(s) => {
                    if let Some(k) = unhex(&s) {
                        return Ok((k, "your system keyring"));
                    }
                }
                Err(keyring::Error::NoEntry) if !has_vault => {
                    let k = random::<32>();
                    if e.set_password(&hex(&k)).is_ok() && e.get_password().ok().as_deref() == Some(hex(&k).as_str()) {
                        return Ok((k, "your system keyring"));
                    }
                }
                Err(keyring::Error::NoEntry) => return Err("The key to your saved passwords is missing from the keyring.".into()),
                Err(_) if has_vault => return Err("The keyring is locked or not running, so Surf can't open your saved passwords now.".into()),
                Err(_) => {}
            }
        }
    }
    if has_vault {
        return Err("The key to your saved passwords is missing.".into());
    }
    let k = random::<32>();
    write_private(&file, hex(&k).as_bytes()).map_err(|e| e.to_string())?;
    Ok((k, "a file in Surf's folder, because this computer has no keyring"))
}

fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    #[cfg(not(unix))]
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

impl Vault {
    /// A private window gets an empty vault it never writes, but it may still fill from the real one.
    pub fn open(dir: &Path, private: bool) -> Result<Vault, String> {
        let path = dir.join(FILE);
        let sealed = std::fs::read(&path).ok();
        let (key, keeper) = load_key(dir, sealed.is_some())?;
        let mut v = Vault { path, key, keeper, logins: vec![], cards: vec![], never: vec![], private };
        if let Some(b) = sealed {
            let data = v.unseal(&b).ok_or("Surf could not read your saved passwords. The file is damaged or the key has changed.")?;
            let list = |k: &str| data[k].as_array().cloned().unwrap_or_default();
            v.logins = list("logins");
            v.cards = list("cards");
            v.never = list("never").iter().filter_map(|x| x.as_str().map(String::from)).collect();
        }
        Ok(v)
    }

    fn seal(&self, plain: &[u8]) -> Vec<u8> {
        let nonce = random::<24>();
        let c = XChaCha20Poly1305::new((&self.key).into()).encrypt(XNonce::from_slice(&nonce), plain).expect("encryption cannot fail");
        [MAGIC, &nonce, &c].concat()
    }

    fn unseal(&self, b: &[u8]) -> Option<Value> {
        let rest = b.strip_prefix(MAGIC)?;
        if rest.len() < 24 {
            return None;
        }
        let (nonce, c) = rest.split_at(24);
        let plain = XChaCha20Poly1305::new((&self.key).into()).decrypt(XNonce::from_slice(nonce), c).ok()?;
        serde_json::from_slice(&plain).ok()
    }

    pub fn save(&self) {
        if self.private {
            return;
        }
        let data = json!({"logins": self.logins, "cards": self.cards, "never": self.never});
        if write_private(&self.path, &self.seal(data.to_string().as_bytes())).is_err() {
            eprintln!("surf: could not save the password vault");
        }
    }

    fn next_id(&self) -> u64 {
        self.logins.iter().chain(&self.cards).filter_map(|x| x["id"].as_u64()).max().unwrap_or(0) + 1
    }

    /// Adds a login, or updates the password of the same user on the same site.
    /// Returns false when exactly this was saved already.
    pub fn put_login(&mut self, url: &str, user: &str, pass: &str) -> bool {
        let host = crate::store::host_of(url);
        if host.is_empty() || pass.is_empty() {
            return false;
        }
        let now = crate::store::now_ms();
        if let Some(l) = self.logins.iter_mut().find(|l| l["host"] == host.as_str() && l["user"] == user) {
            if l["pass"] == pass {
                return false;
            }
            l["pass"] = json!(pass);
            l["changed"] = json!(now);
        } else {
            let id = self.next_id();
            self.logins.push(json!({"id": id, "host": host, "url": url, "user": user, "pass": pass, "changed": now, "used": 0}));
        }
        true
    }

    /// Logins for a site, the most recently used first. A login saved for example.com also
    /// fits www.example.com and login.example.com, but never the other way round.
    pub fn logins_for(&self, url: &str) -> Vec<&Value> {
        let host = crate::store::host_of(url);
        let mut v: Vec<&Value> = self
            .logins
            .iter()
            .filter(|l| l["host"].as_str().is_some_and(|h| !h.is_empty() && (host == h || host.ends_with(&format!(".{h}")))))
            .collect();
        v.sort_by_key(|l| std::cmp::Reverse(l["used"].as_u64().unwrap_or(0)));
        v
    }

    pub fn knows(&self, url: &str, user: &str, pass: &str) -> bool {
        self.logins_for(url).iter().any(|l| l["user"] == user && l["pass"] == pass)
    }

    pub fn used(&mut self, id: u64) {
        if let Some(l) = self.logins.iter_mut().find(|l| l["id"] == id) {
            l["used"] = json!(crate::store::now_ms());
            self.save();
        }
    }

    pub fn remove(&mut self, id: u64) {
        self.logins.retain(|l| l["id"] != id);
        self.cards.retain(|c| c["id"] != id);
        self.save();
    }

    pub fn put_card(&mut self, c: &Value) -> Result<(), &'static str> {
        let number: String = c["number"].as_str().unwrap_or("").chars().filter(|c| c.is_ascii_digit()).collect();
        if !(12..=19).contains(&number.len()) || !luhn(&number) {
            return Err("That card number doesn't look right.");
        }
        let month = c["month"].as_str().and_then(|m| m.trim().parse::<u8>().ok()).filter(|m| (1..=12).contains(m)).ok_or("Pick the month the card expires.")?;
        let mut year = c["year"].as_str().and_then(|y| y.trim().parse::<u16>().ok()).ok_or("Type the year the card expires.")?;
        if year < 100 {
            year += 2000;
        }
        let name = c["name"].as_str().unwrap_or("").trim().chars().take(80).collect::<String>();
        let nick = c["nick"].as_str().unwrap_or("").trim().chars().take(40).collect::<String>();
        let id = self.next_id();
        self.cards.retain(|x| x["number"] != number.as_str());
        self.cards.push(json!({"id": id, "number": number, "month": month, "year": year, "name": name, "nick": nick}));
        self.save();
        Ok(())
    }

    /// What the settings page may see: no passwords and no full card numbers.
    pub fn summary(&self) -> Value {
        let mut logins: Vec<Value> = self.logins.iter().map(|l| json!({"id": l["id"], "host": l["host"], "user": l["user"]})).collect();
        logins.sort_by(|a, b| a["host"].as_str().cmp(&b["host"].as_str()));
        let cards: Vec<Value> = self.cards.iter().map(|c| {
            let n = c["number"].as_str().unwrap_or("");
            json!({"id": c["id"], "brand": brand(n), "last4": &n[n.len().saturating_sub(4)..], "exp": format!("{:02}/{}", c["month"].as_u64().unwrap_or(0), c["year"].as_u64().unwrap_or(0) % 100), "name": c["name"], "nick": c["nick"]})
        }).collect();
        json!({"logins": logins, "cards": cards, "never": self.never, "keeper": self.keeper})
    }

    pub fn secret(&self, id: u64) -> Option<String> {
        self.logins.iter().find(|l| l["id"] == id).and_then(|l| l["pass"].as_str().map(String::from))
    }

    pub fn card(&self, id: u64) -> Option<&Value> {
        self.cards.iter().find(|c| c["id"] == id)
    }

    /// Reads a password file exported from Chrome, Brave, Edge, Firefox, Safari or Bitwarden.
    pub fn import_csv(&mut self, text: &str) -> Result<usize, String> {
        let mut r = csv::ReaderBuilder::new().flexible(true).from_reader(text.trim_start_matches('\u{feff}').as_bytes());
        let head: Vec<String> = r.headers().map_err(|_| "That file is not a password list.")?.iter().map(|h| h.trim().to_lowercase()).collect();
        let col = |names: &[&str]| head.iter().position(|h| names.contains(&h.as_str()));
        let (Some(u), Some(n), Some(p)) = (col(&["url", "login_uri", "website", "web site"]), col(&["username", "login_username", "login", "user name", "email"]), col(&["password", "login_password"])) else {
            return Err("That file has no url, username and password columns. Export the passwords as CSV from your other browser.".into());
        };
        let mut added = 0;
        for row in r.records().flatten() {
            let get = |i: usize| row.get(i).unwrap_or("").to_string();
            let url = get(u);
            let url = if url.contains("://") { url } else { format!("https://{url}") };
            if url.starts_with("http") && self.put_login(&url, &get(n), &get(p)) {
                added += 1;
            }
        }
        self.save();
        Ok(added)
    }

    pub fn import_logins(&mut self, list: Vec<(String, String, String)>) -> usize {
        let n = list.into_iter().filter(|(url, user, pass)| url.starts_with("http") && self.put_login(url, user, pass)).count();
        self.save();
        n
    }
}

fn luhn(n: &str) -> bool {
    let sum: u32 = n.chars().rev().filter_map(|c| c.to_digit(10)).enumerate().map(|(i, d)| if i % 2 == 1 { let d = d * 2; if d > 9 { d - 9 } else { d } } else { d }).sum();
    sum % 10 == 0
}

fn brand(n: &str) -> &'static str {
    let two: u32 = n.get(..2).and_then(|s| s.parse().ok()).unwrap_or(0);
    let four: u32 = n.get(..4).and_then(|s| s.parse().ok()).unwrap_or(0);
    match () {
        _ if n.starts_with('4') => "Visa",
        _ if (51..=55).contains(&two) || (2221..=2720).contains(&four) => "Mastercard",
        _ if two == 34 || two == 37 => "American Express",
        _ if n.starts_with("9792") => "Troy",
        _ if n.starts_with("6011") || two == 65 => "Discover",
        _ if (3528..=3589).contains(&four) => "JCB",
        _ => "Card",
    }
}

/// Fills a sign-in form, or cards fields, in the page. Runs where the page's own scripts can't
/// reach it (Linux) and fills only fields that can be seen.
pub fn fill_script(login: Option<(&str, &str)>, card: Option<&Value>) -> String {
    let l = login.map(|(u, p)| json!({"u": u, "p": p})).unwrap_or(Value::Null);
    let c = card.map(|c| json!({"number": c["number"], "name": c["name"], "month": c["month"], "year": c["year"]})).unwrap_or(Value::Null);
    format!("({})({l},{c})", include_str!("../ui/fill.js").trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("surf-vault-{}-{}", std::process::id(), random::<4>().iter().map(|b| b.to_string()).collect::<String>()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn round_trip_and_tamper() {
        unsafe { std::env::set_var("SURF_NO_KEYRING", "1") };
        let d = temp();
        let mut v = Vault::open(&d, false).unwrap();
        assert!(v.put_login("https://accounts.example.com/login", "ada", "s3cret"));
        assert!(!v.put_login("https://accounts.example.com/x", "ada", "s3cret"));
        v.put_card(&json!({"number": "4111 1111 1111 1111", "month": "4", "year": "29", "name": "Ada"})).unwrap();
        assert!(v.put_card(&json!({"number": "4111 1111 1111 1112", "month": "4", "year": "29"})).is_err());
        v.save();
        let raw = std::fs::read(d.join(FILE)).unwrap();
        assert!(!String::from_utf8_lossy(&raw).contains("s3cret") && !String::from_utf8_lossy(&raw).contains("4111"));
        let w = Vault::open(&d, false).unwrap();
        assert_eq!(w.logins_for("https://accounts.example.com/").len(), 1);
        assert_eq!(w.logins_for("https://example.com/").len(), 0);
        assert_eq!(w.logins_for("https://evil-accounts.example.com.attacker.io/").len(), 0);
        assert_eq!(w.summary()["cards"][0]["last4"], "1111");
        assert!(!w.summary().to_string().contains("s3cret"));
        let mut bad = raw.clone();
        *bad.last_mut().unwrap() ^= 1;
        std::fs::write(d.join(FILE), bad).unwrap();
        assert!(Vault::open(&d, false).is_err());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn csv_from_chrome_and_firefox() {
        unsafe { std::env::set_var("SURF_NO_KEYRING", "1") };
        let d = temp();
        let mut v = Vault::open(&d, false).unwrap();
        let chrome = "name,url,username,password,note\nexample.com,https://example.com/login,ada,pw1,\n,android://x,,p,\n";
        assert_eq!(v.import_csv(chrome).unwrap(), 1);
        let firefox = "\"url\",\"username\",\"password\",\"httpRealm\"\n\"https://shop.org\",\"bob\",\"p,w\",\"\"\n";
        assert_eq!(v.import_csv(firefox).unwrap(), 1);
        assert_eq!(v.secret(v.logins_for("https://shop.org")[0]["id"].as_u64().unwrap()).unwrap(), "p,w");
        assert!(v.import_csv("a,b\n1,2").is_err());
        std::fs::remove_dir_all(d).unwrap();
    }
}
