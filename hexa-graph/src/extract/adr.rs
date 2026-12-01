//! ADR extraction (ADR-2611291407 §1, §2): an ADR file's id, status, numbered
//! decisions and the ADR ids it cites.
//!
//! The reading of decisions is the domain's (`hexa_core`'s `adr_decisions`),
//! shared with the board and the spec author; this adapter only names the
//! file it came from. Whether a named path exists is the builder's question.

use hexa_core::ports::adr_decisions::{adr_id_of, cited_adrs, decisions_of, status_of, DecisionRef};

/// One ADR, read.
#[derive(Debug, Clone)]
pub struct AdrExtract {
    /// `ADR-2611291407`.
    pub id: String,
    /// Lower case, from the `**Status:**` line.
    pub status: String,
    pub decisions: Vec<DecisionRef>,
    /// The other ADR ids the file names, in order.
    pub cites: Vec<String>,
}

/// Whether `rel` is an ADR: `ADR-<digits>….md` in a folder named `adrs`.
pub fn is_adr_file(rel: &str) -> bool {
    let mut parts = rel.rsplit('/');
    let name = parts.next().unwrap_or("");
    let dir = parts.next().unwrap_or("");
    dir == "adrs" && name.ends_with(".md") && adr_id_of(name).is_some()
}

/// The ADR file `rel`, read from `content`; `None` when its name carries no id.
pub fn extract_adr(rel: &str, content: &str) -> Option<AdrExtract> {
    let id = adr_id_of(rel.rsplit('/').next().unwrap_or(rel))?;
    let status = status_of(content);
    let decisions = decisions_of(&id, &status, content);
    let cites = cited_adrs(content, &id);
    Some(AdrExtract { id, status, decisions, cites })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_adr_is_read_with_its_decisions_and_citations() {
        assert!(is_adr_file("docs/adrs/ADR-1-rows.md"));
        assert!(!is_adr_file("docs/ADR-1-rows.md"));
        assert!(!is_adr_file("docs/adrs/README.md"));
        let a = extract_adr(
            "docs/adrs/ADR-1-rows.md",
            "# ADR-1: Rows\n\n**Status:** Accepted\n\n## Decision\n\n1. **Read.** In `src/r.rs`, after ADR-2.\n",
        )
        .unwrap();
        assert_eq!((a.id.as_str(), a.status.as_str()), ("ADR-1", "accepted"));
        assert_eq!(a.decisions.len(), 1);
        assert_eq!(a.decisions[0].paths, ["src/r.rs"]);
        assert_eq!(a.cites, ["ADR-2"]);
    }
}
