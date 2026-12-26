//! Keeps Surf to one normal window: a second start hands its addresses to the first and leaves.
//! They talk over a local port, and a random key in the user's own folder proves who is calling.

use crate::{Ev, Proxy};
use serde_json::{Value, json};
use std::hash::{BuildHasher, Hasher, RandomState};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::time::Duration;

const FILE: &str = "running.json";
const WAIT: Option<Duration> = Some(Duration::from_secs(2));

fn key() -> String {
    // RandomState is seeded by the operating system.
    (0..4).map(|i| { let mut h = RandomState::new().build_hasher(); h.write_u8(i); format!("{:016x}", h.finish()) }).collect()
}

pub fn hand_over(dir: &Path, urls: &[String]) -> bool {
    let Some(v) = std::fs::read(dir.join(FILE)).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else { return false };
    let Some(port) = v["port"].as_u64().and_then(|p| u16::try_from(p).ok()) else { return false };
    let Ok(mut s) = TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)), Duration::from_secs(1)) else { return false };
    let _ = s.set_read_timeout(WAIT);
    // Relative file names only mean something in this process's folder.
    let urls: Vec<String> = urls.iter().map(|u| if Path::new(u).is_file() { std::fs::canonicalize(u).map_or(u.clone(), |p| p.display().to_string()) } else { u.clone() }).collect();
    let mut answer = String::new();
    writeln!(s, "{}", json!({"key": v["key"], "urls": urls})).is_ok() && BufReader::new(s).take(8).read_line(&mut answer).is_ok() && answer.trim() == "ok"
}

pub fn listen(dir: &Path, proxy: Proxy) {
    let Ok(l) = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)) else { return };
    let (Ok(at), key) = (l.local_addr(), key()) else { return };
    let _ = std::fs::write(dir.join(FILE), json!({"port": at.port(), "key": key}).to_string());
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let _ = s.set_read_timeout(WAIT);
            let Ok(mut out) = s.try_clone() else { continue };
            let mut line = String::new();
            if BufReader::new(s).take(1 << 20).read_line(&mut line).is_err() {
                continue;
            }
            let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
            if v["key"] != key.as_str() {
                continue;
            }
            let urls = v["urls"].as_array().into_iter().flatten().filter_map(|u| u.as_str().map(String::from)).collect();
            let _ = writeln!(out, "ok");
            if proxy.send_event(Ev::Remote(urls)).is_err() {
                return;
            }
        }
    });
}

pub fn forget(dir: &Path) {
    let _ = std::fs::remove_file(dir.join(FILE));
}
