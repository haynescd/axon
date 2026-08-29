//! The FHIRPath abstract syntax tree produced by [`crate::parser::parse`].
//!
//! The tree is a single recursive [`Expression`] enum. Navigation (`a.b`),
//! function invocation (`a.f(x)` and bare `f(x)`), indexing (`a[0]`), unary and
//! binary operators, and `is`/`as` type operations are all represented as
//! variants that nest `Expression`s, so operator precedence is encoded purely
//! by tree shape.

/// Unary prefix operators (`+`, `-`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    Pos,
    Neg,
}

/// Binary operators, grouped by their FHIRPath precedence tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    // multiplicative
    Mul,
    Div,
    IntDiv, // `div`
    Mod,    // `mod`
    // additive
    Add,
    Sub,
    Concat, // `&`
    // union
    Union, // `|`
    // inequality
    Lt,
    Gt,
    Le,
    Ge,
    // equality
    Eq,
    Equiv,    // `~`
    NotEq,    // `!=`
    NotEquiv, // `!~`
    // membership
    In,
    Contains,
    // boolean logic
    And,
    Or,
    Xor,
    Implies,
}

/// The `is` / `as` type operators (keyword form).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypeOperator {
    Is,
    As,
}

/// A parsed FHIRPath expression node.
#[derive(Debug, Clone, PartialEq)]
pub enum Expression {
    // --- Literals ---
    /// The empty collection literal `{}`.
    Empty,
    Boolean(bool),
    Integer(i64),
    /// A decimal literal, kept as its exact source text (no float rounding).
    /// Numeric parsing is deferred to a later stage.
    Decimal(String),
    String(String),
    /// A quantity literal such as `2 'mg'` or `2 years`.
    Quantity {
        /// The numeric value, as exact source text.
        value: String,
        /// The unit token, without surrounding quotes.
        unit: String,
        /// `true` when the unit was a quoted UCUM string (`'mg'`), `false` for a
        /// calendar-duration keyword (`years`). Preserves the distinction the
        /// engine needs for calendar-vs-definite duration semantics later.
        ucum: bool,
    },
    /// A date literal (`@2019`), stored as the text after `@`.
    Date(String),
    /// A date-time literal (`@2019-02-03T01:00Z`), stored as the text after `@`.
    DateTime(String),
    /// A time literal (`@T12:00`), stored as the text after `@T`.
    Time(String),

    // --- References ---
    /// A bare identifier term, e.g. the leading `Patient` in `Patient.name`.
    Identifier(String),
    /// An environment variable reference, e.g. `%context` (stored without `%`).
    Variable(String),
    /// The `$this` special variable.
    This,
    /// The `$index` special variable.
    Index,
    /// The `$total` special variable.
    Total,

    // --- Composite ---
    /// Member navigation `base.field`.
    Path {
        base: Box<Expression>,
        field: String,
    },
    /// A function invocation. `base` is `Some` for method form (`base.name(..)`)
    /// and `None` for a bare call (`name(..)`).
    Function {
        base: Option<Box<Expression>>,
        name: String,
        args: Vec<Expression>,
    },
    /// Indexer `base[index]`.
    Indexer {
        base: Box<Expression>,
        index: Box<Expression>,
    },
    /// A unary prefix operation.
    Unary {
        op: UnaryOp,
        operand: Box<Expression>,
    },
    /// A binary operation.
    Binary {
        op: BinaryOp,
        left: Box<Expression>,
        right: Box<Expression>,
    },
    /// An `is` / `as` type operation (keyword form). `type_specifier` is the
    /// possibly-qualified type name (e.g. `System.Boolean`).
    TypeOp {
        op: TypeOperator,
        operand: Box<Expression>,
        type_specifier: String,
    },
}

impl Expression {
    /// Convenience constructor for a boxed [`Expression::Path`].
    pub fn path(base: Expression, field: impl Into<String>) -> Expression {
        Expression::Path {
            base: Box::new(base),
            field: field.into(),
        }
    }
}
