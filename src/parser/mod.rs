//! A hand-written recursive-descent / precedence-climbing parser for FHIRPath.
//!
//! The public entry point is [`parse`], which parses a complete expression and
//! rejects any trailing input. Parsing is done directly on `&str` slices
//! returning [`nom::IResult`] so the grammar reads top-down; only `nom`'s error
//! types are used, not its combinators, which keeps the precedence ladder
//! explicit and easy to audit.

pub mod ast;

use crate::error::AxonError;
use ast::{BinaryOp, Expression, TypeOperator, UnaryOp};
use nom::IResult;
use nom::error::{Error, ErrorKind};

type PResult<'a, T> = IResult<&'a str, T>;

/// Parse a complete FHIRPath expression, requiring all input to be consumed
/// (aside from surrounding whitespace and comments).
///
/// Returns [`AxonError::Parse`] on any syntax error.
pub fn parse(input: &str) -> Result<Expression, AxonError> {
    match complete_expression(input) {
        Ok((_rest, expr)) => Ok(expr),
        Err(nom::Err::Error(e)) | Err(nom::Err::Failure(e)) => Err(AxonError::Parse {
            message: format!("unexpected {:?}", e.code),
            remaining: e.input.to_string(),
        }),
        Err(nom::Err::Incomplete(_)) => Err(AxonError::Parse {
            message: "incomplete input".to_string(),
            remaining: String::new(),
        }),
    }
}

fn complete_expression(input: &str) -> PResult<'_, Expression> {
    let (input, expr) = expression(input)?;
    let (input, _) = skip_ws(input)?;
    if !input.is_empty() {
        return Err(fail(input));
    }
    Ok((input, expr))
}

// ---------------------------------------------------------------------------
// Low-level helpers
// ---------------------------------------------------------------------------

fn fail(input: &str) -> nom::Err<Error<&str>> {
    nom::Err::Error(Error::new(input, ErrorKind::Fail))
}

/// Consume whitespace and comments (`// line` and `/* block */`). Returns an
/// error on an unterminated block comment.
fn skip_ws(input: &str) -> PResult<'_, ()> {
    let mut remaining = input;
    loop {
        let trimmed = remaining.trim_start_matches([' ', '\t', '\r', '\n']);
        if let Some(after_slashes) = trimmed.strip_prefix("//") {
            remaining = match after_slashes.find(['\n', '\r']) {
                Some(newline) => &after_slashes[newline..],
                None => "",
            };
            continue;
        }
        if let Some(after_open) = trimmed.strip_prefix("/*") {
            match after_open.find("*/") {
                Some(close) => {
                    remaining = &after_open[close + 2..];
                    continue;
                }
                None => return Err(fail(input)),
            }
        }
        remaining = trimmed;
        break;
    }
    Ok((remaining, ()))
}

/// Match a literal symbol (no word-boundary check). Caller must try longer
/// symbols before their prefixes (e.g. `<=` before `<`).
fn sym<'a>(symbol: &str, input: &'a str) -> PResult<'a, ()> {
    match input.strip_prefix(symbol) {
        Some(rest) => Ok((rest, ())),
        None => Err(fail(input)),
    }
}

/// Match a keyword, requiring that it is not immediately followed by an
/// identifier character (so `and` does not match the start of `android`).
fn keyword<'a>(word: &str, input: &'a str) -> PResult<'a, ()> {
    match input.strip_prefix(word) {
        Some(rest) => match rest.chars().next() {
            Some(next_char) if next_char.is_alphanumeric() || next_char == '_' => Err(fail(input)),
            _ => Ok((rest, ())),
        },
        None => Err(fail(input)),
    }
}

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Parse an identifier: a plain `[A-Za-z_][A-Za-z0-9_]*` word or a
/// backtick-delimited identifier. Consumes leading whitespace.
fn identifier(input: &str) -> PResult<'_, String> {
    let (input, _) = skip_ws(input)?;
    if let Some(after_backtick) = input.strip_prefix('`') {
        match after_backtick.find('`') {
            // A close index of 0 is an empty delimited identifier ("``"), which
            // is invalid.
            Some(close) if close > 0 => Ok((
                &after_backtick[close + 1..],
                after_backtick[..close].to_string(),
            )),
            _ => Err(fail(input)),
        }
    } else {
        let mut chars = input.char_indices();
        match chars.next() {
            Some((_, first_char)) if is_ident_start(first_char) => {}
            _ => return Err(fail(input)),
        }
        let name_end = input[1..]
            .find(|c: char| !is_ident_char(c))
            .map(|offset| offset + 1)
            .unwrap_or(input.len());
        Ok((&input[name_end..], input[..name_end].to_string()))
    }
}

// ---------------------------------------------------------------------------
// Precedence ladder (lowest to highest binding)
// ---------------------------------------------------------------------------

fn expression(input: &str) -> PResult<'_, Expression> {
    implies_expr(input)
}

/// Parse one left-associative binary-operator tier of the precedence ladder:
/// parse a `parse_operand`-level operand, then repeatedly fold this tier's
/// operators while they keep matching. `operators` is tried in order, so a
/// longer symbol must precede its prefix (e.g. `!=` before `=`). Each operator
/// is consumed exactly once via [`Token::consume`].
fn left_associative_binary<'a>(
    input: &'a str,
    parse_operand: fn(&str) -> PResult<'_, Expression>,
    operators: &[(Token, BinaryOp)],
) -> PResult<'a, Expression> {
    let (mut input, mut left) = parse_operand(input)?;
    loop {
        let (after_ws, _) = skip_ws(input)?;
        let matched = operators.iter().find_map(|(token, operator)| {
            token.consume(after_ws).ok().map(|rest| (rest, *operator))
        });
        match matched {
            Some((rest, operator)) => {
                let (rest, right) = parse_operand(rest)?;
                left = binary(operator, left, right);
                input = rest;
            }
            None => break,
        }
    }
    Ok((input, left))
}

fn implies_expr(input: &str) -> PResult<'_, Expression> {
    left_associative_binary(input, or_expr, &[(Token::Kw("implies"), BinaryOp::Implies)])
}

fn or_expr(input: &str) -> PResult<'_, Expression> {
    left_associative_binary(
        input,
        and_expr,
        &[
            (Token::Kw("or"), BinaryOp::Or),
            (Token::Kw("xor"), BinaryOp::Xor),
        ],
    )
}

fn and_expr(input: &str) -> PResult<'_, Expression> {
    left_associative_binary(input, membership_expr, &[(Token::Kw("and"), BinaryOp::And)])
}

fn membership_expr(input: &str) -> PResult<'_, Expression> {
    left_associative_binary(
        input,
        equality_expr,
        &[
            (Token::Kw("in"), BinaryOp::In),
            (Token::Kw("contains"), BinaryOp::Contains),
        ],
    )
}

fn equality_expr(input: &str) -> PResult<'_, Expression> {
    // Two-char operators are listed before one-char so they match first.
    left_associative_binary(
        input,
        inequality_expr,
        &[
            (Token::Sym("!="), BinaryOp::NotEq),
            (Token::Sym("!~"), BinaryOp::NotEquiv),
            (Token::Sym("="), BinaryOp::Eq),
            (Token::Sym("~"), BinaryOp::Equiv),
        ],
    )
}

fn inequality_expr(input: &str) -> PResult<'_, Expression> {
    left_associative_binary(
        input,
        union_expr,
        &[
            (Token::Sym("<="), BinaryOp::Le),
            (Token::Sym(">="), BinaryOp::Ge),
            (Token::Sym("<"), BinaryOp::Lt),
            (Token::Sym(">"), BinaryOp::Gt),
        ],
    )
}

fn union_expr(input: &str) -> PResult<'_, Expression> {
    left_associative_binary(input, type_expr, &[(Token::Sym("|"), BinaryOp::Union)])
}

fn type_expr(input: &str) -> PResult<'_, Expression> {
    let (mut input, mut left) = additive_expr(input)?;
    loop {
        let (after_ws, _) = skip_ws(input)?;
        let matched = if keyword("is", after_ws).is_ok() {
            Some((TypeOperator::Is, "is"))
        } else if keyword("as", after_ws).is_ok() {
            Some((TypeOperator::As, "as"))
        } else {
            None
        };
        match matched {
            Some((operator, keyword_text)) => {
                let rest = keyword(keyword_text, after_ws)?.0;
                let (rest, type_name) = type_specifier(rest)?;
                left = Expression::TypeOp {
                    op: operator,
                    operand: Box::new(left),
                    type_specifier: type_name,
                };
                input = rest;
            }
            None => break,
        }
    }
    Ok((input, left))
}

fn additive_expr(input: &str) -> PResult<'_, Expression> {
    left_associative_binary(
        input,
        multiplicative_expr,
        &[
            (Token::Sym("+"), BinaryOp::Add),
            (Token::Sym("-"), BinaryOp::Sub),
            (Token::Sym("&"), BinaryOp::Concat),
        ],
    )
}

fn multiplicative_expr(input: &str) -> PResult<'_, Expression> {
    left_associative_binary(
        input,
        polarity_expr,
        &[
            (Token::Sym("*"), BinaryOp::Mul),
            (Token::Sym("/"), BinaryOp::Div),
            (Token::Kw("div"), BinaryOp::IntDiv),
            (Token::Kw("mod"), BinaryOp::Mod),
        ],
    )
}

/// A matchable operator token: either a plain symbol or a word-bounded keyword.
enum Token {
    Sym(&'static str),
    Kw(&'static str),
}

impl Token {
    fn consume<'a>(&self, input: &'a str) -> Result<&'a str, nom::Err<Error<&'a str>>> {
        match self {
            Token::Sym(symbol) => Ok(sym(symbol, input)?.0),
            Token::Kw(word) => Ok(keyword(word, input)?.0),
        }
    }
}

fn polarity_expr(input: &str) -> PResult<'_, Expression> {
    let (after_ws, _) = skip_ws(input)?;
    if let Ok((rest, _)) = sym("-", after_ws) {
        let (rest, operand) = polarity_expr(rest)?;
        return Ok((
            rest,
            Expression::Unary {
                op: UnaryOp::Neg,
                operand: Box::new(operand),
            },
        ));
    }
    if let Ok((rest, _)) = sym("+", after_ws) {
        let (rest, operand) = polarity_expr(rest)?;
        return Ok((
            rest,
            Expression::Unary {
                op: UnaryOp::Pos,
                operand: Box::new(operand),
            },
        ));
    }
    postfix_expr(input)
}

fn postfix_expr(input: &str) -> PResult<'_, Expression> {
    let (mut input, mut left) = term(input)?;
    loop {
        let (after_ws, _) = skip_ws(input)?;
        if let Ok((rest, _)) = sym(".", after_ws) {
            let (rest, invocation) = invocation_after_dot(rest, left)?;
            left = invocation;
            input = rest;
            continue;
        }
        if let Ok((rest, _)) = sym("[", after_ws) {
            let (rest, index) = expression(rest)?;
            let (rest, _) = skip_ws(rest)?;
            let (rest, _) = sym("]", rest)?;
            left = Expression::Indexer {
                base: Box::new(left),
                index: Box::new(index),
            };
            input = rest;
            continue;
        }
        break;
    }
    Ok((input, left))
}

/// Parse the invocation following a `.`: either `field` (member) or `name(args)`
/// (method call), attached to `base`.
fn invocation_after_dot(input: &str, base: Expression) -> PResult<'_, Expression> {
    let (input, name) = identifier(input)?;
    let (after_ws, _) = skip_ws(input)?;
    if let Ok((rest, _)) = sym("(", after_ws) {
        let (rest, args) = arg_list(rest)?;
        let (rest, _) = skip_ws(rest)?;
        let (rest, _) = sym(")", rest)?;
        Ok((
            rest,
            Expression::Function {
                base: Some(Box::new(base)),
                name,
                args,
            },
        ))
    } else {
        Ok((
            input,
            Expression::Path {
                base: Box::new(base),
                field: name,
            },
        ))
    }
}

/// Parse a comma-separated, possibly empty argument list (the closing `)` is
/// consumed by the caller).
fn arg_list(input: &str) -> PResult<'_, Vec<Expression>> {
    let (after_ws, _) = skip_ws(input)?;
    if after_ws.starts_with(')') {
        return Ok((input, Vec::new()));
    }
    let (mut input, first) = expression(input)?;
    let mut args = vec![first];
    loop {
        let (after_ws, _) = skip_ws(input)?;
        if let Ok((rest, _)) = sym(",", after_ws) {
            let (rest, arg) = expression(rest)?;
            args.push(arg);
            input = rest;
        } else {
            break;
        }
    }
    Ok((input, args))
}

// ---------------------------------------------------------------------------
// Terms
// ---------------------------------------------------------------------------

fn term(input: &str) -> PResult<'_, Expression> {
    let (input, _) = skip_ws(input)?;

    // Parenthesized expression.
    if let Ok((rest, _)) = sym("(", input) {
        let (rest, expr) = expression(rest)?;
        let (rest, _) = skip_ws(rest)?;
        let (rest, _) = sym(")", rest)?;
        return Ok((rest, expr));
    }

    // Empty collection literal `{}` (whitespace allowed between braces).
    if let Ok((rest, _)) = sym("{", input) {
        let (rest, _) = skip_ws(rest)?;
        let (rest, _) = sym("}", rest)?;
        return Ok((rest, Expression::Empty));
    }

    // Environment variable `%name` or `%'string'`.
    if let Ok((rest, _)) = sym("%", input) {
        return external_constant(rest);
    }

    // Special variables.
    if let Ok((rest, _)) = sym("$", input) {
        if let Ok((rest, _)) = keyword("this", rest) {
            return Ok((rest, Expression::This));
        }
        if let Ok((rest, _)) = keyword("index", rest) {
            return Ok((rest, Expression::Index));
        }
        if let Ok((rest, _)) = keyword("total", rest) {
            return Ok((rest, Expression::Total));
        }
        return Err(fail(input));
    }

    // Date / DateTime / Time literal.
    if input.starts_with('@') {
        return datetime_literal(input);
    }

    // String literal.
    if input.starts_with('\'') {
        let (rest, text) = string_literal(input)?;
        return Ok((rest, Expression::String(text)));
    }

    // Number or quantity literal.
    if input.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        return number_or_quantity(input);
    }

    // Boolean keywords (must precede identifier).
    if let Ok((rest, _)) = keyword("true", input) {
        return Ok((rest, Expression::Boolean(true)));
    }
    if let Ok((rest, _)) = keyword("false", input) {
        return Ok((rest, Expression::Boolean(false)));
    }

    // Identifier, optionally a bare function call `name(args)`.
    let (after_ident, name) = identifier(input)?;
    let (after_ws, _) = skip_ws(after_ident)?;
    if let Ok((rest, _)) = sym("(", after_ws) {
        let (rest, args) = arg_list(rest)?;
        let (rest, _) = skip_ws(rest)?;
        let (rest, _) = sym(")", rest)?;
        return Ok((
            rest,
            Expression::Function {
                base: None,
                name,
                args,
            },
        ));
    }
    Ok((after_ident, Expression::Identifier(name)))
}

fn external_constant(input: &str) -> PResult<'_, Expression> {
    if input.starts_with('\'') {
        let (rest, name) = string_literal(input)?;
        Ok((rest, Expression::Variable(name)))
    } else {
        let (rest, name) = identifier(input)?;
        Ok((rest, Expression::Variable(name)))
    }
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
        if let Ok((rest, _)) = keyword(unit, after_ws) {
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
/// A `.` is only consumed as a decimal point when followed by a digit, so
/// `7.combine(3)` leaves `.combine(3)` for path navigation.
fn number(input: &str) -> PResult<'_, (Expression, String)> {
    let int_end = input
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(input.len());
    if int_end == 0 {
        return Err(fail(input));
    }
    let int_part = &input[..int_end];
    let rest = &input[int_end..];

    if let Some(after_dot) = rest.strip_prefix('.') {
        let frac_end = after_dot
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(after_dot.len());
        if frac_end > 0 {
            let text = format!("{int_part}.{}", &after_dot[..frac_end]);
            let after_fraction = &after_dot[frac_end..];
            return Ok((after_fraction, (Expression::Decimal(text.clone()), text)));
        }
    }

    let text = int_part.to_string();
    match int_part.parse::<i64>() {
        Ok(value) => Ok((rest, (Expression::Integer(value), text))),
        Err(_) => Ok((rest, (Expression::Decimal(text.clone()), text))),
    }
}

/// Parse a single-quoted string literal, decoding escape sequences. Assumes the
/// leading `'` is present.
fn string_literal(input: &str) -> PResult<'_, String> {
    let bytes = input.as_bytes();
    debug_assert_eq!(bytes.first(), Some(&b'\''));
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

/// Parse a `@`-prefixed date, date-time, or time literal. The `@` (and `T` for
/// time) is stripped; the remaining textual form is stored for later semantic
/// parsing.
fn datetime_literal(input: &str) -> PResult<'_, Expression> {
    let after_at = &input[1..]; // drop '@'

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
