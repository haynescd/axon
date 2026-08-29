# Stage 2 Worksheet — Value Model & Navigation (Rust learning edition)

You're building the **evaluator**: the part that takes the `Expression` tree the
parser already produces and runs it against a FHIR resource to get results.

This is written as a set of milestones **for you to implement**. Each one gives
you the goal, the Rust concepts you'll practice, the shape of the code (function
signatures, not the bodies), and a test that tells you when it's done. Work them
in order — each builds on the last.

> **How to work:** After every small change run `cargo test`. Write the test
> *first* when you can, watch it fail, then make it pass. Commit after each
> milestone. If `cargo clippy` complains, read the suggestion — it's usually
> teaching you idiomatic Rust.

## A deliberate simplification for learning

FHIR nodes wrap parsed JSON (`serde_json::Value`). There are two ways to hold
that in our own `Value` type:

- **Owned** — `Node(serde_json::Value)`, cloning the JSON as we navigate. Simple,
  no lifetimes. **Start here.**
- **Borrowed** — `Node(&'a serde_json::Value)`, zero-copy but threads a lifetime
  through the whole evaluator. This is Stretch Goal A at the end.

Doing the owned version first means you get a working, tested evaluator without
fighting the borrow checker. Converting to borrowed later is then a focused
lesson in lifetimes.

---

## Milestone 0 — Orient yourself

**Goal:** understand what you're feeding the evaluator.

- Read `src/parser/ast.rs` — this is the `Expression` enum you'll `match` on.
- Read `docs/parser-ladder.md` for how expressions nest.
- Run `cargo test` and make sure everything is green before you start.

> **Rust concepts:** modules (`mod`, `pub mod`, `use`), running tests.

---

## Milestone 1 — The `Value` type

**Goal:** define what a FHIRPath value is.

Create `src/value.rs` and register it in `src/lib.rs` with `pub mod value;`.

```rust
// src/value.rs

/// A single FHIRPath value. A FHIRPath expression always works on a
/// *collection* of these (see `Collection`).
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Boolean(bool),
    Integer(i64),
    /// A decimal, kept as exact source text for now (real arithmetic is Stage 5).
    Decimal(String),
    Str(String),
    /// A FHIR node: a piece of the input JSON. Owned (cloned) for now.
    Node(serde_json::Value),
}

/// FHIRPath's unit of data. The empty collection is an empty `Vec`.
pub type Collection = Vec<Value>;
```

> **Rust concepts:** enums that carry data, `type` aliases, `#[derive(...)]`
> (Debug for `{:?}` printing, Clone so values can be copied, PartialEq so `==`
> and `assert_eq!` work). Note we named the string variant `Str` to avoid
> confusion with `serde_json::Value::String`.

**Verify:**
```rust
#[test]
fn values_compare() {
    assert_eq!(Value::Integer(7), Value::Integer(7));
    assert_ne!(Value::Integer(7), Value::Integer(8));
}
```
`cargo test` should build and pass. (You'll need `serde_json` — it's already in
`Cargo.toml`.)

---

## Milestone 2 — Evaluate literals

**Goal:** turn a literal `Expression` into a `Collection`.

First extend the error type. In `src/error.rs`, add a variant:

```rust
pub enum AxonError {
    Parse { message: String, remaining: String },
    Eval { message: String },   // <-- add this
}
```
Update the `Display` impl to handle it (follow the pattern that's already there).

Now create `src/eval.rs` (`pub mod eval;` in `lib.rs`) with the central function:

```rust
use crate::error::AxonError;
use crate::parser::ast::Expression;
use crate::value::{Collection, Value};

/// Evaluate `expr` against an `input` collection, producing an output
/// collection. Every FHIRPath expression takes a collection and returns one.
pub fn eval(expr: &Expression, input: &Collection) -> Result<Collection, AxonError> {
    match expr {
        Expression::Empty => Ok(vec![]),
        Expression::Boolean(b) => Ok(vec![Value::Boolean(*b)]),
        Expression::Integer(n) => Ok(vec![Value::Integer(*n)]),
        Expression::Decimal(text) => Ok(vec![Value::Decimal(text.clone())]),
        Expression::String(text) => Ok(vec![Value::Str(text.clone())]),

        // Everything else is not implemented yet — fail loudly so tests that
        // need it are obviously unsupported (later milestones fill these in).
        other => Err(AxonError::Eval {
            message: format!("not yet supported: {other:?}"),
        }),
    }
}
```

> **Rust concepts:** `match` on an enum (the compiler forces you to handle every
> case — the `other =>` arm is the catch-all), the `Result` type, `Ok`/`Err`,
> `*b` to copy a value out of a `&bool` reference, `.clone()` for owned `String`s,
> and `format!` with an inline `{other:?}`.

> **Why pass `input` if literals ignore it?** Because navigation (Milestone 4)
> *does* need it — `name` means "the `name` field of the current input". Keeping
> one uniform signature now saves a rewrite later.

**Verify:** parse then eval, end to end. The input collection doesn't matter for
literals, so pass an empty one:
```rust
#[test]
fn evaluates_integer_literal() {
    let expr = axon::parse("7").unwrap();
    let result = axon::eval::eval(&expr, &vec![]).unwrap();
    assert_eq!(result, vec![Value::Integer(7)]);
}
```

---

## Milestone 3 — The `evaluate` entry point

**Goal:** `evaluate(resource, "true")` — wire parsing to evaluation and build the
root collection.

In `src/lib.rs`:

```rust
use crate::value::Value;

/// Parse and evaluate a FHIRPath expression against a FHIR resource.
pub fn evaluate(
    resource: &serde_json::Value,
    path: &str,
) -> Result<Vec<Value>, crate::error::AxonError> {
    let expr = parser::parse(path)?;
    let root: Vec<Value> = vec![Value::Node(resource.clone())];
    eval::eval(&expr, &root)
}
```

> **Rust concepts:** the `?` operator (returns early if `parse` gives `Err`,
> unwraps the `Ok` otherwise — note both functions return `Result<_, AxonError>`,
> which is what makes `?` line up), building a `Vec` with the `vec![]` macro, and
> `.clone()` to own a copy of the caller's JSON (so we never mutate theirs).

**Verify** using the `serde_json::json!` macro to build a resource:
```rust
#[test]
fn evaluates_against_a_resource() {
    let patient = serde_json::json!({ "resourceType": "Patient" });
    assert_eq!(axon::evaluate(&patient, "true").unwrap(), vec![Value::Boolean(true)]);
}
```

---

## Milestone 4 — Member navigation (the heart of Stage 2)

**Goal:** `Patient.name.family`, `name.given`, in document order.

This is the milestone where you'll practice iterators. Add two cases to your
`match` in `eval`: `Expression::Identifier` and `Expression::Path`. Both lean on
one helper you'll write:

```rust
/// Navigate the `field` of every node in `input`, flattening arrays in
/// document order. Non-object nodes, and nodes lacking the field, contribute
/// nothing.
fn navigate(input: &Collection, field: &str) -> Collection {
    let mut out = Vec::new();
    for value in input {
        if let Value::Node(json) = value {
            if let Some(child) = json.get(field) {
                match child {
                    serde_json::Value::Array(items) => {
                        for item in items {
                            out.push(Value::Node(item.clone()));
                        }
                    }
                    _ => out.push(Value::Node(child.clone())),
                }
            }
        }
    }
    out
}
```

> **Rust concepts:** `if let` to match one enum case, `serde_json::Value::get`
> (returns `Option<&Value>` for object fields), matching on the JSON's own
> variants (`Array`), pushing onto a `Vec`. Once this works, try rewriting the
> loop with iterator adapters (`.iter().filter_map(...).flat_map(...)`) — same
> result, more idiomatic. That rewrite is itself a good exercise.

Now the two expression cases:

```rust
Expression::Identifier(name) => {
    // Leading resource-type qualifier: `Patient.name` on a Patient resource
    // means "this resource", not a field called Patient.
    let mut out = Vec::new();
    for value in input {
        if let Value::Node(json) = value {
            let is_type_match = json.get("resourceType").and_then(|v| v.as_str())
                == Some(name.as_str());
            if is_type_match {
                out.push(value.clone());          // pass the node through
            } else {
                out.extend(navigate(&vec![value.clone()], name)); // field access
            }
        }
    }
    Ok(out)
}

Expression::Path { base, field } => {
    let base_result = eval(base, input)?;     // recurse!
    Ok(navigate(&base_result, field))
}
```

> **Rust concepts:** recursion over the tree (`eval(base, input)?`), `Option`
> combinators (`.and_then`, `.as_str`), `Vec::extend`. Notice how `Path` just
> evaluates its `base` and then navigates — that recursion is the whole engine.

**Verify** with a realistic patient (borrow one from `tests/resources/` later):
```rust
#[test]
fn navigates_nested_fields_in_order() {
    let patient = serde_json::json!({
        "resourceType": "Patient",
        "name": [{ "given": ["Peter", "James"], "family": "Chalmers" }]
    });
    assert_eq!(
        axon::evaluate(&patient, "Patient.name.given").unwrap(),
        vec![Value::Node(serde_json::json!("Peter")),
             Value::Node(serde_json::json!("James"))]
    );
}
```
Also test: `name.family` (without the `Patient.` qualifier) still works;
navigating a missing field returns `vec![]`.

---

## Milestone 5 — Indexer and singleton evaluation

**Goal:** `name[0]`, and out-of-range → empty.

You need a helper that reduces a collection to a single integer (FHIRPath calls
this *singleton evaluation*):

```rust
/// A collection used where a single integer is expected: one Integer -> that
/// number; empty -> None; anything else -> an error.
fn singleton_integer(coll: &Collection) -> Result<Option<i64>, AxonError> {
    match coll.as_slice() {
        [] => Ok(None),
        [Value::Integer(n)] => Ok(Some(*n)),
        _ => Err(AxonError::Eval { message: "expected a single integer".into() }),
    }
}
```

Then the `Indexer` case:

```rust
Expression::Indexer { base, index } => {
    let base_result = eval(base, input)?;
    let idx = eval(index, input)?;
    match singleton_integer(&idx)? {
        Some(n) if n >= 0 => Ok(base_result.into_iter()
            .nth(n as usize)         // 0-based; None if out of range
            .into_iter()             // Option -> iterator of 0 or 1
            .collect()),
        _ => Ok(vec![]),             // empty index, or negative -> empty
    }
}
```

> **Rust concepts:** matching on a slice pattern (`[]`, `[one]`, `_`), `.into()`
> for `&str -> String`, `Iterator::nth`, the trick that `Option` is iterable so
> `.into_iter().collect()` turns `Some(x)`/`None` into a 1- or 0-element `Vec`,
> and the `n as usize` cast.

**Verify:** `name[0]` returns the first name; `name[99]` returns `vec![]`.

---

## Milestone 6 — `compile` (parse once, run many)

**Goal:** parse an expression once, evaluate it against many resources.

```rust
pub struct Compiled {
    ast: parser::ast::Expression,
}

pub fn compile(path: &str) -> Result<Compiled, error::AxonError> {
    Ok(Compiled { ast: parser::parse(path)? })
}

impl Compiled {
    pub fn evaluate(&self, resource: &serde_json::Value) -> Result<Vec<Value>, error::AxonError> {
        let root = vec![Value::Node(resource.clone())];
        eval::eval(&self.ast, &root)
    }
}
```

> **Rust concepts:** defining a `struct`, methods via `impl`, `&self` (borrowing
> the compiled expression so you can call `evaluate` repeatedly). This is the
> same pattern as `String`/`Vec` methods you've already used.

**Verify:** `compile("name.given")` once, then `.evaluate(&patientA)` and
`.evaluate(&patientB)` — two resources, one parse.

---

## Milestone 7 — The conformance harness (bigger; do after the core is solid)

**Goal:** run the same YAML test cases the Python reference uses, so "how much of
FHIRPath works" becomes a number.

1. Add a **dev-dependency** for YAML in `Cargo.toml` under `[dev-dependencies]`
   (test-only, so it doesn't affect the shipped crate): a maintained crate such
   as `serde_yaml_ng`.
2. Copy `tests/cases/3.2_paths.yaml` and the resources it references from the
   `fhirpath-py` repo into `axon/tests/cases/` and `axon/tests/resources/`.
3. Write `tests/conformance.rs` that: reads the YAML, and for each case loads the
   resource, calls `axon::evaluate`, and compares to the expected `result` (or
   asserts an `Err` when the case says `error: true`).
4. Cases that need features you haven't built yet: skip them for now (match on
   the ones you support, or add a `disable` check) and keep a count.

> **Rust concepts:** dev-dependencies vs dependencies, integration tests in
> `tests/`, deserializing with serde, comparing your `Value` results to expected
> data. This milestone is the most open-ended — treat it as a capstone.

---

## Stretch goals (each teaches one Rust idea)

- **A. Borrow instead of clone.** Change `Value::Node(serde_json::Value)` to
  `Value::Node(&'a serde_json::Value)` and thread the `'a` lifetime through
  `Value`, `Collection`, `eval`, and `evaluate`. This is *the* lifetimes
  exercise. Expect the compiler to fight you; read its messages carefully.
- **B. `impl Display for Value`** so results print nicely — practice with the
  `std::fmt` trait.
- **C. Replace clones with `Rc<serde_json::Value>`** — learn reference counting
  as a middle ground between owned and borrowed.

---

## How you'll know Stage 2 is done

- `Patient.name.family`, `name.given` (document order), and `name[0]`
  (with out-of-range → empty) all work, tested.
- The resource-type qualifier (`Patient.`) passes the node through.
- `compile` parses once and evaluates many resources.
- The input resource is never mutated (guaranteed for free while you clone; keep
  it true if you attempt Stretch A).
- `cargo test`, `cargo clippy -- -D warnings`, and `cargo fmt --check` are clean.

When you hit something the worksheet doesn't cover, or want a concept explained
before you attempt it, ask — I can explain without writing the solution for you.
```
