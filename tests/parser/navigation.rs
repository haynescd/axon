//! Navigation and invocation: paths, method calls, arguments, indexers.

use crate::common::{call, id, path};
use axon::parse;
use axon::parser::ast::{BinaryOp, Expression};

#[test]
fn parses_simple_path() {
    let expected = path(path(id("Patient"), "name"), "family");
    assert_eq!(parse("Patient.name.family").unwrap(), expected);
}

#[test]
fn parses_method_call_on_path() {
    let base = path(path(id("Patient"), "address"), "line");
    let expected = call(base, "first", vec![]);
    assert_eq!(parse("Patient.address.line.first()").unwrap(), expected);
}

#[test]
fn parses_function_with_arguments() {
    // Patient.name.where(use = 'official')
    let expected = call(
        path(id("Patient"), "name"),
        "where",
        vec![Expression::Binary {
            op: BinaryOp::Eq,
            left: Box::new(id("use")),
            right: Box::new(Expression::String("official".to_string())),
        }],
    );
    assert_eq!(
        parse("Patient.name.where(use = 'official')").unwrap(),
        expected
    );
}

#[test]
fn parses_multiple_arguments() {
    let expected = Expression::Function {
        base: Some(Box::new(id("x"))),
        name: "substring".to_string(),
        args: vec![Expression::Integer(0), Expression::Integer(3)],
    };
    assert_eq!(parse("x.substring(0, 3)").unwrap(), expected);
}

#[test]
fn parses_bare_function_call() {
    let expected = Expression::Function {
        base: None,
        name: "today".to_string(),
        args: vec![],
    };
    assert_eq!(parse("today()").unwrap(), expected);
}

#[test]
fn parses_indexer() {
    let expected = Expression::Indexer {
        base: Box::new(path(id("Patient"), "name")),
        index: Box::new(Expression::Integer(0)),
    };
    assert_eq!(parse("Patient.name[0]").unwrap(), expected);
}
