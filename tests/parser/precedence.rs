//! Operator precedence is encoded by tree shape, including the tricky unary
//! polarity vs. invocation rule (REQ-PARSE-050).

use crate::common::{bin, call, id, neg};
use axon::parse;
use axon::parser::ast::{BinaryOp, Expression};

#[test]
fn multiplication_binds_tighter_than_addition() {
    // 1 + 2 * 3  ==  1 + (2 * 3)
    let expected = bin(
        BinaryOp::Add,
        Expression::Integer(1),
        bin(
            BinaryOp::Mul,
            Expression::Integer(2),
            Expression::Integer(3),
        ),
    );
    assert_eq!(parse("1 + 2 * 3").unwrap(), expected);
}

#[test]
fn and_binds_tighter_than_or() {
    // a or b and c  ==  a or (b and c)
    let expected = bin(BinaryOp::Or, id("a"), bin(BinaryOp::And, id("b"), id("c")));
    assert_eq!(parse("a or b and c").unwrap(), expected);
}

#[test]
fn unary_minus_binds_looser_than_invocation() {
    // -7.combine(3)  ==  -(7.combine(3))
    let inner = call(
        Expression::Integer(7),
        "combine",
        vec![Expression::Integer(3)],
    );
    assert_eq!(parse("-7.combine(3)").unwrap(), neg(inner));
}

#[test]
fn parenthesized_negative_then_invocation() {
    // (-7).combine(3)  ==  (-7).combine(3)
    let expected = call(
        neg(Expression::Integer(7)),
        "combine",
        vec![Expression::Integer(3)],
    );
    assert_eq!(parse("(-7).combine(3)").unwrap(), expected);
}

#[test]
fn unary_minus_binds_tighter_than_multiplication() {
    // -7 * 3  ==  (-7) * 3
    let expected = bin(
        BinaryOp::Mul,
        neg(Expression::Integer(7)),
        Expression::Integer(3),
    );
    assert_eq!(parse("-7 * 3").unwrap(), expected);
}
