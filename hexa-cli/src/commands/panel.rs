//! `hexa panel`: the panel's HTML view, served on localhost (ADR-2612051106).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use hexa_core::ports::panel::{PanelClock, PanelSource};

/// What a server is made of: where it reads, what time it is, how often it looks.
pub struct PanelDeps {
    pub project: PathBuf,
    pub source: Arc<dyn PanelSource>,
    pub clock: Arc<dyn PanelClock>,
    /// The hexa binary an action runs.
    pub hexa: PathBuf,
    /// How often a connected page is sent a new state with nothing changed.
    pub refresh: Duration,
    /// How often the server looks for a change, and at the clock.
    pub poll: Duration,
    /// How long the server stays up with no page connected, by the clock.
    pub idle_ms: u64,
    /// The port to bind on 127.0.0.1; 0 takes a free one.
    pub port: u16,
    /// Where the running server is put on record, for `open` and a second `serve`.
    pub record: Option<PathBuf>,
}

impl PanelDeps {
    pub fn new(project: PathBuf, source: Arc<dyn PanelSource>, clock: Arc<dyn PanelClock>) -> Self {
        PanelDeps {
            project,
            source,
            clock,
            hexa: std::env::current_exe().unwrap_or_else(|_| PathBuf::from("hexa")),
            refresh: Duration::from_secs(10),
            poll: Duration::from_millis(500),
            idle_ms: 30 * 60 * 1000,
            port: 0,
            record: None,
        }
    }
}

/// A server that is up.
pub struct PanelHandle {
    pub url: String,
    pub port: u16,
    pub token: String,
}

impl PanelHandle {
    /// Ask the server to stop.
    pub fn stop(&self) {
        todo!("ADR-2612051106")
    }

    /// Resolves when the server has exited and its port is free.
    pub async fn wait(self) -> anyhow::Result<()> {
        todo!("ADR-2612051106")
    }
}

/// Bind 127.0.0.1 and serve the page.
pub async fn start(_deps: PanelDeps) -> anyhow::Result<PanelHandle> {
    todo!("ADR-2612051106")
}
