# The FHIRPath Precedence Ladder

A reference for axon's parser, [`src/parser/mod.rs`](../src/parser/mod.rs).

The parser is built with [`nom`] combinators. Each rung of the ladder is **one
function**: it parses the rung *below* it as its operand, then collects and folds
its own operators — so calling down the ladder means climbing to tighter-binding
operators, and the returned tree's shape *is* the precedence. No separate
precedence pass exists.

Read top to bottom: `implies` binds loosest, `term` (the leaves) binds tightest.

## The ladder

```text
expression                                          binds LOOSEST
└─ implies_expr          implies
   └─ or_expr            or  xor
      └─ and_expr        and
         └─ membership_expr    in  contains
            └─ equality_expr   =  ~  !=  !~
               └─ inequality_expr   <=  >=  <  >
                  └─ union_expr     |
                     └─ type_expr   is  as              (RHS is a type name)
                        └─ additive_expr        +  -  &
                           └─ multiplicative_expr   *  /  div  mod
                              └─ polarity_expr   unary + -   (prefix, self-recursive)
                                 └─ postfix_expr   .field  .fn()  [ ]
                                    └─ term    literals · ids · (…)   binds TIGHTEST
```

`expression` is a pass-through to rung 1. Every step down the chain is one step
tighter in binding.

## Levels

| # | Function | Operators | Assoc | Example | Notes |
|---|----------|-----------|-------|---------|-------|
| 01 | `implies_expr` | `implies` | left | `a.exists() implies b.exists()` | |
| 02 | `or_expr` | `or` `xor` | left | `active or deceased` | looser than `and`: `a or b and c` → `a or (b and c)` |
| 03 | `and_expr` | `and` | left | `gender = 'male' and active` | |
| 04 | `membership_expr` | `in` `contains` | left | `code in %valueset` | |
| 05 | `equality_expr` | `=` `~` `!=` `!~` | left | `use = 'official'` | two-char `!=` / `!~` matched before `=` / `~` |
| 06 | `inequality_expr` | `<=` `>=` `<` `>` | left | `age >= 18` | two-char matched before one-char |
| 07 | `union_expr` | `\|` | left | `name.given \| name.family` | |
| 08 | `type_expr` | `is` `as` | **type op** | `value is Quantity` | RHS is a *type name*, not an expression → `TypeOp` node |
| 09 | `additive_expr` | `+` `-` `&` | left | `given & ' ' & family` | `&` is string concat, distinct from `+` |
| 10 | `multiplicative_expr` | `*` `/` `div` `mod` | left | `7 div 2` | mixes symbol + keyword operators via the `Token` enum |
| 11 | `polarity_expr` | unary `+` `-` | **prefix** | `-7` | recurses into itself; operand descends to postfix, so `.` binds tighter than the sign |
| 12 | `postfix_expr` | `.field` `.fn()` `[ ]` | postfix | `Patient.name.first()[0]` | builds `Path` / `Function` / `Indexer` nodes, left to right |
| 13 | `term` | `42` `'official'` `@2019` `2 'mg'` `true` `{}` `%context` `$this` `(…)` | **leaf** | tried in order (see below) | the tightest-binding level |

### The shared template (every binary tier but `type_expr`)

Each binary tier is the same shape — `many0` collects the operator/operand tail,
then a left fold builds the tree. The real code factors it into a
`binary_tier(input, operand, operator)` helper; a tier just supplies its
next-tighter `operand` parser and an `operator` parser that yields the
`BinaryOp` directly (e.g. `value(BinaryOp::Or, kw("or"))`):

```rust
fn binary_tier(input, operand, operator) -> PResult<Expression> {
    let (input, first) = operand(input)?;                  // 1. higher-precedence operand
    let (input, tail) = many0(pair(operator, operand))     // 2. operator, then another operand
        .parse(input)?;
    let expr = tail.into_iter()
        .fold(first, |left, (op, right)| binary(op, left, right)); // 3. fold left-associatively
    Ok((input, expr))
}
```

- **Tighter operators are grabbed by `operand` in steps 1 and 2**, so they land
  deeper in the tree. That is precedence.
- **The left fold is left-associative** (`a - b - c` → `(a - b) - c`).
- Folding onto `first` by move (rather than a `fold_many0` seed closure) avoids
  cloning the growing left subtree at every tier.

### The three template-breakers

- **`type_expr` (08)** looks binary but its right side is a *type name*
  (`type_specifier`, e.g. `System.Boolean`), producing a `TypeOp` node instead
  of a `Binary`.
- **`polarity_expr` (11)** is the only prefix level. It recurses into *itself*
  for its operand (so `--x` works), and because that operand descends through
  `postfix_expr`, the `.` and `[]` operators bind **tighter** than the unary
  sign. This is why `-7.combine(3)` parses as `-(7.combine(3))`.
- **`term` (13)** is the leaves. Alternatives are tried in a deliberate order so
  ambiguities resolve: `(…)`, `{}`, `%var`, `$this`/`$index`/`$total`, `@date`,
  `'string'`, number/quantity, `true`/`false`, then identifier (which becomes a
  bare `Function` call if a `(` follows). Booleans and numbers are tried before
  identifiers so `trueish` stays an identifier and a digit isn't misread.

## How the ladder shapes the tree

Precedence isn't a separate pass — it falls out of which function consumes a
token first. The tighter operator always lands **deeper** in the AST.

### `1 + 2 * 3` → `1 + (2 * 3)`

`*` sits deeper, so it binds first:

```mermaid
graph TD
    A["+"] --> B["1"]
    A --> C["*"]
    C --> D["2"]
    C --> E["3"]
```

`additive_expr` calls `multiplicative_expr` for its right operand, which swallows
`2 * 3` whole before `+` ever folds.

### `-7.combine(3)` → `-(7.combine(3))`

`.` binds tighter than unary `-`:

```mermaid
graph TD
    A["- (neg)"] --> B[".combine()"]
    B --> C["7 (base)"]
    B --> D["3 (arg)"]
```

`polarity_expr` consumes the `-`, then recurses; `postfix_expr` greedily attaches
`.combine(3)` to `7` before the negation wraps the result. (The spec says this
expression must ultimately *error* — unary minus on a two-element collection —
but that is a runtime error, not a parse error, so it parses fine.)

## Helpers under the ladder

| Helper | Job |
|--------|-----|
| `skip_ws` | Skip whitespace **and** comments — `multispace1` plus `// line` and `/* block */`; an unterminated `/*` is a hard error (`cut`). |
| `ws(inner)` | Lexeme wrapper: skip leading whitespace/comments, then run `inner`. Replaces repeated `preceded(skip_ws, …)`. |
| `kw` | Match a keyword **and** verify the next char isn't an identifier char (so `modem` ≠ `mod` + `em`). |
| `identifier` | A plain `[A-Za-z_][A-Za-z0-9_]*` word (via `recognize`), or a `` `backtick-delimited` `` one. |

A depth guard (`DepthGuard` at `polarity_expr`, the point every descent passes
through) caps nesting so deeply nested input fails as an `AxonError::Parse`
rather than overflowing the stack.

---

*See [`docs/plan.md`](plan.md) for the overall build plan, and
[`src/parser/mod.rs`](../src/parser/mod.rs) for the implementation.*

[`nom`]: https://docs.rs/nom
