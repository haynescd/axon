//! Stage 1 parser conformance tests.
//!
//! This is the entry point for the `parser` integration-test crate. The actual
//! tests live in `tests/parser/`, split by concern, and share the AST builders
//! in `tests/parser/common.rs`. As an integration-test crate root, this file's
//! modules resolve relative to `tests/`, so each is pointed at the subfolder
//! explicitly with `#[path]`.

#[path = "parser/common.rs"]
pub mod common;

#[path = "parser/comments_whitespace.rs"]
mod comments_whitespace;
#[path = "parser/errors.rs"]
mod errors;
#[path = "parser/literals.rs"]
mod literals;
#[path = "parser/navigation.rs"]
mod navigation;
#[path = "parser/operators.rs"]
mod operators;
#[path = "parser/precedence.rs"]
mod precedence;
#[path = "parser/recursion.rs"]
mod recursion;
