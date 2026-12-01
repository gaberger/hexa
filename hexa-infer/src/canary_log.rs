//! The canary send record, `~/.hexa/canaries.jsonl` (ADR-2611291408 §4), and
//! the random bytes of a token.

use std::path::PathBuf;

use hexa_core::ports::canary::{CanaryRecord, TOKEN_BYTES};

use crate::ports::CanaryLog;

/// A JSON-lines file of canary sends.
pub struct FileCanaryLog {
    path: PathBuf,
}

impl FileCanaryLog {
    /// The log at `path`.
    pub fn at(path: PathBuf) -> Self {
        FileCanaryLog { path }
    }
}

impl CanaryLog for FileCanaryLog {
    fn append(&self, record: &CanaryRecord) -> Result<(), String> {
        use std::io::Write;
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        let line = serde_json::to_string(record).map_err(|e| e.to_string())?;
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .map_err(|e| format!("{}: {e}", self.path.display()))?;
        writeln!(f, "{line}").map_err(|e| format!("{}: {e}", self.path.display()))
    }

    fn find(&self, token: &str) -> Option<CanaryRecord> {
        let text = std::fs::read_to_string(&self.path).ok()?;
        hexa_core::ports::canary::find(&text, token)
    }
}

/// Fresh random bytes for a token, from the operating system's generator.
/// There is no fallback: a token from a clock or a counter could be guessed,
/// and a guessable canary proves nothing.
pub fn fresh_bytes() -> Result<[u8; TOKEN_BYTES], String> {
    use std::io::Read;
    let mut bytes = [0u8; TOKEN_BYTES];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .map_err(|e| format!("no random source for a canary token (/dev/urandom: {e})"))?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_appends_and_is_found_by_token() {
        let dir = tempfile::tempdir().unwrap();
        let log = FileCanaryLog::at(dir.path().join("sub/canaries.jsonl"));
        let r = |t: &str, e: &str| CanaryRecord {
            at: "2026-01-01T00:00:00Z".into(),
            endpoint: e.into(),
            model: "m".into(),
            token: t.into(),
            host: "h".into(),
        };
        log.append(&r("a", "e1")).unwrap();
        log.append(&r("b", "e2")).unwrap();
        assert_eq!(log.find("b").map(|r| r.endpoint), Some("e2".into()));
        assert_eq!(log.find("z"), None);
    }

    #[test]
    fn fresh_bytes_differ() {
        assert_ne!(fresh_bytes().unwrap(), fresh_bytes().unwrap());
    }
}
