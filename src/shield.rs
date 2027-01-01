//! Filter lists and the engine that reads them (Brave's `adblock` crate).
//! The lists come from their authors, are kept in the data folder and refresh every few days.

use adblock::Engine;
use adblock::lists::{FilterSet, ParseOptions};
use adblock::request::Request;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::Duration;

/// Used until the real lists have arrived, for example on a first start without a connection.
const BUILT_IN: &str = include_str!("../assets/built-in.txt");
const LISTS: [(&str, &str); 3] = [
    ("easylist", "https://easylist.to/easylist/easylist.txt"),
    ("easyprivacy", "https://easylist.to/easylist/easyprivacy.txt"),
    ("social", "https://easylist.to/easylist/fanboy-social.txt"),
];
const MAX_AGE: Duration = Duration::from_secs(4 * 86_400);

pub type Shared = Arc<RwLock<Option<Engine>>>;

pub enum News {
    /// The engine is ready: a line for the settings page, and the lists it was built from.
    Ready { note: String, lists: Vec<(String, String)> },
    Failed,
}

fn wanted(level: &str) -> usize {
    if level == "aggressive" { 3 } else { 2 }
}

fn file(dir: &Path, name: &str) -> PathBuf {
    dir.join("lists").join(format!("{name}.txt"))
}

fn stale(p: &Path) -> bool {
    std::fs::metadata(p).and_then(|m| m.modified()).map_or(true, |t| t.elapsed().is_ok_and(|a| a > MAX_AGE))
}

fn fetch(url: &str) -> Option<String> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(60))).build().into();
    let text = agent.get(url).call().ok()?.body_mut().with_config().limit(20_000_000).read_to_string().ok()?;
    // A captive portal answers with a web page; a list starts with its [Adblock Plus] line.
    text.trim_start().starts_with("[Adblock").then_some(text)
}

fn load(dir: &Path, level: &str, shared: &Shared) -> News {
    let mut lists: Vec<(String, String)> = vec![];
    for (name, _) in LISTS.iter().take(wanted(level)) {
        if let Ok(t) = std::fs::read_to_string(file(dir, name)) {
            lists.push((name.to_string(), t));
        }
    }
    if lists.is_empty() {
        lists.push(("built-in".into(), BUILT_IN.into()));
    }
    let mut set = FilterSet::new(false);
    for (_, t) in &lists {
        set.add_filter_list(t.clone(), ParseOptions::default());
    }
    let rules: usize = lists.iter().map(|(_, t)| t.lines().filter(|l| !l.is_empty() && !l.starts_with(['!', '['])).count()).sum();
    let engine = Engine::new_with_filter_set(set);
    *shared.write().unwrap() = Some(engine);
    let note = if lists[0].0 == "built-in" {
        "Using the small built-in list. The full lists arrive once you are online.".into()
    } else {
        let names: Vec<&str> = lists.iter().map(|(n, _)| match n.as_str() { "easylist" => "EasyList", "easyprivacy" => "EasyPrivacy", _ => "Fanboy's Social" }).collect();
        format!("{}, {rules} rules. They refresh every few days.", names.join(" and "))
    };
    News::Ready { note, lists }
}

/// Reads the lists in the background, then downloads the ones that are missing, old or `force`d.
pub fn start(dir: PathBuf, level: String, force: bool, shared: Shared, tell: impl Fn(News) + Send + 'static) {
    std::thread::spawn(move || {
        if !force {
            tell(load(&dir, &level, &shared));
        }
        let _ = std::fs::create_dir_all(dir.join("lists"));
        let (mut got, mut missed) = (false, false);
        for (name, url) in LISTS.iter().take(wanted(&level)) {
            let path = file(&dir, name);
            if !force && !stale(&path) {
                continue;
            }
            let tmp = path.with_extension("tmp");
            match fetch(url) {
                Some(t) if std::fs::write(&tmp, &t).and_then(|_| std::fs::rename(&tmp, &path)).is_ok() => got = true,
                _ => missed = true,
            }
        }
        if got {
            tell(load(&dir, &level, &shared));
        } else if missed && force {
            tell(News::Failed);
        }
    });
}

/// The video and sound a page plays itself are never blocked: a player that loses its stream
/// just spins. The ad scripts and trackers around it still are.
pub fn blocks(shared: &Shared, url: &str, source: &str, kind: &str) -> bool {
    if kind == "media" {
        return false;
    }
    let Ok(guard) = shared.read() else { return false };
    let Some(engine) = guard.as_ref() else { return false };
    Request::new(url, source, kind, "get").is_ok_and(|r| engine.check_network_request(&r).should_block())
}

/// CSS that hides the empty frames ads leave behind on this site.
#[cfg(windows)]
pub fn hide_css(shared: &Shared, url: &str) -> String {
    let Ok(guard) = shared.read() else { return String::new() };
    let Some(engine) = guard.as_ref() else { return String::new() };
    engine.url_cosmetic_resources(url).hide_selectors.iter().map(|s| format!("{s}{{display:none!important}}\n")).collect()
}

/// The same rules in the JSON form WebKit compiles, at most `max` of them.
#[cfg(target_os = "linux")]
pub fn webkit_json(text: &str, max: usize) -> Option<String> {
    let mut set = FilterSet::new(true);
    set.add_filter_list(text.into(), ParseOptions::default());
    let (mut rules, _) = set.into_content_blocking().ok()?;
    if rules.len() > max {
        // Exceptions come last and must survive, so the cut is taken before them.
        let keep = rules.iter().rposition(|r| r.action.typ != adblock::content_blocking::CbType::IgnorePreviousRules).map_or(0, |i| rules.len() - i - 1);
        let cut = rules.len() - max;
        let end = rules.len() - keep;
        rules.drain(end.saturating_sub(cut)..end);
    }
    let mut json = serde_json::to_value(&rules).ok()?;
    // Last, so it wins over every rule before it: nothing a video or audio element loads is blocked.
    json.as_array_mut()?.push(serde_json::json!({"trigger": {"url-filter": ".*", "resource-type": ["media"]}, "action": {"type": "ignore-previous-rules"}}));
    serde_json::to_string(&json).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_list_blocks_trackers_only() {
        let s: Shared = Arc::new(RwLock::new(Some(Engine::new_with_list_text(BUILT_IN))));
        assert!(blocks(&s, "https://www.google-analytics.com/analytics.js", "https://example.com/", "script"));
        assert!(!blocks(&s, "https://example.com/app.js", "https://example.com/", "script"));
        assert!(!blocks(&s, "https://doubleclick.net/", "https://doubleclick.net/", "document"));
        // A player's stream is never blocked, even from a listed host.
        assert!(!blocks(&s, "https://doubleclick.net/video.mp4", "https://example.com/", "media"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn webkit_rules() {
        let j = webkit_json(BUILT_IN, 1000).unwrap();
        assert!(j.contains("doubleclick") && j.contains("\"block\""));
        let v: serde_json::Value = serde_json::from_str(&j).unwrap();
        let last = v.as_array().unwrap().last().unwrap();
        assert_eq!(last["action"]["type"], "ignore-previous-rules");
        assert_eq!(last["trigger"]["resource-type"][0], "media");
    }
}
