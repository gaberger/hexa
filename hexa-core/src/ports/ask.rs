//! Questions for the person: the record's shape and how it is read. The
//! `hexa ask` verb writes it; the hexa panel reads `hexa ask list --json`.

pub use crate::domain::ask::{check, choose, open, parse_option, undelivered, Answered, Ask, AskEvent, AskOption};
