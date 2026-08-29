//! Binary and type operators parse to the right variant.

use crate::common::{bin, id};
use axon::parse;
use axon::parser::ast::{BinaryOp, Expression, TypeOperator, UnaryOp};

#[test]
fn implies_operator_parses() {
    assert_eq!(
        parse("a implies b").unwrap(),
        bin(BinaryOp::Implies, id("a"), id("b"))
    );
}

#[test]
fn or_and_xor_operators_parse() {
    assert_eq!(
        parse("a or b").unwrap(),
        bin(BinaryOp::Or, id("a"), id("b"))
    );
    assert_eq!(
        parse("a xor b").unwrap(),
        bin(BinaryOp::Xor, id("a"), id("b"))
    );
}

#[test]
fn union_operator_parses() {
    assert_eq!(
        parse("a | b").unwrap(),
        bin(BinaryOp::Union, id("a"), id("b"))
    );
}

#[test]
fn unary_plus_parses() {
    assert_eq!(
        parse("+7").unwrap(),
        Expression::Unary {
            op: UnaryOp::Pos,
            operand: Box::new(Expression::Integer(7)),
        }
    );
}

#[test]
fn backtick_delimited_identifier_parses() {
    assert_eq!(parse("`Patient`.name").unwrap(), {
        let base = id("Patient");
        Expression::Path {
            base: Box::new(base),
            field: "name".to_string(),
        }
    });
}

#[test]
fn equality_operators_parse() {
    assert_eq!(
        parse("a != b").unwrap(),
        bin(BinaryOp::NotEq, id("a"), id("b"))
    );
    assert_eq!(
        parse("a !~ b").unwrap(),
        bin(BinaryOp::NotEquiv, id("a"), id("b"))
    );
    assert_eq!(
        parse("a ~ b").unwrap(),
        bin(BinaryOp::Equiv, id("a"), id("b"))
    );
}

#[test]
fn inequality_two_char_before_one_char() {
    assert_eq!(
        parse("a <= b").unwrap(),
        bin(BinaryOp::Le, id("a"), id("b"))
    );
    assert_eq!(parse("a < b").unwrap(), bin(BinaryOp::Lt, id("a"), id("b")));
}

#[test]
fn concat_is_distinct_from_add() {
    assert_eq!(
        parse("a & b").unwrap(),
        bin(BinaryOp::Concat, id("a"), id("b"))
    );
    assert_eq!(
        parse("a + b").unwrap(),
        bin(BinaryOp::Add, id("a"), id("b"))
    );
}

#[test]
fn membership_operators_parse() {
    assert_eq!(
        parse("a in b").unwrap(),
        bin(BinaryOp::In, id("a"), id("b"))
    );
    assert_eq!(
        parse("a contains b").unwrap(),
        bin(BinaryOp::Contains, id("a"), id("b"))
    );
}

#[test]
fn type_operators_parse() {
    assert_eq!(
        parse("value is Quantity").unwrap(),
        Expression::TypeOp {
            op: TypeOperator::Is,
            operand: Box::new(id("value")),
            type_specifier: "Quantity".to_string(),
        }
    );
    assert_eq!(
        parse("value as System.Boolean").unwrap(),
        Expression::TypeOp {
            op: TypeOperator::As,
            operand: Box::new(id("value")),
            type_specifier: "System.Boolean".to_string(),
        }
    );
}

#[test]
fn division_keywords_parse() {
    assert_eq!(
        parse("7 div 2").unwrap(),
        bin(
            BinaryOp::IntDiv,
            Expression::Integer(7),
            Expression::Integer(2)
        )
    );
    assert_eq!(
        parse("7 mod 2").unwrap(),
        bin(
            BinaryOp::Mod,
            Expression::Integer(7),
            Expression::Integer(2)
        )
    );
    // `modem` must remain an identifier, not `mod` + `em`.
    assert_eq!(parse("modem").unwrap(), id("modem"));
}
