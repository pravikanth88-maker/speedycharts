//! Credentials in the OS keychain (Windows Credential Manager, macOS Keychain, the Linux
//! kernel keyring). Never in files, logs or the store.

use crate::Result;

const SERVICE: &str = "speedycharts";

pub const KITE_API_KEY: &str = "kite.api_key";
pub const KITE_API_SECRET: &str = "kite.api_secret";
/// The day's session (JSON: access token, user id, login time).
pub const KITE_SESSION: &str = "kite.session";

fn entry(name: &str) -> Result<keyring::Entry> {
    Ok(keyring::Entry::new(SERVICE, name)?)
}

pub fn get(name: &str) -> Result<Option<String>> {
    match entry(name)?.get_password() {
        Ok(v) => Ok(Some(v)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

pub fn set(name: &str, value: &str) -> Result<()> {
    Ok(entry(name)?.set_password(value)?)
}

pub fn delete(name: &str) -> Result<()> {
    match entry(name)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(e.into()),
    }
}
