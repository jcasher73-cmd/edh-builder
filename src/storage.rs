//! Small things the app keeps between runs: decks, settings, price-list
//! caches. Each is a key like `decks/atraxa-praetors-voice.json`.
//! - Desktop: a file at that path under `%APPDATA%\EDH Builder\`, written
//!   to a temporary file first and renamed, so a crash mid-write can't leave
//!   half a file.
//! - Browser: the browser's local storage for this site, under
//!   `edh-builder/<key>`. Per device and per browser, and cleared if the user
//!   clears the site's data; shared decks live on the server instead.

pub fn read(key: &str) -> Option<Vec<u8>> {
    imp::read(key)
}

pub fn write(key: &str, data: &[u8]) -> Result<(), String> {
    imp::write(key, data)
}

pub fn remove(key: &str) {
    imp::remove(key)
}

/// The keys directly inside a folder-like prefix ("decks/"), sorted.
pub fn keys(prefix: &str) -> Vec<String> {
    let mut k = imp::keys(prefix);
    k.sort();
    k
}

/// Where the desktop app keeps its files (`%APPDATA%\EDH Builder`).
#[cfg(not(target_arch = "wasm32"))]
pub fn app_dir() -> std::path::PathBuf {
    let base = std::env::var_os("APPDATA").map(std::path::PathBuf::from).unwrap_or_else(|| ".".into());
    base.join("EDH Builder")
}

#[cfg(not(target_arch = "wasm32"))]
mod imp {
    use std::path::PathBuf;

    fn path(key: &str) -> PathBuf {
        key.split('/').fold(super::app_dir(), |p, part| p.join(part))
    }

    pub fn read(key: &str) -> Option<Vec<u8>> {
        std::fs::read(path(key)).ok()
    }

    pub fn write(key: &str, data: &[u8]) -> Result<(), String> {
        let path = path(key);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("couldn't make {}: {e}", dir.display()))?;
        }
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, data).map_err(|e| format!("couldn't save {}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, &path).map_err(|e| format!("couldn't save {}: {e}", path.display()))
    }

    pub fn remove(key: &str) {
        let _ = std::fs::remove_file(path(key));
    }

    pub fn keys(prefix: &str) -> Vec<String> {
        let Ok(dir) = std::fs::read_dir(path(prefix.trim_end_matches('/'))) else { return Vec::new() };
        dir.filter_map(|e| e.ok()?.file_name().into_string().ok()).map(|n| format!("{prefix}{n}")).collect()
    }
}

#[cfg(target_arch = "wasm32")]
mod imp {
    fn local_storage() -> Option<eframe::web_sys::Storage> {
        eframe::web_sys::window()?.local_storage().ok()?
    }

    fn full_key(key: &str) -> String {
        format!("edh-builder/{key}")
    }

    pub fn read(key: &str) -> Option<Vec<u8>> {
        local_storage()?.get_item(&full_key(key)).ok()?.map(String::into_bytes)
    }

    /// Local storage holds text, and about 5 MB per site in total.
    pub fn write(key: &str, data: &[u8]) -> Result<(), String> {
        let text = std::str::from_utf8(data).map_err(|e| e.to_string())?;
        let storage = local_storage().ok_or("this browser has no local storage")?;
        storage
            .set_item(&full_key(key), text)
            .map_err(|_| "the browser's storage for this site is full or switched off".to_string())
    }

    pub fn remove(key: &str) {
        if let Some(s) = local_storage() {
            let _ = s.remove_item(&full_key(key));
        }
    }

    pub fn keys(prefix: &str) -> Vec<String> {
        let Some(s) = local_storage() else { return Vec::new() };
        let full = full_key(prefix);
        let n = s.length().unwrap_or(0);
        (0..n)
            .filter_map(|i| s.key(i).ok()?)
            .filter_map(|k| k.strip_prefix(&full).filter(|rest| !rest.contains('/')).map(|rest| format!("{prefix}{rest}")))
            .collect()
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    #[test]
    fn keys_become_nested_paths() {
        let p = super::imp::read("definitely/not/there.json");
        assert!(p.is_none());
        let dir = super::app_dir();
        assert!(dir.ends_with("EDH Builder"));
    }

    /// Writes and reads back a key in the real app folder, then removes it.
    #[test]
    fn round_trip() {
        let key = "selftest-storage/round-trip.json";
        super::write(key, br#"{"ok":true}"#).unwrap();
        assert_eq!(super::read(key).as_deref(), Some(&br#"{"ok":true}"#[..]));
        assert_eq!(super::keys("selftest-storage/"), ["selftest-storage/round-trip.json"]);
        super::remove(key);
        assert!(super::read(key).is_none());
        let dir = super::app_dir().join("selftest-storage");
        assert!(!dir.join("round-trip.tmp").exists(), "temporary file renamed away");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
