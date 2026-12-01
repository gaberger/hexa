//! The hook event log on disk (ADR-2611291405 §1, §6, §7): one JSON line per
//! hook decision in `hook-events.jsonl` under hexa's state directory
//! (`~/.hexa`, or `$HEXA_HOME`), rotated to `hook-events.<n>.jsonl`.
//!
//! The only writer of the file. The hooks reach it through
//! `hexa_exec::hook_events()`; `hexa insight hooks` and `hexa doctor` only
//! call [`HookEventStore::read`].

use hexa_core::ports::hook_events::{expired, rotation_due, HookEvent, HookEventStore};
use std::io::Write;
use std::path::{Path, PathBuf};

const LIVE: &str = "hook-events.jsonl";

/// The log in one directory.
pub struct FileHookEvents {
    dir: PathBuf,
}

impl FileHookEvents {
    /// The log in `dir`.
    pub fn at(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    fn live(&self) -> PathBuf {
        self.dir.join(LIVE)
    }

    /// The rotated files as `(n, path)`, highest `n` first.
    fn rotated(&self) -> Vec<(u32, PathBuf)> {
        let Ok(rd) = std::fs::read_dir(&self.dir) else { return Vec::new() };
        let mut out: Vec<(u32, PathBuf)> = rd
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                let n = name.strip_prefix("hook-events.")?.strip_suffix(".jsonl")?.parse::<u32>().ok()?;
                Some((n, e.path()))
            })
            .collect();
        out.sort_by_key(|e| std::cmp::Reverse(e.0));
        out
    }

    /// Remove rotated files past their age, shift the rest up by one, and
    /// move the live file to `hook-events.1.jsonl`.
    fn rotate(&self) -> Result<(), String> {
        let mut kept = Vec::new();
        for (n, p) in self.rotated() {
            let days = age_days(&p);
            if days.is_some_and(expired) {
                std::fs::remove_file(&p).map_err(|e| format!("{}: {e}", p.display()))?;
            } else {
                kept.push(n);
            }
        }
        for n in kept {
            let from = self.dir.join(format!("hook-events.{n}.jsonl"));
            let to = self.dir.join(format!("hook-events.{}.jsonl", n + 1));
            std::fs::rename(&from, &to).map_err(|e| format!("{}: {e}", from.display()))?;
        }
        let to = self.dir.join("hook-events.1.jsonl");
        std::fs::rename(self.live(), &to).map_err(|e| format!("{}: {e}", to.display()))
    }
}

/// Whole days since `p` was last modified, when that can be told.
fn age_days(p: &Path) -> Option<u64> {
    let modified = std::fs::metadata(p).ok()?.modified().ok()?;
    Some(modified.elapsed().ok()?.as_secs() / (24 * 3600))
}

impl HookEventStore for FileHookEvents {
    fn append(&self, event: &HookEvent) -> Result<(), String> {
        std::fs::create_dir_all(&self.dir).map_err(|e| format!("{}: {e}", self.dir.display()))?;
        let mut line = serde_json::to_string(event).map_err(|e| e.to_string())?;
        line.push('\n');
        let live = self.live();
        let len = std::fs::metadata(&live).map(|m| m.len()).unwrap_or(0);
        if live.is_file() && rotation_due(len, line.len() as u64) {
            self.rotate()?;
        }
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&live)
            .map_err(|e| format!("{}: {e}", live.display()))?;
        f.write_all(line.as_bytes()).map_err(|e| format!("{}: {e}", live.display()))
    }

    fn read(&self) -> Result<Vec<(String, String)>, String> {
        let mut files: Vec<PathBuf> = self.rotated().into_iter().map(|(_, p)| p).collect();
        files.push(self.live());
        let mut out = Vec::new();
        for p in files {
            match std::fs::read_to_string(&p) {
                Ok(text) => out.push((p.file_name().unwrap_or_default().to_string_lossy().into_owned(), text)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(format!("{}: {e}", p.display())),
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(n: u32) -> HookEvent {
        HookEvent {
            ts: "2026-12-01T00:00:00+00:00".into(),
            project: "/p".into(),
            session: format!("s{n}"),
            hook: "pre-tool".into(),
            rule: "none".into(),
            decision: "allowed".into(),
            tool: "Bash".into(),
            verbs: vec!["cargo test".into()],
            markers: vec![],
        }
    }

    #[test]
    fn appended_lines_read_back_in_order() {
        let d = tempfile::tempdir().unwrap();
        let s = FileHookEvents::at(d.path());
        assert!(s.read().unwrap().is_empty());
        s.append(&event(1)).unwrap();
        s.append(&event(2)).unwrap();
        let files = s.read().unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].1.lines().count(), 2);
    }

    #[test]
    fn rotation_shifts_older_files_up() {
        let d = tempfile::tempdir().unwrap();
        let s = FileHookEvents::at(d.path());
        std::fs::write(d.path().join("hook-events.1.jsonl"), "old\n").unwrap();
        std::fs::write(d.path().join(LIVE), "x\n").unwrap();
        s.rotate().unwrap();
        assert_eq!(std::fs::read_to_string(d.path().join("hook-events.2.jsonl")).unwrap(), "old\n");
        assert_eq!(std::fs::read_to_string(d.path().join("hook-events.1.jsonl")).unwrap(), "x\n");
        assert!(!d.path().join(LIVE).exists());
    }
}
