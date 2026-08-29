//! Axon — a FHIRPath implementation for FHIR R4.
//!
//! The crate root is the public API surface. Today that is [`parse`]; the
//! `evaluate` and `compile` entry points will join it here in later stages.
//! The parser and its AST live in the [`parser`] module. See `docs/plan.md`
//! for the roadmap.

pub mod error;
pub mod parser;

pub use error::AxonError;
pub use parser::ast::Expression;
pub use parser::parse;
