#[derive(Debug, Clone, PartialEq)]
pub enum Expression {
    // Basic Literals
    String(String),
    Integer(i64),
    Boolean(bool),
    Identifer(String),

    //Path
    Path(Box<Expression>, String),
    MethodCall(Box<Expression>, String), // obj.first()
}

#[derive(Debug)]
pub enum PathSegment {
    Field(String), // .name
    Method(String, Vec<Expression>),
}

pub fn apply_segment(acc: Expression, segment: PathSegment) -> Expression {
    match segment {
        PathSegment::Field(name) => Expression::Path(Box::new(acc), name),
        PathSegment::Method(name, _args) => Expression::MethodCall(Box::new(acc), name),
    }
}
