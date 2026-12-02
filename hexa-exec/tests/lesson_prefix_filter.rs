//! The executor reads lessons and decisions, nothing else (ADR-2609151930 §5):
//! the memory it ranks for an edit's context is filtered to `lesson:` and
//! `adr:` keys first, so a `gap:` to file or a scratch note cannot take one
//! of the few places a lesson about the file should have.

use std::path::PathBuf;
use std::sync::Mutex;

use hexa_exec::ports::{MemoryScope, MemoryStore};

#[derive(Default)]
struct MemStore {
    entries: Mutex<Vec<(String, String)>>,
}

impl MemoryStore for MemStore {
    fn path(&self, _scope: MemoryScope) -> PathBuf {
        PathBuf::new()
    }
    fn put(&self, _scope: MemoryScope, key: &str, value: &str) -> Result<(), String> {
        let mut e = self.entries.lock().unwrap();
        e.retain(|(k, _)| k != key);
        e.push((key.to_string(), value.to_string()));
        Ok(())
    }
    fn get(&self, _scope: MemoryScope, key: &str) -> Option<String> {
        self.entries.lock().unwrap().iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
    }
    fn entries(&self, _scope: MemoryScope, limit: usize) -> Vec<(String, String)> {
        self.entries.lock().unwrap().iter().rev().take(limit).cloned().collect()
    }
    fn search(&self, _scope: MemoryScope, query: &str) -> Vec<(String, String)> {
        self.entries.lock().unwrap().iter().filter(|(k, v)| k.contains(query) || v.contains(query)).cloned().collect()
    }
    fn delete(&self, _scope: MemoryScope, key: &str) -> Result<bool, String> {
        let mut e = self.entries.lock().unwrap();
        let before = e.len();
        e.retain(|(k, _)| k != key);
        Ok(e.len() != before)
    }
}

fn store(entries: &[(&str, &str)]) -> MemStore {
    let s = MemStore::default();
    for (k, v) in entries {
        s.put(MemoryScope::Project, k, v).unwrap();
    }
    s
}

/// Only `lesson:` and `adr:` entries reach the ranking, newest first.
#[tokio::test]
async fn lesson_prefix_filter_keeps_lessons_and_decisions_only() {
    let s = store(&[
        ("lesson:trace", "trace consumers first"),
        ("gap:no-verb", "a verb is missing"),
        ("adr:ADR-1", "{\"title\":\"t\"}"),
        ("scratch", "a note"),
        ("bug:x", "a bug to file"),
    ]);
    let got: Vec<String> = hexa_exec::direct_exec::fetch_lessons(&s).await.into_iter().map(|(k, _)| k).collect();
    assert_eq!(got, vec!["adr:ADR-1".to_string(), "lesson:trace".to_string()]);
}

/// A key that only contains the prefix, or names it without the colon, is not
/// a lesson.
#[tokio::test]
async fn lesson_prefix_filter_matches_the_prefix_not_the_word() {
    let s = store(&[("old-lesson:x", "v"), ("lessons", "v"), ("adr", "v"), ("lesson:y", "v")]);
    let got: Vec<String> = hexa_exec::direct_exec::fetch_lessons(&s).await.into_iter().map(|(k, _)| k).collect();
    assert_eq!(got, vec!["lesson:y".to_string()]);
}
