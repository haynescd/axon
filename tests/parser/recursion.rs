//! Deeply nested input must fail recoverably, never overflow the native stack.
//! Each of these tests simply *returning* (rather than aborting the process) is
//! the proof the recursion depth is bounded; asserting the depth-specific
//! message confirms the guard — not some unrelated failure — is what fired.

use axon::AxonError;
use axon::parse;

/// Assert `src` is rejected specifically by the recursion-depth guard.
fn assert_depth_error(src: &str) {
    match parse(src) {
        Err(AxonError::Parse { message, .. }) => {
            assert!(
                message.contains("nesting depth"),
                "expected a depth-limit error, got: {message:?}"
            );
        }
        other => panic!("expected a depth-limit parse error, got {other:?}"),
    }
}

#[test]
fn deeply_nested_parens_error_without_overflow() {
    assert_depth_error(&"(".repeat(100_000));
}

#[test]
fn deeply_nested_unary_errors_without_overflow() {
    assert_depth_error(&format!("{}7", "-".repeat(100_000)));
}

#[test]
fn deeply_nested_indexers_error_without_overflow() {
    // a[a[a[...]]]
    assert_depth_error(&format!("a{}{}", "[a".repeat(50_000), "]".repeat(50_000)));
}

#[test]
fn deeply_nested_calls_error_without_overflow() {
    // f(f(f(...)))
    assert_depth_error(&format!("{}{}", "f(".repeat(50_000), ")".repeat(50_000)));
}

#[test]
fn modest_nesting_still_parses() {
    // Well within the limit: 50 nested parens around an integer.
    let src = format!("{}7{}", "(".repeat(50), ")".repeat(50));
    assert!(parse(&src).is_ok());
}
