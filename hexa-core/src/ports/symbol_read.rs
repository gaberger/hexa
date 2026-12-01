//! Reading one symbol (ADR-2611291406 §4): the domain's span cut and
//! fallback choice, reached by the `repo_read_symbol` tool here.

pub use crate::domain::symbol_read::{
    calls, cap_consumers, first_use_line, signature, slice_symbol, whole_read, Fallback, SymbolNode, SymbolRead,
    MAX_CONSUMERS, WHOLE_READ_CAP_BYTES,
};
