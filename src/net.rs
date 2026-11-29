//! The one place that talks HTTP, on the desktop and in a browser.
//!
//! Scryfall asks clients for 50-100 ms between requests and a descriptive
//! User-Agent; EDHREC publishes no rules, so we treat it just as politely.
//! Every request goes through `throttle`.
//!
//! The lookups the deck builder makes (`get_json`, `post_json`) are `async`
//! so the same code runs in both places, started with `spawn`:
//! - Desktop: each task gets its own background thread and the request
//!   itself is a plain blocking `ureq` call (with a 20 s limit), exactly as
//!   before the web version existed.
//! - Browser: the request goes through the browser's `fetch` (via `ehttp`),
//!   which never blocks, and waits use browser timers.
//!
//! `send_json` (the Mana Pool seller API, with your login) and `get_big_json`
//! (68 MB store price lists) are desktop-only.

use serde::de::DeserializeOwned;
use std::sync::Mutex;
use std::time::Duration;
use web_time::Instant;

const MIN_GAP: Duration = Duration::from_millis(100);

/// Runs a task in the background; it reports back through a channel.
#[cfg(not(target_arch = "wasm32"))]
pub fn spawn(task: impl std::future::Future<Output = ()> + Send + 'static) {
    std::thread::spawn(move || pollster::block_on(task));
}

/// Runs a task in the background; it reports back through a channel.
#[cfg(target_arch = "wasm32")]
pub fn spawn(task: impl std::future::Future<Output = ()> + 'static) {
    wasm_bindgen_futures::spawn_local(task);
}

/// Waits until at least `MIN_GAP` has passed since the last request.
async fn throttle() {
    static NEXT: Mutex<Option<Instant>> = Mutex::new(None);
    // Book this request's slot, then wait for it outside the lock.
    let wait = {
        let mut next = NEXT.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let now = Instant::now();
        let slot = next.map_or(now, |t| t.max(now));
        *next = Some(slot + MIN_GAP);
        slot - now
    };
    if !wait.is_zero() {
        sleep(wait).await;
    }
}

#[cfg(not(target_arch = "wasm32"))]
async fn sleep(d: Duration) {
    // Each desktop task has its own thread, so blocking it is fine.
    std::thread::sleep(d);
}

#[cfg(target_arch = "wasm32")]
async fn sleep(d: Duration) {
    gloo_timers::future::sleep(d).await;
}

/// Fetch and decode JSON. `Ok(None)` means "the server says there's nothing
/// here": Scryfall answers 404 to a search with no results, and EDHREC answers
/// 403 for a commander it has no page for. Neither is an error to the user.
pub async fn get_json<T: DeserializeOwned>(url: &str) -> Result<Option<T>, String> {
    throttle().await;
    #[cfg(not(target_arch = "wasm32"))]
    {
        match agent().get(url).set("Accept", "application/json").call() {
            Ok(resp) => resp.into_json::<T>().map(Some).map_err(|e| format!("couldn't read the reply: {e}")),
            Err(ureq::Error::Status(404 | 403, _)) => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }
    #[cfg(target_arch = "wasm32")]
    {
        let mut req = ehttp::Request::get(url);
        req.headers.insert("Accept", "application/json");
        let resp = ehttp::fetch_async(req).await?;
        match resp.status {
            404 | 403 => Ok(None),
            _ if !resp.ok => Err(format!("HTTP {} {}", resp.status, resp.status_text)),
            _ => serde_json::from_slice(&resp.bytes).map(Some).map_err(|e| format!("couldn't read the reply: {e}")),
        }
    }
}

/// Fetch a file's raw bytes (card images for the deck picture).
pub async fn get_bytes(url: &str) -> Result<Vec<u8>, String> {
    throttle().await;
    #[cfg(not(target_arch = "wasm32"))]
    {
        let resp = agent().get(url).call().map_err(|e| e.to_string())?;
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut resp.into_reader(), &mut bytes).map_err(|e| e.to_string())?;
        Ok(bytes)
    }
    #[cfg(target_arch = "wasm32")]
    {
        let resp = ehttp::fetch_async(ehttp::Request::get(url)).await?;
        if !resp.ok {
            return Err(format!("HTTP {} {}", resp.status, resp.status_text));
        }
        Ok(resp.bytes)
    }
}

/// POST a JSON body and decode the JSON reply (Scryfall's `/cards/collection`).
pub async fn post_json<T: DeserializeOwned>(url: &str, body: &serde_json::Value) -> Result<T, String> {
    throttle().await;
    #[cfg(not(target_arch = "wasm32"))]
    {
        agent()
            .post(url)
            .set("Accept", "application/json")
            .send_json(body)
            .map_err(|e| e.to_string())?
            .into_json::<T>()
            .map_err(|e| format!("couldn't read the reply: {e}"))
    }
    #[cfg(target_arch = "wasm32")]
    {
        let bytes = serde_json::to_vec(body).map_err(|e| e.to_string())?;
        let mut req = ehttp::Request::post(url, bytes);
        req.headers.insert("Accept", "application/json");
        req.headers.insert("Content-Type", "application/json");
        let resp = ehttp::fetch_async(req).await?;
        if !resp.ok {
            return Err(format!("HTTP {} {}", resp.status, resp.status_text));
        }
        serde_json::from_slice(&resp.bytes).map_err(|e| format!("couldn't read the reply: {e}"))
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub use desktop::*;

#[cfg(not(target_arch = "wasm32"))]
mod desktop {
    use serde::de::DeserializeOwned;
    use std::sync::OnceLock;
    use std::time::Duration;

    pub(super) fn agent() -> &'static ureq::Agent {
        static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
        AGENT.get_or_init(|| {
            ureq::AgentBuilder::new()
                .user_agent("edh-builder/0.1")
                .timeout(Duration::from_secs(20))
                .build()
        })
    }

    /// The blocking callers below share the async throttle's spacing.
    fn throttle_blocking() {
        pollster::block_on(super::throttle());
    }

    /// For whole-catalogue price lists (Mana Pool, Card Kingdom: about 68 MB
    /// each, 17-24 s to download on 2026-11-29), which `agent`'s 20 s limit
    /// would cut off.
    pub fn get_big_json<T: DeserializeOwned>(url: &str) -> Result<T, String> {
        static BIG: OnceLock<ureq::Agent> = OnceLock::new();
        let agent = BIG.get_or_init(|| {
            ureq::AgentBuilder::new()
                .user_agent("edh-builder/0.1")
                .timeout(Duration::from_secs(300))
                .build()
        });
        throttle_blocking();
        agent
            .get(url)
            .set("Accept", "application/json")
            .call()
            .map_err(|e| e.to_string())?
            .into_json::<T>()
            .map_err(|e| format!("couldn't read the price list: {e}"))
    }

    /// A request that carries headers and maybe a JSON body, for APIs that
    /// need a login (Mana Pool). Unlike `get_json`, every non-2xx status is an
    /// error, because here a 403 means "your token is wrong", not "nothing
    /// here".
    ///
    /// A 429 (rate limited) is retried up to three times, waiting as long as
    /// the server's `Retry-After` asks (capped at 30 s so the app never looks
    /// hung).
    pub fn send_json<T: DeserializeOwned>(
        method: &str,
        url: &str,
        headers: &[(&str, &str)],
        body: Option<&serde_json::Value>,
    ) -> Result<T, HttpError> {
        let mut attempt = 0;
        loop {
            throttle_blocking();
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
}

#[cfg(test)]
mod tests {
    /// Three requests in a row are spaced at least `MIN_GAP` apart.
    #[test]
    fn throttle_spaces_requests() {
        let start = web_time::Instant::now();
        for _ in 0..3 {
            pollster::block_on(super::throttle());
        }
        assert!(start.elapsed() >= super::MIN_GAP * 2, "{:?}", start.elapsed());
    }
}
