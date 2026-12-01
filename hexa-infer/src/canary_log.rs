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
    fn append(&self, _record: &CanaryRecord) -> Result<(), String> {
        let _ = &self.path;
        Err("canary: not built".into())
    }
    fn find(&self, _token: &str) -> Option<CanaryRecord> {
        None
    }
}

/// Fresh random bytes for a token, from the operating system.
pub fn fresh_bytes() -> Result<[u8; TOKEN_BYTES], String> {
    Err("canary: not built".into())
}
