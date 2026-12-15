//! The key of the own model's API, kept in the Credential Manager of Windows, never in a config file (own_model.rs
//! asks it).
use models::cred::{read, write};

/// Where the key of the own model is read and written: the Credential Manager of Windows in the program ([`System`]),
/// a fake one in tests (talk.rs Setup `keys`).
pub trait KeyStore: Send + Sync {
    fn read(&self, target: &str) -> Option<String>;
    fn write(&self, target: &str, user: &str, secret: &str) -> bool;
}

/// The Credential Manager of Windows. A test that reaches it fails, so no test reads or writes the person's keys.
pub struct System;

impl KeyStore for System {
    fn read(&self, target: &str) -> Option<String> {
        not_in_a_test();
        read(target)
    }
    fn write(&self, target: &str, user: &str, secret: &str) -> bool {
        not_in_a_test();
        write(target, user, secret)
    }
}

#[cfg(test)]
fn not_in_a_test() {
    panic!("a test reached the real Credential Manager: give it a secret::Fake");
}
#[cfg(not(test))]
fn not_in_a_test() {}

/// A store in memory for tests, counting its reads.
#[cfg(test)]
#[derive(Default)]
pub struct Fake {
    keys: std::sync::Mutex<std::collections::HashMap<String, String>>,
    reads: std::sync::atomic::AtomicUsize,
}

#[cfg(test)]
impl Fake {
    pub fn with(key: &str) -> Self {
        let fake = Self::default();
        fake.keys.lock().unwrap().insert(API_KEY.into(), key.into());
        fake
    }
    pub fn reads(&self) -> usize {
        self.reads.load(std::sync::atomic::Ordering::SeqCst)
    }
}

#[cfg(test)]
impl KeyStore for Fake {
    fn read(&self, target: &str) -> Option<String> {
        self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.keys.lock().unwrap().get(target).cloned()
    }
    fn write(&self, target: &str, _user: &str, secret: &str) -> bool {
        self.keys.lock().unwrap().insert(target.into(), secret.into());
        true
    }
}

/// Where the key of the own model is kept.
pub const API_KEY: &str = "Tutor/api-key";

/// The name a server's key is kept under: one of its own for each address, so a second own model never takes the
/// place of the first.
pub fn key_name(base_url: &str) -> String {
    format!("{API_KEY}/{}", base_url.trim().trim_end_matches('/'))
}

/// The key of a server of the own models: from the variable the config names (openai.api_key_env), else its own in
/// the store, else for the first server the one kept before there could be several (API_KEY).
pub fn server_key(openai: &serde_json::Value, base_url: &str, first: bool, store: &dyn KeyStore) -> Option<String> {
    let env = openai["api_key_env"].as_str().unwrap_or("OPENAI_API_KEY");
    std::env::var(env).ok().filter(|k| !k.trim().is_empty())
        .or_else(|| store.read(&key_name(base_url)))
        .or_else(|| first.then(|| store.read(API_KEY)).flatten())
}

/// The key of the own model that answers: the key of its server (openai.base_url).
pub fn api_key(openai: &serde_json::Value, store: &dyn KeyStore) -> Option<String> {
    server_key(openai, openai["base_url"].as_str().unwrap_or_default(), true, store)
}

#[cfg(test)]
mod tests {
    use super::KeyStore as _;

    /// No test reads or writes the person's keys: the Credential Manager of Windows answers a test with a failure.
    #[test]
    fn a_test_never_reaches_the_real_credential_manager() {
        assert!(std::panic::catch_unwind(|| super::System.read(super::API_KEY)).is_err(), "a read reached the real store");
        assert!(std::panic::catch_unwind(|| super::System.write("Tutor/test", "tutor", "x")).is_err(), "a write reached it");
    }

    #[test]
    fn the_key_comes_from_the_variable_first_and_else_from_the_store() {
        let store = super::Fake::with("sk-fake");
        let openai = serde_json::json!({"api_key_env": "DAIMO_TEST_NO_SUCH_VARIABLE"});
        assert_eq!(super::api_key(&openai, &store).as_deref(), Some("sk-fake"));
        assert_eq!(store.reads(), 2, "the key of its server first, then the one kept before");
        assert!(store.write(super::API_KEY, "tutor", "sk-new") && super::api_key(&openai, &store).as_deref() == Some("sk-new"));
        // each server its own key: a second one never takes the place of the first
        let second = "https://b.example/v1/";
        assert!(store.write(&super::key_name(second), "tutor", "sk-b"));
        assert_eq!(super::key_name(second), "Tutor/api-key/https://b.example/v1");
        assert_eq!(super::server_key(&openai, second, false, &store).as_deref(), Some("sk-b"));
        assert_eq!(super::server_key(&openai, "https://c.example/v1", false, &store), None, "no key of its own, not the first");
        assert_eq!(super::server_key(&openai, "https://c.example/v1", true, &store).as_deref(), Some("sk-new"), "the first keeps the key of before");
    }
}
