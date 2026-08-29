# The FHIRPath Precedence Ladder

A reference for axon's parser, [`src/parser/mod.rs`](../src/parser/mod.rs).

Each rung of the ladder is **one function** in the parser. A function parses the
rung *below* it as its operand, then folds its own operators in a loop — so
calling down the ladder means climbing to tighter-binding operators, and the
returned tree's shape *is* the precedence. No separate precedence pass exists.

Read top to bottom: `implies` binds loosest, `term` (the leaves) binds tightest.

## The ladder

```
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

### The shared template (rungs 01–10)

Every binary tier is the same shape — this *is* precedence climbing:

```rust
fn LEVEL(input) -> PResult<Expression> {
    let (mut input, mut left) = NEXT_TIGHTER_LEVEL(input)?;   // 1. higher-precedence operand
    loop {
        let (aw, _) = ws(input)?;
        match match_one_of_my_operators(aw) {                 // 2. is the next token mine?
            Some(op) => {
                let rest = consume(op, aw)?;
                let (rest, right) = NEXT_TIGHTER_LEVEL(rest)?; // 3. RHS is higher-precedence too
                left = binary(op, left, right);                // 4. fold left-associatively
                input = rest;
            }
            None => break,                                     // 5. not mine → hand back up
        }
    }
    Ok((input, left))
}
```

- **Tighter operators are grabbed by the recursion in steps 1 and 3**, so they
  land deeper in the tree. That is precedence.
- **The loop makes each tier left-associative** (`a - b - c` → `(a - b) - c`).
- On a *miss* (step 5) the level returns `left` paired with the input from
  *before* the whitespace skip, so a failed operator probe never destructively
  eats whitespace.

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
| `ws` | Skip whitespace **and** comments (`// line`, `/* block */`); errors on an unterminated block comment. |
| `sym` | Match a literal symbol (no word boundary); callers try longer symbols first (`<=` before `<`). |
| `keyword` | Match a word **and** verify the next char isn't an identifier char (so `modem` ≠ `mod` + `em`). |
| `identifier` | A plain `[A-Za-z_][A-Za-z0-9_]*` word, or a `` `backtick-delimited` `` one. |

---

*See [`docs/plan.md`](plan.md) for the overall build plan, and
[`src/parser/mod.rs`](../src/parser/mod.rs) for the implementation.*
