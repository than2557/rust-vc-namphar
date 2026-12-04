//! Tauri commands backing `src/services/secureStorage.ts`. Credentials (the
//! refresh token) are stored in the OS keychain - Windows Credential Manager
//! or the Linux Secret Service - via the `keyring` crate, never in
//! localStorage/sessionStorage, which the React side never touches directly.

use keyring::Entry;

const SERVICE: &str = "com.namphar-vc.desktop";

fn entry_for(key: &str) -> Result<Entry, String> {
    Entry::new(SERVICE, key).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn store_secret(key: String, value: String) -> Result<(), String> {
    entry_for(&key)?
        .set_password(&value)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn load_secret(key: String) -> Result<Option<String>, String> {
    match entry_for(&key)?.get_password() {
        Ok(password) => Ok(Some(password)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

#[tauri::command]
pub fn delete_secret(key: String) -> Result<(), String> {
    match entry_for(&key)?.delete_credential() {
        Ok(()) => Ok(()),
        Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}
