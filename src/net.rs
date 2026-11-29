//! The one place that talks HTTP.
//!
//! Scryfall asks clients for 50-100 ms between requests and a descriptive
//! User-Agent; EDHREC publishes no rules, so we treat it just as politely.
//! Every request goes through `throttle`, whichever background thread sends it.

use serde::de::DeserializeOwned;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const MIN_GAP: Duration = Duration::from_millis(100);

fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::AgentBuilder::new()
            .user_agent("edh-builder/0.1")
            .timeout(Duration::from_secs(20))
            .build()
    })
}

fn throttle() {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(t) = *last {
        let since = t.elapsed();
        if since < MIN_GAP {
            std::thread::sleep(MIN_GAP - since);
        }
    }
    *last = Some(Instant::now());
}

/// Fetch and decode JSON. `Ok(None)` means "the server says there's nothing
/// here": Scryfall answers 404 to a search with no results, and EDHREC answers
/// 403 for a commander it has no page for. Neither is an error to the user.
pub fn get_json<T: DeserializeOwned>(url: &str) -> Result<Option<T>, String> {
    throttle();
    match agent().get(url).set("Accept", "application/json").call() {
        Ok(resp) => resp
            .into_json::<T>()
            .map(Some)
            .map_err(|e| format!("couldn't read the reply: {e}")),
        Err(ureq::Error::Status(404 | 403, _)) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// For whole-catalogue price lists (Mana Pool, Card Kingdom: about 68 MB
/// each, 17-24 s to download on 2026-11-29), which `agent`'s 20 s limit would
/// cut off.
pub fn get_big_json<T: DeserializeOwned>(url: &str) -> Result<T, String> {
    static BIG: OnceLock<ureq::Agent> = OnceLock::new();
    let agent = BIG.get_or_init(|| {
        ureq::AgentBuilder::new()
            .user_agent("edh-builder/0.1")
            .timeout(Duration::from_secs(300))
            .build()
    });
    throttle();
    agent
        .get(url)
        .set("Accept", "application/json")
        .call()
        .map_err(|e| e.to_string())?
        .into_json::<T>()
        .map_err(|e| format!("couldn't read the price list: {e}"))
}

/// A request that carries headers and maybe a JSON body, for APIs that need a
/// login (Mana Pool). Unlike `get_json`, every non-2xx status is an error,
/// because here a 403 means "your token is wrong", not "nothing here".
///
/// A 429 (rate limited) is retried up to three times, waiting as long as the
/// server's `Retry-After` asks (capped at 30 s so the app never looks hung).
pub fn send_json<T: DeserializeOwned>(
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: Option<&serde_json::Value>,
) -> Result<T, HttpError> {
    let mut attempt = 0;
    loop {
        throttle();
        let mut req = agent().request(method, url).set("Accept", "application/json");
        for (k, v) in headers {
            req = req.set(k, v);
        }
        let result = match body {
            Some(b) => req.send_json(b),
            None => req.call(),
        };
        match result {
            Ok(resp) => {
                return resp
                    .into_json::<T>()
                    .map_err(|e| HttpError { status: None, message: format!("couldn't read the reply: {e}") })
            }
            Err(ureq::Error::Status(429, resp)) if attempt < 3 => {
                attempt += 1;
                let wait = resp.header("Retry-After").and_then(|s| s.trim().parse::<u64>().ok()).unwrap_or(2);
                std::thread::sleep(Duration::from_secs(wait.clamp(1, 30)));
            }
            Err(ureq::Error::Status(code, resp)) => {
                // APIs usually explain themselves in the body; keep that text.
                let text = resp.into_string().unwrap_or_default();
                let message = serde_json::from_str::<serde_json::Value>(&text)
                    .ok()
                    .and_then(|v| {
                        let msg = v.get("message")?.as_str()?.to_string();
                        let details: Vec<String> = v
                            .get("details")
                            .and_then(|d| d.as_array())
                            .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
                            .unwrap_or_default();
                        Some(if details.is_empty() { msg } else { format!("{msg}: {}", details.join("; ")) })
                    })
                    .unwrap_or_else(|| if text.is_empty() { format!("HTTP {code}") } else { text });
                return Err(HttpError { status: Some(code), message });
            }
            Err(e) => return Err(HttpError { status: None, message: e.to_string() }),
        }
    }
}

#[derive(Debug)]
pub struct HttpError {
    /// None when the request never got an HTTP answer (offline, timeout).
    pub status: Option<u16>,
    pub message: String,
}
