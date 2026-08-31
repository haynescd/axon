//! Inputs the parser must reject (REQ-PARSE-020/030/040, REQ-LIT-030,
//! REQ-ERR-010).

use axon::parse;

#[test]
fn rejects_exponential_decimal() {
    // `1e3` is not a valid decimal literal (REQ-LIT-030); the trailing `e3`
    // cannot be consumed, so parsing fails.
    assert!(parse("1e3").is_err());
}

#[test]
fn rejects_unknown_escape() {
    assert!(parse(r"'\x'").is_err());
}

#[test]
fn rejects_double_quoted_string() {
    // Double quotes do not delimit strings in FHIRPath.
    assert!(parse("\"nope\"").is_err());
}

#[test]
fn rejects_unterminated_block_comment() {
    assert!(parse("Patient /* oops").is_err());
}

#[test]
fn rejects_trailing_garbage() {
    assert!(parse("Patient.name!!!").is_err());
}

#[test]
fn rejects_unterminated_string() {
    assert!(parse("'no closing quote").is_err());
}

#[test]
fn rejects_empty_input() {
    assert!(parse("").is_err());
}

#[test]
fn rejects_unclosed_paren() {
    assert!(parse("(1 + 2").is_err());
}

#[test]
fn rejects_empty_backtick_identifier() {
    assert!(parse("``").is_err());
    assert!(parse("Patient.``").is_err());
}

#[test]
fn rejects_integer_literal_overflowing_i64() {
    // Out of i64 range: an error, not a silent reclassification to Decimal.
    assert!(parse("99999999999999999999").is_err());
}
