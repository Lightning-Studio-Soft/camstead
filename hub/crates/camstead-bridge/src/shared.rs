//! One server per address and login, shared by its cameras (one session,
//! one event feed). Held weakly: a server lives while a camera holds it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};

pub struct Shared<T> {
    map: Mutex<HashMap<String, Weak<T>>>,
}

impl<T> Default for Shared<T> {
    fn default() -> Self {
        Self {
            map: Mutex::new(HashMap::new()),
        }
    }
}

impl<T> Shared<T> {
    pub fn get(&self, key: &str) -> Option<Arc<T>> {
        let mut map = self.map.lock().expect("poisoned");
        map.retain(|_, s| s.strong_count() > 0);
        map.get(key).and_then(Weak::upgrade)
    }

    /// `make()` for `key`, unless one is there.
    pub fn get_or_insert_with(&self, key: &str, make: impl FnOnce() -> T) -> Arc<T> {
        let mut map = self.map.lock().expect("poisoned");
        if let Some(existing) = map.get(key).and_then(Weak::upgrade) {
            return existing;
        }
        let made = Arc::new(make());
        map.insert(key.to_string(), Arc::downgrade(&made));
        made
    }

    /// Servers some camera still holds (tests).
    pub fn live(&self) -> usize {
        self.map.lock().expect("poisoned").values().filter(|s| s.strong_count() > 0).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_lives_while_a_camera_holds_it() {
        let s: Shared<String> = Shared::default();
        let a = s.get_or_insert_with("k", || "one".into());
        let b = s.get_or_insert_with("k", || "two".into());
        assert!(Arc::ptr_eq(&a, &b) && *b == "one");
        assert_eq!(s.live(), 1);
        drop((a, b));
        assert!(s.get("k").is_none());
        assert_eq!(*s.get_or_insert_with("k", || "three".into()), "three");
    }
}
