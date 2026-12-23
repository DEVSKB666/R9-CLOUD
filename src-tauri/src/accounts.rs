//! The accounts this computer has signed in with, for the one-tap list on the
//! sign-in screen. Only what that list shows is kept — email, name, avatar URL,
//! last sign-in — and never a token: tokens live in the OS keychain, and
//! choosing an account here only pre-fills the email for a fresh Google sign-in.

use r9_cloud_library::Library;
use serde_json::{json, Value};

const KEY: &str = "known_accounts";
const MAX: usize = 8;

fn load(library: &Library) -> Vec<Value> {
    library
        .get_value(KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<Vec<Value>>(&raw).ok())
        .unwrap_or_default()
}

fn save(library: &Library, list: &[Value]) -> anyhow::Result<()> {
    library.set_value(KEY, &serde_json::to_string(list)?)?;
    Ok(())
}

fn without(list: Vec<Value>, email: &str) -> Vec<Value> {
    list.into_iter()
        .filter(|a| !a["email"].as_str().is_some_and(|e| e.eq_ignore_ascii_case(email)))
        .collect()
}

/// Record a confirmed sign-in at the top of the list, de-duplicated by email.
/// A session that is not authenticated, or carries no email, changes nothing.
pub fn remember(library: &Library, session: &Value) -> anyhow::Result<()> {
    if session["authenticated"] != Value::Bool(true) {
        return Ok(());
    }
    let Some(email) = session["email"].as_str().filter(|e| !e.is_empty()) else {
        return Ok(());
    };
    let mut list = without(load(library), email);
    list.insert(
        0,
        json!({
            "email": email,
            "name": session["name"].as_str().unwrap_or_default(),
            "picture": session["picture"].as_str().unwrap_or_default(),
            "lastLogin": chrono::Utc::now().timestamp_millis(),
        }),
    );
    list.truncate(MAX);
    save(library, &list)
}

/// The remembered accounts, newest first.
pub fn list(library: &Library) -> Vec<Value> {
    load(library)
}

/// Drop one account from the list (the "forget" control on a card).
pub fn forget(library: &Library, email: &str) -> anyhow::Result<()> {
    let list = without(load(library), email);
    save(library, &list)
}

#[cfg(test)]
mod tests {
    use super::*;
    use r9_cloud_library::LibraryConfig;

    fn library() -> (tempfile::TempDir, Library) {
        let t = tempfile::tempdir().unwrap();
        let library = Library::open(LibraryConfig {
            data_dir: t.path().join("data"),
            music_dir: t.path().join("music"),
            min_free_bytes: 0,
        })
        .unwrap();
        (t, library)
    }

    fn signed_in(email: &str, name: &str) -> Value {
        json!({"authenticated": true, "email": email, "name": name, "picture": "https://lh3.googleusercontent.com/a/x"})
    }

    #[test]
    fn newest_sign_in_comes_first_without_duplicating_an_account() {
        let (_t, library) = library();
        remember(&library, &signed_in("a@gmail.com", "A")).unwrap();
        remember(&library, &signed_in("b@gmail.com", "B")).unwrap();
        remember(&library, &signed_in("a@gmail.com", "A2")).unwrap();
        let list = list(&library);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0]["email"], "a@gmail.com");
        assert_eq!(list[0]["name"], "A2", "the name is refreshed");
        assert_eq!(list[1]["email"], "b@gmail.com");
    }

    #[test]
    fn a_guest_or_tokenless_session_is_not_recorded() {
        let (_t, library) = library();
        remember(&library, &json!({"authenticated": false, "email": "x@gmail.com"})).unwrap();
        remember(&library, &json!({"authenticated": true})).unwrap();
        assert!(list(&library).is_empty());
    }

    #[test]
    fn forget_removes_only_the_named_account() {
        let (_t, library) = library();
        remember(&library, &signed_in("a@gmail.com", "A")).unwrap();
        remember(&library, &signed_in("b@gmail.com", "B")).unwrap();
        forget(&library, "A@Gmail.com").unwrap();
        let list = list(&library);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0]["email"], "b@gmail.com");
    }
}
