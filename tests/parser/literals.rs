//! Literal terms: empty, boolean, numbers, strings, quantities, date/time,
//! variables and special variables.

use crate::common::id;
use axon::parse;
use axon::parser::ast::Expression;

#[test]
fn parses_empty_literal() {
    assert_eq!(parse("{}").unwrap(), Expression::Empty);
    assert_eq!(parse("{ }").unwrap(), Expression::Empty);
}

#[test]
fn parses_boolean_literals() {
    assert_eq!(parse("true").unwrap(), Expression::Boolean(true));
    assert_eq!(parse("false").unwrap(), Expression::Boolean(false));
}

#[test]
fn boolean_prefix_is_not_a_keyword() {
    // `trueish` is an identifier, not `true` + `ish`.
    assert_eq!(parse("trueish").unwrap(), id("trueish"));
}

#[test]
fn parses_integer_and_decimal() {
    assert_eq!(parse("7").unwrap(), Expression::Integer(7));
    assert_eq!(
        parse("7.3").unwrap(),
        Expression::Decimal("7.3".to_string())
    );
}

#[test]
fn parses_string_with_escapes() {
    // a\b'"`<CR><LF><TAB>e  (e == 'e')
    let expr = parse(r#"'a\\b\'\"\`\r\n\te'"#).unwrap();
    assert_eq!(expr, Expression::String("a\\b'\"`\r\n\te".to_string()));
}

#[test]
fn parses_quantity_with_calendar_unit() {
    assert_eq!(
        parse("2 years").unwrap(),
        Expression::Quantity {
            value: "2".to_string(),
            unit: "years".to_string(),
            ucum: false,
        }
    );
}

#[test]
fn parses_quantity_with_ucum_unit() {
    assert_eq!(
        parse("2 'mo'").unwrap(),
        Expression::Quantity {
            value: "2".to_string(),
            unit: "mo".to_string(),
            ucum: true,
        }
    );
}

#[test]
fn parses_date_time_and_time_literals() {
    assert_eq!(
        parse("@2019").unwrap(),
        Expression::Date("2019".to_string())
    );
    assert_eq!(
        parse("@2019-02-03T01:00Z").unwrap(),
        Expression::DateTime("2019-02-03T01:00Z".to_string())
    );
    assert_eq!(
        parse("@2019-02-02T21:00-04:00").unwrap(),
        Expression::DateTime("2019-02-02T21:00-04:00".to_string())
    );
    assert_eq!(
        parse("@T12:00").unwrap(),
        Expression::Time("12:00".to_string())
    );
}

#[test]
fn parses_variables_and_specials() {
    assert_eq!(
        parse("%context").unwrap(),
        Expression::Variable("context".to_string())
    );
    assert_eq!(
        parse("%'us-zip'").unwrap(),
        Expression::Variable("us-zip".to_string())
    );
    assert_eq!(parse("$this").unwrap(), Expression::This);
    assert_eq!(parse("$index").unwrap(), Expression::Index);
    assert_eq!(parse("$total").unwrap(), Expression::Total);
}
