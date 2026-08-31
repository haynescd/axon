//! A FHIRPath parser built with [`nom`] combinators.
//!
//! Whitespace/comments, identifiers, numbers, the postfix chain, the precedence
//! ladder, argument lists, and the entry point are all assembled from nom
//! combinators. Only string-escape decoding and the date/time literal grammar
//! stay hand-written as `IResult` parsers, where the character-level branching
//! reads more clearly than combinators. The public entry point is [`parse`],
//! which requires all input to be consumed.

pub mod ast;

use crate::error::AxonError;
use ast::{BinaryOp, Expression, TypeOperator, UnaryOp};
use nom::error::{Error, ErrorKind};
use nom::{
    IResult, Parser,
    branch::alt,
    bytes::complete::{tag, take_till, take_until, take_while, take_while1},
    character::complete::{char, digit1, multispace1, satisfy},
    combinator::{all_consuming, cut, map, opt, recognize, value},
    multi::{many0, many0_count, separated_list0},
    sequence::{delimited, pair, preceded, terminated},
};

use std::cell::Cell;

type PResult<'a, T> = IResult<&'a str, T>;

/// Maximum expression nesting depth. Deeply nested input (parenthesized groups,
/// argument lists, indexers, unary chains) recurses; without a cap that would
/// overflow the native stack and abort the process. This bounds it so such
/// input fails recoverably as an [`AxonError::Parse`] instead.
///
/// Kept conservative: one nesting level costs ~20 combinator frames through the
/// precedence ladder, so this must reach the limit within the smallest stack we
/// support (a 2 MiB thread). Still far beyond any real FHIRPath expression.
const MAX_RECURSION_DEPTH: usize = 64;

thread_local! {
    static DEPTH: Cell<usize> = const { Cell::new(0) };
}

/// RAII depth counter. Constructed at each recursive descent (see
/// [`polarity_expr`], the single point every descent passes through); the
/// counter is decremented on drop, so it unwinds on both success and the
/// `?`-error path.
struct DepthGuard;

impl DepthGuard {
    fn enter(input: &str) -> Result<DepthGuard, nom::Err<Error<&str>>> {
        DEPTH.with(|depth| {
            let next = depth.get() + 1;
            if next > MAX_RECURSION_DEPTH {
                Err(nom::Err::Failure(Error::new(input, ErrorKind::TooLarge)))
            } else {
                depth.set(next);
                Ok(DepthGuard)
            }
        })
    }
}

impl Drop for DepthGuard {
    fn drop(&mut self) {
        DEPTH.with(|depth| depth.set(depth.get().saturating_sub(1)));
    }
}

/// Parse a complete FHIRPath expression, requiring all input to be consumed
/// (aside from surrounding whitespace and comments).
///
/// Returns [`AxonError::Parse`] on any syntax error.
pub fn parse(input: &str) -> Result<Expression, AxonError> {
    DEPTH.with(|depth| depth.set(0));
    match all_consuming(terminated(expression, skip_ws)).parse(input) {
        Ok((_rest, expr)) => Ok(expr),
        Err(nom::Err::Error(e)) | Err(nom::Err::Failure(e)) => {
            // Map to FHIRPath-meaningful text rather than exposing nom's internal
            // `ErrorKind` names; the `remaining` field carries the location.
            let message = match e.code {
                ErrorKind::TooLarge => "maximum expression nesting depth exceeded",
                _ if e.input.is_empty() => "unexpected end of input",
                _ => "invalid syntax",
            };
            Err(AxonError::Parse {
                message: message.to_string(),
                remaining: e.input.to_string(),
            })
        }
        Err(nom::Err::Incomplete(_)) => Err(AxonError::Parse {
            message: "incomplete input".to_string(),
            remaining: String::new(),
        }),
    }
}

// ---------------------------------------------------------------------------
// Low-level helpers
// ---------------------------------------------------------------------------

fn fail(input: &str) -> nom::Err<Error<&str>> {
    nom::Err::Error(Error::new(input, ErrorKind::Fail))
}

/// Consume whitespace and comments (`// line` and `/* block */`). `multispace1`
/// matches exactly FHIRPath's whitespace (` \t\r\n`). An unterminated block
/// comment is a hard error: `cut` turns the missing `*/` into a `Failure` that
/// propagates past the surrounding `many0_count`/`alt`.
fn skip_ws(input: &str) -> PResult<'_, ()> {
    value(
        (),
        many0_count(alt((multispace1, line_comment, block_comment))),
    )
    .parse(input)
}

fn line_comment(input: &str) -> PResult<'_, &str> {
    recognize((tag("//"), take_till(|c| c == '\n' || c == '\r'))).parse(input)
}

fn block_comment(input: &str) -> PResult<'_, &str> {
    recognize((tag("/*"), cut((take_until("*/"), tag("*/"))))).parse(input)
}

/// Wrap a token parser so it also skips leading whitespace and comments — the
/// lexeme pattern. Replaces repeated `preceded(skip_ws, ...)`.
fn ws<'a, O, F>(inner: F) -> impl Parser<&'a str, Output = O, Error = Error<&'a str>>
where
    F: Parser<&'a str, Output = O, Error = Error<&'a str>>,
{
    preceded(skip_ws, inner)
}

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// A keyword parser: skips leading whitespace, then matches `word` only when it
/// is not immediately followed by an identifier character (so `and` does not
/// match the start of `android`).
fn kw(word: &'static str) -> impl FnMut(&str) -> PResult<'_, ()> {
    move |input: &str| {
        let (input, _) = skip_ws(input)?;
        match input.strip_prefix(word) {
            Some(rest) if !rest.starts_with(is_ident_char) => Ok((rest, ())),
            _ => Err(fail(input)),
        }
    }
}

/// Parse an identifier: a plain `[A-Za-z_][A-Za-z0-9_]*` word or a
/// backtick-delimited identifier. Consumes leading whitespace. `take_while1`
/// rejects an empty delimited identifier (`` `` ``).
fn identifier(input: &str) -> PResult<'_, String> {
    let plain = recognize((satisfy(is_ident_start), take_while(is_ident_char)));
    let delimited_ident = delimited(char('`'), take_while1(|c| c != '`'), char('`'));
    ws(map(alt((delimited_ident, plain)), String::from)).parse(input)
}

// ---------------------------------------------------------------------------
// Precedence ladder (lowest to highest binding)
//
// Each binary tier parses an operand, then collects this tier's
// operator-and-operand pairs and folds them left-associatively onto that first
// operand. `binary_tier` captures that shared shape; each tier supplies its
// operand parser and an operator parser that yields the `BinaryOp` directly.
// (Folding the collected tail onto `first` by move avoids cloning the growing
// left subtree at every tier, which a `fold_many0` seed closure would do.)
// ---------------------------------------------------------------------------

fn expression(input: &str) -> PResult<'_, Expression> {
    implies_expr(input)
}

fn binary_tier<'a>(
    input: &'a str,
    operand: fn(&str) -> PResult<'_, Expression>,
    operator: fn(&str) -> PResult<'_, BinaryOp>,
) -> PResult<'a, Expression> {
    let (input, first) = operand(input)?;
    let (input, tail) = many0(pair(operator, operand)).parse(input)?;
    let expr = tail
        .into_iter()
        .fold(first, |left, (op, right)| binary(op, left, right));
    Ok((input, expr))
}

fn implies_expr(input: &str) -> PResult<'_, Expression> {
    binary_tier(input, or_expr, implies_op)
}
fn implies_op(input: &str) -> PResult<'_, BinaryOp> {
    value(BinaryOp::Implies, kw("implies")).parse(input)
}

fn or_expr(input: &str) -> PResult<'_, Expression> {
    binary_tier(input, and_expr, or_op)
}
fn or_op(input: &str) -> PResult<'_, BinaryOp> {
    alt((
        value(BinaryOp::Or, kw("or")),
        value(BinaryOp::Xor, kw("xor")),
    ))
    .parse(input)
}

fn and_expr(input: &str) -> PResult<'_, Expression> {
    binary_tier(input, membership_expr, and_op)
}
fn and_op(input: &str) -> PResult<'_, BinaryOp> {
    value(BinaryOp::And, kw("and")).parse(input)
}

fn membership_expr(input: &str) -> PResult<'_, Expression> {
    binary_tier(input, equality_expr, membership_op)
}
fn membership_op(input: &str) -> PResult<'_, BinaryOp> {
    alt((
        value(BinaryOp::In, kw("in")),
        value(BinaryOp::Contains, kw("contains")),
    ))
    .parse(input)
}

fn equality_expr(input: &str) -> PResult<'_, Expression> {
    binary_tier(input, inequality_expr, equality_op)
}
fn equality_op(input: &str) -> PResult<'_, BinaryOp> {
    // Two-char operators before one-char so they match first.
    ws(alt((
        value(BinaryOp::NotEq, tag("!=")),
        value(BinaryOp::NotEquiv, tag("!~")),
        value(BinaryOp::Eq, char('=')),
        value(BinaryOp::Equiv, char('~')),
    )))
    .parse(input)
}

fn inequality_expr(input: &str) -> PResult<'_, Expression> {
    binary_tier(input, union_expr, inequality_op)
}
fn inequality_op(input: &str) -> PResult<'_, BinaryOp> {
    ws(alt((
        value(BinaryOp::Le, tag("<=")),
        value(BinaryOp::Ge, tag(">=")),
        value(BinaryOp::Lt, char('<')),
        value(BinaryOp::Gt, char('>')),
    )))
    .parse(input)
}

fn union_expr(input: &str) -> PResult<'_, Expression> {
    binary_tier(input, type_expr, union_op)
}
fn union_op(input: &str) -> PResult<'_, BinaryOp> {
    value(BinaryOp::Union, ws(char('|'))).parse(input)
}

/// `is` / `as` differ from the other tiers: the right operand is a type name,
/// not an expression, so this collects and folds its own tail rather than
/// reusing `binary_tier`.
fn type_expr(input: &str) -> PResult<'_, Expression> {
    let (input, first) = additive_expr(input)?;
    let (input, tail) = many0(pair(type_op, type_specifier)).parse(input)?;
    let expr = tail
        .into_iter()
        .fold(first, |operand, (op, type_specifier)| Expression::TypeOp {
            op,
            operand: Box::new(operand),
            type_specifier,
        });
    Ok((input, expr))
}
fn type_op(input: &str) -> PResult<'_, TypeOperator> {
    alt((
        value(TypeOperator::Is, kw("is")),
        value(TypeOperator::As, kw("as")),
    ))
    .parse(input)
}

fn additive_expr(input: &str) -> PResult<'_, Expression> {
    binary_tier(input, multiplicative_expr, additive_op)
}
fn additive_op(input: &str) -> PResult<'_, BinaryOp> {
    ws(alt((
        value(BinaryOp::Add, char('+')),
        value(BinaryOp::Sub, char('-')),
        value(BinaryOp::Concat, char('&')),
    )))
    .parse(input)
}

fn multiplicative_expr(input: &str) -> PResult<'_, Expression> {
    binary_tier(input, polarity_expr, multiplicative_op)
}
fn multiplicative_op(input: &str) -> PResult<'_, BinaryOp> {
    ws(alt((
        value(BinaryOp::Mul, char('*')),
        value(BinaryOp::Div, char('/')),
        value(BinaryOp::IntDiv, kw("div")),
        value(BinaryOp::Mod, kw("mod")),
    )))
    .parse(input)
}

/// Unary `+`/`-`. Recurses into itself so the operand descends through the
/// postfix level, making `.` and `[]` bind tighter than the sign.
fn polarity_expr(input: &str) -> PResult<'_, Expression> {
    // Every recursive descent (ladder operands, parens, args, indexers, unary
    // chains) passes through here, so one depth guard bounds them all.
    let _guard = DepthGuard::enter(input)?;
    let (input, _) = skip_ws(input)?;
    alt((
        map(preceded(char('-'), polarity_expr), |operand| {
            Expression::Unary {
                op: UnaryOp::Neg,
                operand: Box::new(operand),
            }
        }),
        map(preceded(char('+'), polarity_expr), |operand| {
            Expression::Unary {
                op: UnaryOp::Pos,
                operand: Box::new(operand),
            }
        }),
        postfix_expr,
    ))
    .parse(input)
}

/// A postfix operation applied to a base expression.
enum Postfix {
    Member(String),
    Call(String, Vec<Expression>),
    Index(Expression),
}

fn postfix_expr(input: &str) -> PResult<'_, Expression> {
    let (input, base) = term(input)?;
    let (input, postfixes) = many0(alt((dot_invocation, indexer))).parse(input)?;
    let expr = postfixes.into_iter().fold(base, apply_postfix);
    Ok((input, expr))
}

/// Parse `.field` or `.name(args)` following a base expression.
fn dot_invocation(input: &str) -> PResult<'_, Postfix> {
    let (input, _) = ws(char('.')).parse(input)?;
    let (input, name) = identifier(input)?;
    let (input, args) = opt(argument_list).parse(input)?;
    Ok((
        input,
        match args {
            Some(args) => Postfix::Call(name, args),
            None => Postfix::Member(name),
        },
    ))
}

fn indexer(input: &str) -> PResult<'_, Postfix> {
    map(
        delimited(ws(char('[')), expression, ws(char(']'))),
        Postfix::Index,
    )
    .parse(input)
}

fn apply_postfix(base: Expression, postfix: Postfix) -> Expression {
    match postfix {
        Postfix::Member(field) => Expression::Path {
            base: Box::new(base),
            field,
        },
        Postfix::Call(name, args) => Expression::Function {
            base: Some(Box::new(base)),
            name,
            args,
        },
        Postfix::Index(index) => Expression::Indexer {
            base: Box::new(base),
            index: Box::new(index),
        },
    }
}

/// A parenthesized, comma-separated argument list.
fn argument_list(input: &str) -> PResult<'_, Vec<Expression>> {
    delimited(
        ws(char('(')),
        separated_list0(ws(char(',')), expression),
        ws(char(')')),
    )
    .parse(input)
}

// ---------------------------------------------------------------------------
// Terms (leaves)
// ---------------------------------------------------------------------------

fn term(input: &str) -> PResult<'_, Expression> {
    // Each branch consumes its own leading whitespace and returns an error
    // (never panics) when it does not match, so `alt` can try the next one.
    alt((
        parenthesized,
        empty_literal,
        variable,
        special_variable,
        datetime_literal,
        string_term,
        number_or_quantity,
        boolean,
        identifier_or_call,
    ))
    .parse(input)
}

fn parenthesized(input: &str) -> PResult<'_, Expression> {
    delimited(ws(char('(')), expression, ws(char(')'))).parse(input)
}

fn empty_literal(input: &str) -> PResult<'_, Expression> {
    value(Expression::Empty, (ws(char('{')), ws(char('}')))).parse(input)
}

fn boolean(input: &str) -> PResult<'_, Expression> {
    alt((
        value(Expression::Boolean(true), kw("true")),
        value(Expression::Boolean(false), kw("false")),
    ))
    .parse(input)
}

/// Environment variable `%name` or `%'string'`.
fn variable(input: &str) -> PResult<'_, Expression> {
    let (input, _) = ws(char('%')).parse(input)?;
    if input.starts_with('\'') {
        let (input, name) = string_literal(input)?;
        Ok((input, Expression::Variable(name)))
    } else {
        let (input, name) = identifier(input)?;
        Ok((input, Expression::Variable(name)))
    }
}

/// Special variables `$this`, `$index`, `$total`.
fn special_variable(input: &str) -> PResult<'_, Expression> {
    let (input, _) = ws(char('$')).parse(input)?;
    alt((
        value(Expression::This, kw("this")),
        value(Expression::Index, kw("index")),
        value(Expression::Total, kw("total")),
    ))
    .parse(input)
}

fn string_term(input: &str) -> PResult<'_, Expression> {
    let (input, _) = skip_ws(input)?;
    let (input, text) = string_literal(input)?;
    Ok((input, Expression::String(text)))
}

/// An identifier term, promoted to a bare function call `name(args)` when a `(`
/// follows.
fn identifier_or_call(input: &str) -> PResult<'_, Expression> {
    let (input, name) = identifier(input)?;
    let (input, args) = opt(argument_list).parse(input)?;
    Ok((
        input,
        match args {
            Some(args) => Expression::Function {
                base: None,
                name,
                args,
            },
            None => Expression::Identifier(name),
        },
    ))
}

/// The calendar-duration unit keywords recognized in quantity literals.
const CALENDAR_UNITS: &[&str] = &[
    "years",
    "year",
    "months",
    "month",
    "weeks",
    "week",
    "days",
    "day",
    "hours",
    "hour",
    "minutes",
    "minute",
    "seconds",
    "second",
    "milliseconds",
    "millisecond",
];

fn number_or_quantity(input: &str) -> PResult<'_, Expression> {
    let (input, _) = skip_ws(input)?;
    let (input, (number_expr, number_text)) = number(input)?;

    // Attempt a unit to form a quantity. A UCUM unit is a quoted string; a
    // calendar unit is one of the reserved keywords.
    let (after_ws, _) = skip_ws(input)?;
    if after_ws.starts_with('\'') {
        let (rest, unit) = string_literal(after_ws)?;
        return Ok((
            rest,
            Expression::Quantity {
                value: number_text,
                unit,
                ucum: true,
            },
        ));
    }
    for unit in CALENDAR_UNITS {
        if let Ok((rest, _)) = kw(unit)(after_ws) {
            return Ok((
                rest,
                Expression::Quantity {
                    value: number_text,
                    unit: (*unit).to_string(),
                    ucum: false,
                },
            ));
        }
    }

    Ok((input, number_expr))
}

/// Parse an unsigned number, returning the AST node and its exact source text.
/// `opt((char('.'), digit1))` consumes a `.` only when a digit follows, so
/// `7.combine(3)` leaves `.combine(3)` for path navigation. Assumes leading
/// whitespace is already consumed.
fn number(input: &str) -> PResult<'_, (Expression, String)> {
    let (rest, text) = recognize((digit1, opt((char('.'), digit1)))).parse(input)?;
    let expr = if text.contains('.') {
        Expression::Decimal(text.to_string())
    } else {
        // A bare integer literal that overflows i64 is an error, not a silent
        // reclassification to Decimal (which would change its type).
        let value = text.parse::<i64>().map_err(|_| fail(input))?;
        Expression::Integer(value)
    };
    Ok((rest, (expr, text.to_string())))
}

/// Parse a single-quoted string literal, decoding escape sequences. Returns an
/// error (never panics) if the input does not start with `'`.
fn string_literal(input: &str) -> PResult<'_, String> {
    if !input.starts_with('\'') {
        return Err(fail(input));
    }
    let mut decoded = String::new();
    let mut chars = input[1..].char_indices();
    while let Some((_, c)) = chars.next() {
        match c {
            '\'' => {
                // Compute the remaining slice after the closing quote.
                let consumed = input.len() - chars.as_str().len();
                return Ok((&input[consumed..], decoded));
            }
            '\\' => {
                let (_, escape) = chars.next().ok_or_else(|| fail(input))?;
                match escape {
                    '\'' => decoded.push('\''),
                    '"' => decoded.push('"'),
                    '`' => decoded.push('`'),
                    '/' => decoded.push('/'),
                    '\\' => decoded.push('\\'),
                    'r' => decoded.push('\r'),
                    'n' => decoded.push('\n'),
                    't' => decoded.push('\t'),
                    'f' => decoded.push('\u{000C}'),
                    'u' => {
                        let mut hex = String::new();
                        for _ in 0..4 {
                            let (_, hex_digit) = chars.next().ok_or_else(|| fail(input))?;
                            hex.push(hex_digit);
                        }
                        let code = u32::from_str_radix(&hex, 16).map_err(|_| fail(input))?;
                        let decoded_char = char::from_u32(code).ok_or_else(|| fail(input))?;
                        decoded.push(decoded_char);
                    }
                    _ => return Err(fail(input)),
                }
            }
            other => decoded.push(other),
        }
    }
    // Reached end of input without a closing quote.
    Err(fail(input))
}

/// Parse a `@`-prefixed date, date-time, or time literal. Assumes leading
/// whitespace is already consumed; errors (never panics) if the input does not
/// start with `@`.
fn datetime_literal(input: &str) -> PResult<'_, Expression> {
    let (input, _) = skip_ws(input)?;
    let after_at = match input.strip_prefix('@') {
        Some(rest) => rest,
        None => return Err(fail(input)),
    };

    // Time literal: `@T...`
    if let Some(after_t) = after_at.strip_prefix('T') {
        let (remainder, time) = take_time(after_t)?;
        if time.is_empty() {
            return Err(fail(input));
        }
        return Ok((remainder, Expression::Time(time.to_string())));
    }

    // Date, optionally extended to a date-time with `T`.
    let (after_date, date) = take_date(after_at)?;
    if date.is_empty() {
        return Err(fail(input));
    }
    if let Some(after_t) = after_date.strip_prefix('T') {
        let (remainder, time) = take_time(after_t)?;
        let mut text = String::with_capacity(date.len() + 1 + time.len());
        text.push_str(date);
        text.push('T');
        text.push_str(time);
        return Ok((remainder, Expression::DateTime(text)));
    }
    Ok((after_date, Expression::Date(date.to_string())))
}

/// Take the date portion `YYYY(-MM(-DD)?)?` and return it with the remainder.
fn take_date(input: &str) -> PResult<'_, &str> {
    let date_end = input
        .find(|c: char| !(c.is_ascii_digit() || c == '-'))
        .unwrap_or(input.len());
    Ok((&input[date_end..], &input[..date_end]))
}

/// Take the time portion `HH(:MM(:SS(.fff)?)?)?` with optional timezone
/// (`Z` or `±HH:MM`) and return it with the remainder.
fn take_time(input: &str) -> PResult<'_, &str> {
    // Time digits, colons, and a fractional dot.
    let mut time_end = input
        .find(|c: char| !(c.is_ascii_digit() || c == ':' || c == '.'))
        .unwrap_or(input.len());
    // Timezone offset.
    let after_time = &input[time_end..];
    if let Some(after_z) = after_time.strip_prefix('Z') {
        time_end = input.len() - after_z.len();
    } else if after_time.starts_with('+') || after_time.starts_with('-') {
        let offset_end = after_time[1..]
            .find(|c: char| !(c.is_ascii_digit() || c == ':'))
            .map(|offset| offset + 1)
            .unwrap_or(after_time.len());
        time_end += offset_end;
    }
    Ok((&input[time_end..], &input[..time_end]))
}

/// Parse a possibly-qualified type name, e.g. `System.Boolean`.
fn type_specifier(input: &str) -> PResult<'_, String> {
    let (mut input, first_part) = identifier(input)?;
    let mut qualified_name = first_part;
    loop {
        let (after_ws, _) = skip_ws(input)?;
        if let Some(after_dot) = after_ws.strip_prefix('.')
            && let Ok((rest, next_part)) = identifier(after_dot)
        {
            qualified_name.push('.');
            qualified_name.push_str(&next_part);
            input = rest;
            continue;
        }
        break;
    }
    Ok((input, qualified_name))
}

fn binary(op: BinaryOp, left: Expression, right: Expression) -> Expression {
    Expression::Binary {
        op,
        left: Box::new(left),
        right: Box::new(right),
    }
}
