//! Deeply nested input must fail recoverably, never overflow the native stack.
//! Each of these tests simply *returning* (rather than aborting the process) is
//! the proof the recursion depth is bounded.

use axon::AxonError;
use axon::parse;

#[test]
fn deeply_nested_parens_error_without_overflow() {
    let src = "(".repeat(100_000);
    match parse(&src) {
        Err(AxonError::Parse { .. }) => {}
        other => panic!("expected a parse error, got {other:?}"),
    }
}

#[test]
fn deeply_nested_unary_errors_without_overflow() {
    let src = format!("{}7", "-".repeat(100_000));
    assert!(parse(&src).is_err());
}

#[test]
fn deeply_nested_indexers_error_without_overflow() {
    // a[a[a[...]]]
    let src = format!("a{}{}", "[a".repeat(50_000), "]".repeat(50_000));
    assert!(parse(&src).is_err());
}

#[test]
fn deeply_nested_calls_error_without_overflow() {
    // f(f(f(...)))
    let src = format!("{}{}", "f(".repeat(50_000), ")".repeat(50_000));
    assert!(parse(&src).is_err());
}

#[test]
fn modest_nesting_still_parses() {
    // Well within the limit: 50 nested parens around an integer.
    let src = format!("{}7{}", "(".repeat(50), ")".repeat(50));
    assert!(parse(&src).is_ok());
}
