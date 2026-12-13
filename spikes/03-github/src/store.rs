//! Secrets live in the macOS keychain (service `camilla-gh-spike`); the
//! non-secret app and repo facts live in `out/state.json` (DEC-3, 04 M2).
//! The PEM and webhook secret are never stored: the caller zeroizes them.

use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use std::fs;

use crate::log;

const SERVICE: &str = "camilla-gh-spike";

pub fn put(name: &str, value: &SecretString) -> Result<(), String> {
    keyring::Entry::new(SERVICE, name)
        .and_then(|e| e.set_password(value.expose_secret()))
        .map_err(|e| format!("keychain write {name}: {e}"))
}

pub fn get(name: &str) -> Result<SecretString, String> {
    keyring::Entry::new(SERVICE, name)
        .and_then(|e| e.get_password())
        .map(SecretString::from)
        .map_err(|e| format!("keychain read {name}: {e}"))
}

pub fn delete(name: &str) {
    if let Ok(e) = keyring::Entry::new(SERVICE, name) {
        let _ = e.delete_credential();
    }
}

/// Non-secret facts shared between runs.
#[derive(Default, Serialize, Deserialize)]
pub struct State {
    pub app_id: Option<u64>,
    pub app_slug: Option<String>,
    pub client_id: Option<String>,
    pub app_owner: Option<String>,
    pub user_login: Option<String>,
    pub user_id: Option<u64>,
    /// Unix seconds when the stored access token expires.
    pub access_expires_at: Option<u64>,
    pub refresh_expires_at: Option<u64>,
    pub installation_id: Option<u64>,
    pub repo: Option<String>,
}

impl State {
    pub fn load() -> State {
        fs::read_to_string(log::out_dir().join("state.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        let s = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        fs::write(log::out_dir().join("state.json"), s).map_err(|e| e.to_string())
    }
}
