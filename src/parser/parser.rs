use crate::parser::ast::{Expression, PathSegment, apply_segment};
use nom::{
    IResult, Parser,
    branch::alt,
    bytes::complete::take_until,
    character::complete::{alpha1, char},
    multi::fold_many0,
    sequence::preceded,
};

fn parse_fhir_path(input: &str) -> IResult<&str, Expression> {
    alt((parse_string_literal, parse_path_expression)).parse(input)
}

fn parse_string_literal(input: &str) -> IResult<&str, Expression> {
    let (input, _) = char('\'')(input)?;
    let (input, content) = take_until("'")(input)?;
    let (input, _) = char('\'')(input)?;
    Ok((input, Expression::String(content.to_string())))
}

fn parse_identifier(input: &str) -> IResult<&str, Expression> {
    let (input, identifier) = alpha1(input)?;
    Ok((input, Expression::Identifer(identifier.to_string())))
}

fn parse_path_expression(input: &str) -> IResult<&str, Expression> {
    let (input, base) = parse_identifier(input)?;

    fold_many0(
        parse_path_segment,
        || base.clone(),
        |acc, path_segment| apply_segment(acc, path_segment),
    )
    .parse(input)
}

fn parse_path_segment(input: &str) -> IResult<&str, PathSegment> {
    preceded(char('.'), alt((parse_method_segment, parse_field_segment))).parse(input)
}

fn parse_method_segment(input: &str) -> IResult<&str, PathSegment> {
    let (input, method_name) = alpha1(input)?;
    let (input, _) = char('(')(input)?;
    let (input, _) = char(')')(input)?;
    Ok((input, PathSegment::Method(method_name.to_string(), vec![])))
}

fn parse_field_segment(input: &str) -> IResult<&str, PathSegment> {
    let (input, field_name) = alpha1(input)?;
    Ok((input, PathSegment::Field(field_name.to_string())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_fhir_path_with_expression() {
        let (remaining, parsed) = parse_fhir_path("Patient.name.family").unwrap();

        assert!(remaining.is_empty());

        let base = Expression::Identifer("Patient".to_string());
        let name = Expression::Path(Box::new(base), "name".to_string());
        let family = Expression::Path(Box::new(name), "family".to_string());
        assert_eq!(parsed, family);
    }

    #[test]
    fn test_parse_fhir_path_with_literal() {
        let (remaining, parsed) = parse_fhir_path("'Test'").unwrap();

        assert!(remaining.is_empty());

        let expected = Expression::String("Test".to_string());
        assert_eq!(parsed, expected);
    }

    #[test]
    fn test_parse_path_expression_only_fields() {
        let (remaining, parsed) = parse_path_expression("Patient.name.family").unwrap();

        assert!(remaining.is_empty());

        let base = Expression::Identifer("Patient".to_string());
        let name = Expression::Path(Box::new(base), "name".to_string());
        let family = Expression::Path(Box::new(name), "family".to_string());
        assert_eq!(parsed, family);
    }

    #[test]
    fn test_parse_path_expression() {
        let (remaining, parsed) = parse_path_expression("Patient.address.line.first()").unwrap();

        assert!(remaining.is_empty());

        let base = Expression::Identifer("Patient".to_string());
        let exp1 = Expression::Path(Box::new(base), "address".to_string());
        let exp2 = Expression::Path(Box::new(exp1), "line".to_string());
        let expected = Expression::MethodCall(Box::new(exp2), "first".to_string());
        assert_eq!(parsed, expected);
    }

    #[test]
    fn test_string_literal() {
        let (remaining, parsed) = parse_string_literal("'Hello'").unwrap();

        assert!(remaining.is_empty());
        match parsed {
            Expression::String(input) => {
                assert_eq!("Hello".to_string(), input);
            }

            _ => {
                panic!("Expected literal")
            }
        }
    }

    #[test]
    fn test_parse_field_segment() {
        let (remaining, parsed) = parse_field_segment("path").unwrap();

        assert!(remaining.is_empty());
        match parsed {
            PathSegment::Field(input) => {
                assert_eq!("path".to_string(), input);
            }

            _ => {
                panic!("Expected literal")
            }
        }
    }

    #[test]
    fn test_parse_method_segment() {
        let (remaining, parsed) = parse_method_segment("first()").unwrap();

        assert!(remaining.is_empty());
        match parsed {
            PathSegment::Method(input, _expr) => {
                assert_eq!("first".to_string(), input);
            }
            _ => {
                panic!("Expected method")
            }
        }
    }

    #[test]
    fn test_parse_path_segment() {
        let (remaining, parsed) = parse_path_segment(".first()").unwrap();

        assert!(remaining.is_empty());
        if let PathSegment::Method(input, _expr) = parsed {
            assert_eq!(input, "first");
        } else {
            panic!("Expected PathSegment::Method first, but got {:?}", parsed);
        }
    }
}
