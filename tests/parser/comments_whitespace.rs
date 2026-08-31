//! Whitespace tolerance and comment stripping (REQ-PARSE-070).

use crate::common::{id, path};
use axon::parse;

#[test]
fn strips_line_and_block_comments() {
    let expr = parse("Patient // the patient\n  .name /* the name */ .family").unwrap();
    assert_eq!(expr, path(path(id("Patient"), "name"), "family"));
}
