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
    let (input, _) = ws(input)?;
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
fn ws(input: &str) -> PResult<'_, ()> {
    let mut i = input;
    loop {
        let trimmed = i.trim_start();
        if let Some(rest) = trimmed.strip_prefix("//") {
            i = match rest.find(['\n', '\r']) {
                Some(p) => &rest[p..],
                None => "",
            };
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("/*") {
            match rest.find("*/") {
                Some(p) => {
                    i = &rest[p + 2..];
                    continue;
                }
                None => return Err(fail(input)),
            }
        }
        i = trimmed;
        break;
    }
    Ok((i, ()))
}

/// Match a literal symbol (no word-boundary check). Caller must try longer
/// symbols before their prefixes (e.g. `<=` before `<`).
fn sym<'a>(s: &str, input: &'a str) -> PResult<'a, ()> {
    match input.strip_prefix(s) {
        Some(rest) => Ok((rest, ())),
        None => Err(fail(input)),
    }
}

/// Match a keyword, requiring that it is not immediately followed by an
/// identifier character (so `and` does not match the start of `android`).
fn keyword<'a>(word: &str, input: &'a str) -> PResult<'a, ()> {
    match input.strip_prefix(word) {
        Some(rest) => match rest.chars().next() {
            Some(c) if c.is_alphanumeric() || c == '_' => Err(fail(input)),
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
    let (input, _) = ws(input)?;
    if let Some(rest) = input.strip_prefix('`') {
        match rest.find('`') {
            Some(p) => Ok((&rest[p + 1..], rest[..p].to_string())),
            None => Err(fail(input)),
        }
    } else {
        let mut chars = input.char_indices();
        match chars.next() {
            Some((_, c)) if is_ident_start(c) => {}
            _ => return Err(fail(input)),
        }
        let end = input[1..]
            .find(|c: char| !is_ident_char(c))
            .map(|p| p + 1)
            .unwrap_or(input.len());
        Ok((&input[end..], input[..end].to_string()))
    }
}

// ---------------------------------------------------------------------------
// Precedence ladder (lowest to highest binding)
// ---------------------------------------------------------------------------

fn expression(input: &str) -> PResult<'_, Expression> {
    implies_expr(input)
}

fn implies_expr(input: &str) -> PResult<'_, Expression> {
    let (mut input, mut left) = or_expr(input)?;
    loop {
        let (aw, _) = ws(input)?;
        if keyword("implies", aw).is_ok() {
            let rest = keyword("implies", aw)?.0;
            let (rest, right) = or_expr(rest)?;
            left = binary(BinaryOp::Implies, left, right);
            input = rest;
        } else {
            break;
        }
    }
    Ok((input, left))
}

fn or_expr(input: &str) -> PResult<'_, Expression> {
    let (mut input, mut left) = and_expr(input)?;
    loop {
        let (aw, _) = ws(input)?;
        let op = if keyword("or", aw).is_ok() {
            Some((BinaryOp::Or, "or"))
        } else if keyword("xor", aw).is_ok() {
            Some((BinaryOp::Xor, "xor"))
        } else {
            None
        };
        match op {
            Some((bop, word)) => {
                let rest = keyword(word, aw)?.0;
                let (rest, right) = and_expr(rest)?;
                left = binary(bop, left, right);
                input = rest;
            }
            None => break,
        }
    }
    Ok((input, left))
}

fn and_expr(input: &str) -> PResult<'_, Expression> {
    let (mut input, mut left) = membership_expr(input)?;
    loop {
        let (aw, _) = ws(input)?;
        if keyword("and", aw).is_ok() {
            let rest = keyword("and", aw)?.0;
            let (rest, right) = membership_expr(rest)?;
            left = binary(BinaryOp::And, left, right);
            input = rest;
        } else {
            break;
        }
    }
    Ok((input, left))
}

fn membership_expr(input: &str) -> PResult<'_, Expression> {
    let (mut input, mut left) = equality_expr(input)?;
    loop {
        let (aw, _) = ws(input)?;
        let op = if keyword("in", aw).is_ok() {
            Some((BinaryOp::In, "in"))
        } else if keyword("contains", aw).is_ok() {
            Some((BinaryOp::Contains, "contains"))
        } else {
            None
        };
        match op {
            Some((bop, word)) => {
                let rest = keyword(word, aw)?.0;
                let (rest, right) = equality_expr(rest)?;
                left = binary(bop, left, right);
                input = rest;
            }
            None => break,
        }
    }
    Ok((input, left))
}

fn equality_expr(input: &str) -> PResult<'_, Expression> {
    let (mut input, mut left) = inequality_expr(input)?;
    loop {
        let (aw, _) = ws(input)?;
        // Try two-char operators before one-char.
        let op = if sym("!=", aw).is_ok() {
            Some((BinaryOp::NotEq, "!="))
        } else if sym("!~", aw).is_ok() {
            Some((BinaryOp::NotEquiv, "!~"))
        } else if sym("=", aw).is_ok() {
            Some((BinaryOp::Eq, "="))
        } else if sym("~", aw).is_ok() {
            Some((BinaryOp::Equiv, "~"))
        } else {
            None
        };
        match op {
            Some((bop, s)) => {
                let rest = sym(s, aw)?.0;
                let (rest, right) = inequality_expr(rest)?;
                left = binary(bop, left, right);
                input = rest;
            }
            None => break,
        }
    }
    Ok((input, left))
}

fn inequality_expr(input: &str) -> PResult<'_, Expression> {
    let (mut input, mut left) = union_expr(input)?;
    loop {
        let (aw, _) = ws(input)?;
        let op = if sym("<=", aw).is_ok() {
            Some((BinaryOp::Le, "<="))
        } else if sym(">=", aw).is_ok() {
            Some((BinaryOp::Ge, ">="))
        } else if sym("<", aw).is_ok() {
            Some((BinaryOp::Lt, "<"))
        } else if sym(">", aw).is_ok() {
            Some((BinaryOp::Gt, ">"))
        } else {
            None
        };
        match op {
            Some((bop, s)) => {
                let rest = sym(s, aw)?.0;
                let (rest, right) = union_expr(rest)?;
                left = binary(bop, left, right);
                input = rest;
            }
            None => break,
        }
    }
    Ok((input, left))
}

fn union_expr(input: &str) -> PResult<'_, Expression> {
    let (mut input, mut left) = type_expr(input)?;
    loop {
        let (aw, _) = ws(input)?;
        if sym("|", aw).is_ok() {
            let rest = sym("|", aw)?.0;
            let (rest, right) = type_expr(rest)?;
            left = binary(BinaryOp::Union, left, right);
            input = rest;
        } else {
            break;
        }
    }
    Ok((input, left))
}

fn type_expr(input: &str) -> PResult<'_, Expression> {
    let (mut input, mut left) = additive_expr(input)?;
    loop {
        let (aw, _) = ws(input)?;
        let op = if keyword("is", aw).is_ok() {
            Some((TypeOperator::Is, "is"))
        } else if keyword("as", aw).is_ok() {
            Some((TypeOperator::As, "as"))
        } else {
            None
        };
        match op {
            Some((top, word)) => {
                let rest = keyword(word, aw)?.0;
                let (rest, ty) = type_specifier(rest)?;
                left = Expression::TypeOp {
                    op: top,
                    operand: Box::new(left),
                    type_specifier: ty,
                };
                input = rest;
            }
            None => break,
        }
    }
    Ok((input, left))
}

fn additive_expr(input: &str) -> PResult<'_, Expression> {
    let (mut input, mut left) = multiplicative_expr(input)?;
    loop {
        let (aw, _) = ws(input)?;
        let op = if sym("+", aw).is_ok() {
            Some((BinaryOp::Add, "+"))
        } else if sym("-", aw).is_ok() {
            Some((BinaryOp::Sub, "-"))
        } else if sym("&", aw).is_ok() {
            Some((BinaryOp::Concat, "&"))
        } else {
            None
        };
        match op {
            Some((bop, s)) => {
                let rest = sym(s, aw)?.0;
                let (rest, right) = multiplicative_expr(rest)?;
                left = binary(bop, left, right);
                input = rest;
            }
            None => break,
        }
    }
    Ok((input, left))
}

fn multiplicative_expr(input: &str) -> PResult<'_, Expression> {
    let (mut input, mut left) = polarity_expr(input)?;
    loop {
        let (aw, _) = ws(input)?;
        let op = if sym("*", aw).is_ok() {
            Some((BinaryOp::Mul, Token::Sym("*")))
        } else if sym("/", aw).is_ok() {
            Some((BinaryOp::Div, Token::Sym("/")))
        } else if keyword("div", aw).is_ok() {
            Some((BinaryOp::IntDiv, Token::Kw("div")))
        } else if keyword("mod", aw).is_ok() {
            Some((BinaryOp::Mod, Token::Kw("mod")))
        } else {
            None
        };
        match op {
            Some((bop, tok)) => {
                let rest = tok.consume(aw)?;
                let (rest, right) = polarity_expr(rest)?;
                left = binary(bop, left, right);
                input = rest;
            }
            None => break,
        }
    }
    Ok((input, left))
}

enum Token {
    Sym(&'static str),
    Kw(&'static str),
}

impl Token {
    fn consume<'a>(&self, input: &'a str) -> Result<&'a str, nom::Err<Error<&'a str>>> {
        match self {
            Token::Sym(s) => Ok(sym(s, input)?.0),
            Token::Kw(k) => Ok(keyword(k, input)?.0),
        }
    }
}

fn polarity_expr(input: &str) -> PResult<'_, Expression> {
    let (aw, _) = ws(input)?;
    if let Ok((rest, _)) = sym("-", aw) {
        let (rest, operand) = polarity_expr(rest)?;
        return Ok((
            rest,
            Expression::Unary {
                op: UnaryOp::Neg,
                operand: Box::new(operand),
            },
        ));
    }
    if let Ok((rest, _)) = sym("+", aw) {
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
        let (aw, _) = ws(input)?;
        if let Ok((rest, _)) = sym(".", aw) {
            let (rest, node) = invocation_after_dot(rest, left)?;
            left = node;
            input = rest;
            continue;
        }
        if let Ok((rest, _)) = sym("[", aw) {
            let (rest, index) = expression(rest)?;
            let (rest, _) = ws(rest)?;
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
    let (aw, _) = ws(input)?;
    if let Ok((rest, _)) = sym("(", aw) {
        let (rest, args) = arg_list(rest)?;
        let (rest, _) = ws(rest)?;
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
    let (aw, _) = ws(input)?;
    if aw.starts_with(')') {
        return Ok((input, Vec::new()));
    }
    let (mut input, first) = expression(input)?;
    let mut args = vec![first];
    loop {
        let (aw, _) = ws(input)?;
        if let Ok((rest, _)) = sym(",", aw) {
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
    let (input, _) = ws(input)?;

    // Parenthesized expression.
    if let Ok((rest, _)) = sym("(", input) {
        let (rest, expr) = expression(rest)?;
        let (rest, _) = ws(rest)?;
        let (rest, _) = sym(")", rest)?;
        return Ok((rest, expr));
    }

    // Empty collection literal `{}` (whitespace allowed between braces).
    if let Ok((rest, _)) = sym("{", input) {
        let (rest, _) = ws(rest)?;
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
        let (rest, s) = string_literal(input)?;
        return Ok((rest, Expression::String(s)));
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
    let (after, name) = identifier(input)?;
    let (aw, _) = ws(after)?;
    if let Ok((rest, _)) = sym("(", aw) {
        let (rest, args) = arg_list(rest)?;
        let (rest, _) = ws(rest)?;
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
    Ok((after, Expression::Identifier(name)))
}

fn external_constant(input: &str) -> PResult<'_, Expression> {
    if input.starts_with('\'') {
        let (rest, s) = string_literal(input)?;
        Ok((rest, Expression::Variable(s)))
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
    let (input, (num_expr, num_text)) = number(input)?;

    // Attempt a unit to form a quantity. A UCUM unit is a quoted string; a
    // calendar unit is one of the reserved keywords.
    let (aw, _) = ws(input)?;
    if aw.starts_with('\'') {
        let (rest, unit) = string_literal(aw)?;
        return Ok((
            rest,
            Expression::Quantity {
                value: num_text,
                unit,
                ucum: true,
            },
        ));
    }
    for unit in CALENDAR_UNITS {
        if let Ok((rest, _)) = keyword(unit, aw) {
            return Ok((
                rest,
                Expression::Quantity {
                    value: num_text,
                    unit: (*unit).to_string(),
                    ucum: false,
                },
            ));
        }
    }

    Ok((input, num_expr))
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
            let rest2 = &after_dot[frac_end..];
            return Ok((rest2, (Expression::Decimal(text.clone()), text)));
        }
    }

    let text = int_part.to_string();
    match int_part.parse::<i64>() {
        Ok(v) => Ok((rest, (Expression::Integer(v), text))),
        Err(_) => Ok((rest, (Expression::Decimal(text.clone()), text))),
    }
}

/// Parse a single-quoted string literal, decoding escape sequences. Assumes the
/// leading `'` is present.
fn string_literal(input: &str) -> PResult<'_, String> {
    let bytes = input.as_bytes();
    debug_assert_eq!(bytes.first(), Some(&b'\''));
    let mut out = String::new();
    let mut chars = input[1..].char_indices();
    while let Some((_, c)) = chars.next() {
        match c {
            '\'' => {
                // Compute the remaining slice after the closing quote.
                let consumed = input.len() - chars.as_str().len();
                return Ok((&input[consumed..], out));
            }
            '\\' => {
                let (_, esc) = chars.next().ok_or_else(|| fail(input))?;
                match esc {
                    '\'' => out.push('\''),
                    '"' => out.push('"'),
                    '`' => out.push('`'),
                    '/' => out.push('/'),
                    '\\' => out.push('\\'),
                    'r' => out.push('\r'),
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    'f' => out.push('\u{000C}'),
                    'u' => {
                        let mut hex = String::new();
                        for _ in 0..4 {
                            let (_, h) = chars.next().ok_or_else(|| fail(input))?;
                            hex.push(h);
                        }
                        let code = u32::from_str_radix(&hex, 16).map_err(|_| fail(input))?;
                        let ch = char::from_u32(code).ok_or_else(|| fail(input))?;
                        out.push(ch);
                    }
                    _ => return Err(fail(input)),
                }
            }
            other => out.push(other),
        }
    }
    // Reached end of input without a closing quote.
    Err(fail(input))
}

/// Parse a `@`-prefixed date, date-time, or time literal. The `@` (and `T` for
/// time) is stripped; the remaining textual form is stored for later semantic
/// parsing.
fn datetime_literal(input: &str) -> PResult<'_, Expression> {
    let rest = &input[1..]; // drop '@'

    // Time literal: `@T...`
    if let Some(after_t) = rest.strip_prefix('T') {
        let (rest2, time) = take_time(after_t)?;
        if time.is_empty() {
            return Err(fail(input));
        }
        return Ok((rest2, Expression::Time(time.to_string())));
    }

    // Date, optionally extended to a date-time with `T`.
    let (rest, date) = take_date(rest)?;
    if date.is_empty() {
        return Err(fail(input));
    }
    if let Some(after_t) = rest.strip_prefix('T') {
        let (rest2, time) = take_time(after_t)?;
        let mut text = String::with_capacity(date.len() + 1 + time.len());
        text.push_str(date);
        text.push('T');
        text.push_str(time);
        return Ok((rest2, Expression::DateTime(text)));
    }
    Ok((rest, Expression::Date(date.to_string())))
}

/// Take the date portion `YYYY(-MM(-DD)?)?` and return it with the remainder.
fn take_date(input: &str) -> PResult<'_, &str> {
    let end = input
        .find(|c: char| !(c.is_ascii_digit() || c == '-'))
        .unwrap_or(input.len());
    Ok((&input[end..], &input[..end]))
}

/// Take the time portion `HH(:MM(:SS(.fff)?)?)?` with optional timezone
/// (`Z` or `±HH:MM`) and return it with the remainder.
fn take_time(input: &str) -> PResult<'_, &str> {
    // Time digits, colons, and a fractional dot.
    let mut end = input
        .find(|c: char| !(c.is_ascii_digit() || c == ':' || c == '.'))
        .unwrap_or(input.len());
    // Timezone offset.
    let after = &input[end..];
    if let Some(tz) = after.strip_prefix('Z') {
        end = input.len() - tz.len();
    } else if after.starts_with('+') || after.starts_with('-') {
        let tz_end = after[1..]
            .find(|c: char| !(c.is_ascii_digit() || c == ':'))
            .map(|p| p + 1)
            .unwrap_or(after.len());
        end += tz_end;
    }
    Ok((&input[end..], &input[..end]))
}

/// Parse a possibly-qualified type name, e.g. `System.Boolean`.
fn type_specifier(input: &str) -> PResult<'_, String> {
    let (mut input, first) = identifier(input)?;
    let mut out = first;
    loop {
        let (aw, _) = ws(input)?;
        if let Some(after_dot) = aw.strip_prefix('.')
            && let Ok((rest, part)) = identifier(after_dot)
        {
            out.push('.');
            out.push_str(&part);
            input = rest;
            continue;
        }
        break;
    }
    Ok((input, out))
}

fn binary(op: BinaryOp, left: Expression, right: Expression) -> Expression {
    Expression::Binary {
        op,
        left: Box::new(left),
        right: Box::new(right),
    }
}
