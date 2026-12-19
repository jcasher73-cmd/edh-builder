//! The one place that talks HTTP, on the desktop and in a browser.
//!
//! Every request goes through `throttle`, which keeps a separate queue per
//! kind of server, each with its own spacing (`gap_for`):
//! - Scryfall's search-like endpoints (`/cards/search`, `/cards/collection`,
//!   `/cards/named`, `/cards/random`): at most 2 a second, Scryfall's hard
//!   limit (docs/api/rate-limits, checked 2026-11-29). Going faster gets
//!   HTTP 429 and a while blocked, which hid categories and prices.
//! - The rest of api.scryfall.com: 10 a second.
//! - EDHREC (no published rules): 10 a second, in its own queue, so it
//!   doesn't wait behind Scryfall.
//! - Anything else (card images on cards.scryfall.io, which has no limit;
//!   the stores' price lists): not throttled.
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

/// Which queue a request waits in, and how far apart that queue's
/// requests are. `None`: not throttled.
fn gap_for(url: &str) -> Option<(usize, Duration)> {
    let host_and_path = url.split("://").nth(1).unwrap_or(url);
    if let Some(path) = host_and_path.strip_prefix("api.scryfall.com") {
        let slow = ["/cards/search", "/cards/collection", "/cards/named", "/cards/random"];
        if slow.iter().any(|p| path.starts_with(p)) {
            // 2 a second, with a little to spare for clock jitter.
            return Some((0, Duration::from_millis(550)));
        }
        return Some((1, Duration::from_millis(100)));
    }
    if host_and_path.starts_with("json.edhrec.com") {
        return Some((2, Duration::from_millis(100)));
    }
    None
}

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

/// Waits for this request's turn in its queue (see `gap_for`).
async fn throttle(url: &str) {
    static NEXT: Mutex<[Option<Instant>; 3]> = Mutex::new([None; 3]);
    let Some((queue, gap)) = gap_for(url) else { return };
    // Book this request's slot, then wait for it outside the lock.
    let wait = {
        let mut next = NEXT.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let now = Instant::now();
        let slot = next[queue].map_or(now, |t| t.max(now));
        next[queue] = Some(slot + gap);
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
    throttle(url).await;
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
    throttle(url).await;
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
    throttle(url).await;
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

/// A request to EDH Builder's own server (`api/`, beside the app). In the
/// browser it goes to the same site, so the sign-in cookie goes with it.
/// `body`: POST it as JSON (with the `X-EDH` header the server requires on
/// anything that changes something); `None`: GET. A non-2xx reply is an
/// error carrying the server's own explanation.
pub async fn api(query: &str, body: Option<&serde_json::Value>) -> Result<serde_json::Value, String> {
    #[cfg(target_arch = "wasm32")]
    let url = format!("api/?{query}");
    #[cfg(not(target_arch = "wasm32"))]
    let url = format!("https://mtgjim.com/edh/api/?{query}");
    let (status, bytes) = {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let req = agent().request(if body.is_some() { "POST" } else { "GET" }, &url).set("Accept", "application/json");
            let result = match body {
                Some(b) => req.set("X-EDH", "1").send_json(b),
                None => req.call(),
            };
            let resp = match result {
                Ok(r) | Err(ureq::Error::Status(_, r)) => r,
                Err(e) => return Err(e.to_string()),
            };
            let status = resp.status();
            let mut bytes = Vec::new();
            std::io::Read::read_to_end(&mut resp.into_reader(), &mut bytes).map_err(|e| e.to_string())?;
            (status, bytes)
        }
        #[cfg(target_arch = "wasm32")]
        {
            let mut req = match body {
                Some(b) => {
                    let mut r = ehttp::Request::post(&url, serde_json::to_vec(b).map_err(|e| e.to_string())?);
                    r.headers.insert("Content-Type", "application/json");
                    r.headers.insert("X-EDH", "1");
                    r
                }
                None => ehttp::Request::get(&url),
            };
            req.headers.insert("Accept", "application/json");
            let resp = ehttp::fetch_async(req).await.map_err(|e| format!("couldn't reach the server: {e}"))?;
            (resp.status, resp.bytes)
        }
    };
    let value: serde_json::Value = serde_json::from_slice(&bytes)
        .map_err(|_| format!("the server gave an unexpected reply (HTTP {status})"))?;
    if !(200..300).contains(&status) {
        let msg = value.get("error").and_then(|e| e.as_str()).unwrap_or("the server refused");
        return Err(msg.to_string());
    }
    Ok(value)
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

    /// The blocking callers below share the async throttle's queues.
    fn throttle_blocking(url: &str) {
        pollster::block_on(super::throttle(url));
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
        throttle_blocking(url);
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
            throttle_blocking(url);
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
    use super::gap_for;
    use std::time::Duration;

    #[test]
    fn queues_and_gaps() {
        let slow = Some((0, Duration::from_millis(550)));
        assert_eq!(gap_for("https://api.scryfall.com/cards/search?q=x"), slow);
        assert_eq!(gap_for("https://api.scryfall.com/cards/collection"), slow);
        assert_eq!(gap_for("https://api.scryfall.com/cards/named?exact=Forest&format=image"), slow);
        assert_eq!(gap_for("https://api.scryfall.com/cards/random?q=x"), slow);
        assert_eq!(gap_for("https://api.scryfall.com/cards/abc-123"), Some((1, Duration::from_millis(100))));
        assert_eq!(gap_for("https://json.edhrec.com/pages/tags.json"), Some((2, Duration::from_millis(100))));
        assert_eq!(gap_for("https://cards.scryfall.io/normal/front/a/b/x.jpg"), None, "images aren't limited");
    }

    /// Three searches in a row are spaced at least 550 ms apart, while a
    /// request in another queue in the same moment doesn't wait behind them.
    /// (A card lookup, not EDHREC: every `App::new` in the page-layout tests
    /// asks EDHREC for its themes, and those can queue up at the same time.)
    #[test]
    fn throttle_spaces_each_queue() {
        let search = "https://api.scryfall.com/cards/search?q=t";
        let start = web_time::Instant::now();
        for _ in 0..3 {
            pollster::block_on(super::throttle(search));
        }
        let searches = start.elapsed();
        assert!(searches >= Duration::from_millis(1100), "{searches:?}");
        let before = web_time::Instant::now();
        pollster::block_on(super::throttle("https://api.scryfall.com/cards/abc-123"));
        assert!(before.elapsed() < Duration::from_millis(50), "a card lookup waited {:?}", before.elapsed());
    }
}
