//! Shared AST builders that keep the expected trees in each test file readable.

use axon::parser::ast::{BinaryOp, Expression, UnaryOp};

pub fn id(name: &str) -> Expression {
    Expression::Identifier(name.to_string())
}

pub fn path(base: Expression, field: &str) -> Expression {
    Expression::Path {
        base: Box::new(base),
        field: field.to_string(),
    }
}

pub fn call(base: Expression, name: &str, args: Vec<Expression>) -> Expression {
    Expression::Function {
        base: Some(Box::new(base)),
        name: name.to_string(),
        args,
    }
}

pub fn bin(op: BinaryOp, left: Expression, right: Expression) -> Expression {
    Expression::Binary {
        op,
        left: Box::new(left),
        right: Box::new(right),
    }
}

pub fn neg(e: Expression) -> Expression {
    Expression::Unary {
        op: UnaryOp::Neg,
        operand: Box::new(e),
    }
}
