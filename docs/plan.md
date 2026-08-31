# Axon — Build Plan to FHIRPath R4 Conformance

**Status:** Draft · **Scope:** FHIR R4 · **Target:** `axon` Rust crate

Axon is a Rust implementation of FHIRPath for FHIR R4. This plan sequences the
work from the current parser skeleton to a conformant engine, in stages that
each **build, ship, and test independently**. Every stage lists the requirement
IDs it satisfies (from `design/fhirpathpy-requirements.md`) and the test bar it
must clear before the next stage starts.

The requirements doc was written against the Python `fhirpathpy` reference, but
the `REQ-*` IDs are language-agnostic FHIRPath requirements. This plan reuses
those IDs verbatim and re-interprets only the surface details for Rust
(exceptions → `Result::Err`, `dict`/`list` → `serde_json::Value`, Python API
shape → idiomatic Rust functions).

---

## 1. Current state (Stage 0 baseline)

What exists today (`src/`, ~200 LOC):

- A `nom`-based parser for a **narrow subset**: dotted identifier paths and
  zero-argument method calls (`Patient.name.first()`), plus single-quoted string
  literals. 8 unit tests pass.
- No evaluator, no value model, no R4 model, no public API, no CLI.
- Known debt to clear in Stage 1: `MethodCall` discards call arguments; the
  `Identifer` typo in the public AST; `parser::parser` module stutter; nothing
  is `pub` (7 dead-code warnings); the entry point does not enforce
  `all_consuming`.

Coverage against the requirements doc today: a partial **REQ-PARSE** and a
sliver of **REQ-LIT** (strings, bare identifiers). Everything else is greenfield.

---

## 2. Target architecture

A module layout the stages build into. Fixing the current `parser::parser`
stutter is part of Stage 1.

| Module | Responsibility | Introduced |
|--------|----------------|-----------|
| `axon::parser` | `&str` → `Expression` AST (`parse`, `all_consuming`) | Stage 1 |
| `axon::parser::ast` | `Expression` node types | Stage 1 |
| `axon::value` | `Value` enum + `Collection = Vec<Value>`; the FHIRPath type system | Stage 2 |
| `axon::eval` | AST × input collection → result collection | Stage 2 |
| `axon::functions` | The invocation library (existence, filtering, …) | Stage 3+ |
| `axon::model` | R4 metadata (path/type, choice types, subtypes) loaded from JSON | Stage 6 |
| crate root (`axon`) | Public API: `parse` today; `evaluate`, `compile`, `Options` to follow | Stage 1, extended in 2 & 8 |
| `axon::error` | `AxonError` — parse & evaluation errors | Stage 1 |
| `bin/axon` | `clap` CLI wrapping the public API | Stage 8 |

**Resource representation:** `serde_json::Value` (both deps are already in
`Cargo.toml`). A resource node in a collection carries the JSON value plus its
path/type context (needed for choice types and model-driven typing).

**Rust re-interpretation of the API requirements (REQ-API):** spec text saying
"MUST raise" maps to returning `Err(AxonError)`; "return empty" maps to
`Ok(vec![])`. The Python `evaluate(resource, path, context, model, options)`
becomes `axon::evaluate(resource, path, options) -> Result<Vec<Value>, AxonError>`
with context/model folded into `Options` (a builder).

---

## 3. Cross-cutting test strategy

Two test tiers run in CI from Stage 1 onward:

1. **Rust unit tests** (`#[cfg(test)]` per module, plus `tests/` integration
   tests) — cover internal functions, error paths, and Rust-specific behavior
   (API shape, `Result` propagation).
2. **YAML conformance suite** — the load-bearing tier. **Vendor the
   `tests/cases/*.yaml` files from `fhirpathpy`** into `axon/tests/cases/` and
   build a Rust harness (`tests/conformance.rs`) that mirrors the Python
   `conftest.py` collector: for each case it runs `evaluate(resource,
   expression, …)` and compares to `result`, or asserts an `Err` when
   `error: true`. Reusing the exact same cases makes "conformance parity with
   `fhirpathpy`" a concrete, measurable target.

Every stage below names the specific `cases/*.yaml` files that must go green (or
newly pass) as its exit criterion. A case a stage cannot yet satisfy is marked
`disable: true` with a justification (REQ-TEST-060) and un-disabled by the stage
that implements it — so the disabled count is the live backlog.

**CI gates (all stages):** `cargo test`, `cargo clippy -- -D warnings`,
`cargo fmt --check`. Zero dead-code warnings (closes the current 7).

---

## 4. Stage overview

| Stage | Theme | Primary REQ areas | Conformance target |
|-------|-------|-------------------|--------------------|
| **0** | Baseline (done) | partial PARSE, LIT | 8 unit tests green |
| **1** | Full parser & AST | PARSE, LIT, ERR-010 | parser tests + AST fixtures |
| **2** | Value model & navigation core | EVAL, NAV, TYPE-010, API-010/020 | `3.2_paths`, basic `4.1_literals` |
| **3** | Core function library (model-free) | EXIST, FILTER, SUBSET, COMBINE, TREE | `5.1`–`5.4`, `5.8` |
| **4** | Operators & logic | BOOL, EQ, CMP, COLL, MATH (incl. `&`) | `6.1`–`6.6` |
| **5** | Type system: Decimal / Quantity / Date-Time | TYPE-020/030/040, CONV, STR, MATH-fns, DTA | `5.5`–`5.7`, `6.7`, `fhir-quantity` |
| **6** | R4 model integration | MODEL, NAV-040, FILTER-030, TYPEOP, FHIR-030 | `fhir-r4`, `6.3_types` |
| **7** | FHIR specifics, aggregate, variables, UDF | FHIR-010/020, AGG, VAR, UDF, UTIL | `extensions`, `7_aggregate`, `8_variables` |
| **8** | API, CLI, hardening | API-030..090, NFR, TEST-* | full suite green + CI matrix |

Stages are ordered by dependency. 3 and 4 are largely independent and could be
parallelized once Stage 2 lands.

---

## 5. Detailed stages

### Stage 1 — Full parser & AST

**Goal:** parse the complete FHIRPath grammar into a stable AST, with real
errors. Clears all current parser debt.

**Scope (REQ):** PARSE-010, -020, -030, -040, -050, -060, -070; LIT-010, -020,
-030; ERR-010.

**Work:**
- Redesign the AST so `MethodCall`/function invocation **carries its argument
  list** (`Vec<Expression>`); unify the `PathSegment` split into one recursive
  `Expression` grammar. Fix the `Identifer` typo. Flatten the `parser::parser`
  module.
- Parse all literals: empty `{}`, Boolean, Integer, Decimal (no exponent —
  LIT-030), single-quoted String **with escape decoding** (`\\ \' \" \` \r \n
  \t \f \uXXXX` — PARSE-040), Quantity (`2 'mo'`, `2 years`), Date/DateTime/Time
  (`@…`).
- Parse invocations with arguments, indexer `[]`, unary `+`/`-`, and **all
  binary operators with correct precedence/associativity** (PARSE-050).
- Parse variables (`%name`, `%context`) and special vars (`$this`, `$index`,
  `$total`).
- Discard line (`//`) and block (`/* */`) comments (PARSE-070).
- Introduce `AxonError`; make the public entry `parse(&str) -> Result<Expression,
  AxonError>` using `all_consuming` (reject trailing input).

**Test requirements (exit criteria):**
- Unit tests for every literal kind, escape decoding, comment stripping, indexer,
  unary, and each operator's precedence (e.g. `-7.combine(3)` errors,
  `(-7).combine(3)` parses; `1e3` rejected as a Decimal).
- AST snapshot fixtures under `tests/fixtures/ast/` for a representative set.
- Malformed inputs (unterminated string, trailing garbage, double-quoted string)
  return `Err` (PARSE-020/030, ERR-010).
- `cargo clippy -D warnings` clean — no dead-code warnings remain.

---

### Stage 2 — Value model & navigation core

**Goal:** evaluate literals and path navigation against a real resource; stand up
the public `evaluate`/`compile` API.

**Scope (REQ):** TYPE-010; EVAL-010, -020; NAV-010, -020, -030; API-010, -020;
NFR-030, -040.

**Work:**
- Define `Value` (`Boolean`, `String`, `Integer`, `Decimal`, `Quantity`, `Date`,
  `DateTime`, `Time`, and a `Node` wrapping `serde_json::Value` + path context)
  and `Collection = Vec<Value>`. Empty = empty vec.
- Ingest a `serde_json::Value` resource (or array/Bundle) into a root collection.
- Evaluate: literal expressions; member access with **document-order flattening**
  (NAV-010); optional leading resource-type qualifier (NAV-020); 0-based indexer
  with out-of-range → empty (NAV-030).
- Implement **empty-propagation** (EVAL-010) and **singleton evaluation**
  (EVAL-020), including "single item where Boolean expected → true" and
  "multi-item where singleton expected → `Err`".
- Public `evaluate(resource, path, options)` and `compile(path, options) ->
  Compiled` (parse once, evaluate N times — NFR-030). Evaluation must not mutate
  the caller's resource (NFR-040).
- Stand up the **YAML conformance harness** (`tests/conformance.rs`) and vendor
  the cases.

**Test requirements:**
- Conformance: `3.2_paths.yaml` green; navigation/indexer/qualifier subset of
  `fhir-r4.yaml`; literal-eval subset of `4.1_literals.yaml`.
- Unit tests: singleton-evaluation table (empty → empty, 1 item → item, 1 item →
  `true` for Boolean context, >1 → `Err`); indexer bounds; `compile` reuse
  across multiple resources without re-parsing; resource left unmutated.

---

### Stage 3 — Core function library (model-free)

**Goal:** the functions that need no type model, including lambda-argument
functions.

**Scope (REQ):** EXIST-010; FILTER-010, -020 (`ofType` deferred to Stage 6);
SUBSET-010; COMBINE-010; TREE-010.

**Work:**
- **Existence:** `empty`, `exists([criteria])`, `all(criteria)`, `allTrue`,
  `anyTrue`, `allFalse`, `anyFalse`, `subsetOf`, `supersetOf`, `count`,
  `distinct`, `isDistinct`.
- **Filtering/projection:** `where`, `select`, `repeat` (transitive, cycle-safe
  — FILTER-020). This requires a **closure-evaluation mechanism** exposing
  `$this`/`$index` to the argument expression — a foundational piece reused by
  Stages 4 and 7.
- **Subsetting:** `single` (errors on >1 — SUBSET-010), `first`, `last`, `tail`,
  `skip(n)`, `take(n)`.
- **Combining:** `union`/`|` (dedup), `combine` (keeps duplicates; empty input →
  empty, COMBINE-010 regression guard).
- **Tree navigation:** `children`, `descendants` (= `repeat(children())`,
  terminates — TREE-010).

**Test requirements:**
- Conformance green: `5.1_existence`, `5.2_filtering_and_projection`,
  `5.2.3_repeat`, `5.3_subsetting`, `5.4_combining`, `5.8_tree_navigation`.
- Unit tests: `$this`/`$index` visibility inside `where`/`select`; `repeat` on a
  cyclic structure terminates; `combine([])` → `[]`; `single()` on 2 items →
  `Err`.

---

### Stage 4 — Operators & logic

**Goal:** boolean, equality, comparison, collection, and arithmetic operators
(structural; full Decimal/Quantity/Date semantics land in Stage 5).

**Scope (REQ):** BOOL-010; EQ-010 (non-Quantity); CMP-010 (non-Quantity);
COLL-010; MATH-010, -020 (Integer path), -030 (`&`).

**Work:**
- **Boolean 3-valued logic:** `and`, `or`, `xor`, `implies`, `not()`, with
  operands reduced via singleton evaluation (EVAL-020). Implement per the spec
  truth tables with empty as the third value.
- **Equality/equivalence:** `=`, `!=`, `~`, `!~` for Boolean/String/Integer
  (Quantity/Date deferred to Stage 5); empty-operand rules (EQ-010).
- **Comparison:** `<`, `<=`, `>`, `>=` for String/Integer.
- **Collection/set operators:** `in`, `contains`, `intersect` (dedup), `exclude`
  (keeps order/dups), `|`.
- **Arithmetic operators** on Integer: `+ - * /`, `div`, `mod` (÷0 → empty,
  MATH-010); the **`&` string-concatenation** operator treating empty as `''`
  and distinguished from `+` (MATH-030).

**Test requirements:**
- Conformance green: `6.1_equality`, `6.2_comparision`, `6.4_collection(s)`,
  `6.5_boolean_logic`, and the Integer/`&` portions of `5.7_math`/`6.6_math`.
- Unit tests: full 3-valued truth tables; `'ABC' & {} & 'DEF'` → `'ABCDEF'`
  while `'ABC' + {}` → empty; `exclude` preserves duplicates, `intersect`
  removes them; `1 div 0` → empty.

---

### Stage 5 — Type system: Decimal, Quantity, Date/Time

**Goal:** exact numerics, units, and temporal values — plus the conversion,
string, and math **function** libraries that depend on them.

**Scope (REQ):** TYPE-020, -030, -040, -060; CONV-010, -020; STR-010, -020, -030;
MATH-020 (Decimal); EQ-020; CMP-010 (Quantity/Date); DTA-010, -020; UTIL-010.

**Work:**
- **Decimal** via an exact-decimal crate (e.g. `rust_decimal`); route all
  arithmetic/equality through it (TYPE-020). *(Adds one dependency — see Risks.)*
- **Quantity:** value + unit; UCUM case-sensitive unit handling, dimension
  matching, and the calendar-vs-definite-duration distinction (TYPE-030,
  EQ-020, CMP-010). Extend equality/comparison from Stage 4 to Quantity.
- **Date/Time:** partial values (`@2019`, `@2019-02`, …), timezone-aware equality
  (TYPE-040), and precision-mismatch rules (empty under `=`, `false` under `~`).
- **Date/Time arithmetic** (`+`/`-` with a time-valued Quantity): calendar
  semantics ≥ seconds, definite-duration below; definite duration above seconds
  → `Err`; precision-invalid units → `Err` (DTA-010, -020).
- **Conversion functions:** `iif` (short-circuit — CONV-020), `toBoolean`,
  `toInteger`, `toDecimal`, `toString`, `toQuantity`, `toDate`, `toDateTime`,
  `toTime`, and all `convertsToX` predicates (CONV-010).
- **String functions:** `indexOf`, `substring`, `startsWith`, `endsWith`,
  `contains`, `upper`, `lower`, `replace`, `matches`, `replaceMatches`, `length`,
  `toChars`, plus ext `split`, `join` (empty → empty, STR-030), `trim`, `encode`,
  `decode`. Regex via the `regex` crate. *(Adds one dependency.)*
- **Math functions:** `abs`, `ceiling`, `floor`, `round`, `truncate`, `sqrt`,
  `exp`, `ln`, `log`, `power`.
- **System-time constants** fixed per evaluation, reset between evaluations
  (TYPE-060, UTIL-010): `now`, `today`, `timeOfDay`.

**Test requirements:**
- Conformance green: `4.1_literals` (quantity/date literals now), `5.5_conversion`,
  `5.6_string_manipulation`, `5.7_math` (full), `6.6_math` (full),
  `6.7_datetime_arithmetic`, `fhir-quantity`.
- Unit tests: `@2019-02-03T01:00Z = @2019-02-02T21:00-04:00` → true; `1 year = 1
  'a'` → false but `1 year ~ 1 'a'` → true; `1 second = 1 's'` → true; `@2014 +
  1 year` calendar-correct; `@Date + 1 'a'` → `Err`; two `now()` calls in one
  expression are equal; decimal exactness (`0.1 + 0.2` = `0.3`).

---

### Stage 6 — R4 model integration

**Goal:** type-aware behavior driven by the R4 metadata files.

**Scope (REQ):** MODEL-010..060; NAV-040; FILTER-030; TYPEOP-010; FHIR-030.

**Work:**
- Vendor the R4 model JSON (`path2Type`, `choiceTypePaths`,
  `pathsDefinedElsewhere`, `type2Parent`) from `fhirpathpy/models/r4/`; load once
  (MODEL-050). Deserialize with `serde_json` into typed maps.
- **Choice-type navigation** (NAV-040, FHIR-030): `Patient.deceased` matches
  `deceasedBoolean`/`deceasedDateTime`; `Observation.value` matches
  `valueQuantity`, etc.
- **Content-reference** redirection (MODEL-030) and **path→type** resolution
  (MODEL-010) to drive typed equality/comparison.
- **Type operators** `is`/`as`/`ofType`, keyword and function forms, using
  `type2Parent` for subtype checks (TYPEOP-010, FILTER-030).
- Model-free evaluation still works for model-independent expressions (MODEL-060).

**Test requirements:**
- Conformance green: `fhir-r4`, `6.3_types`, and every case carrying `model: r4`.
- Unit tests: `Patient.deceased` resolves the choice element with and without the
  model; `is`/`as` across a known R4 subtype pair; model-absent evaluation of a
  model-independent expression is unchanged.

---

### Stage 7 — FHIR specifics, aggregate, variables, UDF

**Goal:** the remaining function/variable surface.

**Scope (REQ):** FHIR-010, -020; AGG-010; VAR-010, -020; UDF-010; primitive
extensions (TYPE-050); `trace` (API-060).

**Work:**
- `extension(url)` returns matching FHIR extensions (FHIR-010); FHIR `Quantity`
  values participate in Quantity semantics (FHIR-020); **primitive extensions**
  (`_field`) handled and excluded from value output (TYPE-050).
- **Aggregate:** `aggregate(aggregator [, init])` exposing `$this`/`$index`/
  `$total` (AGG-010; reuses the Stage 3 closure mechanism); ext `sum`, `min`,
  `max`, `avg`.
- **Variables/environment:** `%context`, `%resource`, `%rootResource`, `%ucum`,
  `%sct`, `%loinc`, and user `%vars` (VAR-010, -020; empty/null var → empty).
- **User-defined functions:** an invocation-table mechanism to register/override
  functions with declared arity, dispatched through the same path as built-ins
  (UDF-010).
- `trace(name [, projection])` invoking the `Options` trace callback.

**Test requirements:**
- Conformance green: `extensions`, `5.2.8_coalesce`, `7_aggregate`, `8_variables`,
  `5.9_utility_functions`.
- Unit tests: `extension(url)` filtering; primitive-extension exclusion from
  output; `aggregate` running-total via `$total`; a user-defined function
  overriding a built-in; empty/null `%var` → empty; `trace` callback fires.

---

### Stage 8 — API surface, CLI, and hardening

**Goal:** complete the public API, ship a CLI, and lock in conformance + CI.

**Scope (REQ):** API-030..090; NFR-010, -020, -050; TEST-010..060.

**Work:**
- Finish `Options`: context/variables (API-030), model selection (API-040),
  `userInvocationTable` (API-050), trace callback (API-060), `returnRawData`
  (API-070), no-mutate guarantee (API-080), and typed helpers
  `compile_as_array`/`compile_as_first` (API-090).
- **CLI** (`bin/axon`) with `clap`: read a resource file + expression, print
  results; the currently-unused `clap` dependency gets wired in here.
- Publish crate docs (`cargo doc`), a README with usage, and mark the public API
  stable.
- **Conformance parity:** the full vendored `tests/cases/*.yaml` suite green; the
  disabled-case count is zero or each remaining `disable` is a documented,
  out-of-scope item (§10 of the requirements doc). Add regression cases for any
  bug found along the way (TEST-050).

**Test requirements:**
- Full YAML conformance suite green (TEST-010, -040).
- CI matrix builds/tests on the supported Rust toolchains (mirror of NFR-010/020
  intent for Rust: pinned MSRV + stable); `clippy -D warnings`, `fmt --check`
  (TEST-020).
- API tests: `returnRawData` shape; `compile_as_first`/`compile_as_array`
  coercion without semantic change; end-to-end CLI test.

---

## 6. Definition of done (per stage)

A stage is complete when **all** hold:

1. Its named conformance `cases/*.yaml` files pass (or new cases are added and
   pass); no case it owns is left `disable: true` without a documented reason.
2. Its unit/integration tests pass.
3. `cargo test`, `cargo clippy -- -D warnings`, `cargo fmt --check` are clean.
4. Its requirement IDs are traceable to at least one test (the requirements
   doc's REQ-TEST-010 bar, applied per stage).

---

## 7. Sequencing notes & risks

- **Critical path:** Stage 1 → 2 → (3 ∥ 4) → 5 → 6 → 7 → 8. Stages 3 and 4 only
  depend on Stage 2 and can proceed in parallel; Stage 5 depends on both.
- **Closure evaluation** (lambda arguments with `$this`/`$index`/`$total`) is
  introduced in Stage 3 and reused in 4 and 7 — design it as a reusable
  mechanism, not a one-off in `where`.
- **New dependencies** land deliberately in Stage 5: an exact-decimal crate
  (e.g. `rust_decimal`) and `regex`. These are the only additions beyond the
  current `nom`/`serde`/`serde_json`/`clap`. UCUM/calendar-duration handling is
  the highest-risk area — budget extra time in Stage 5 for EQ-020/DTA-020.
- **Vendoring conformance cases** early (Stage 2) turns the Python suite into
  Axon's acceptance test and makes progress measurable as "disabled cases
  remaining."
- **Out of scope** (mirrors requirements §10): non-R4 models, post-N1 language
  additions, external `resolve()`, terminology-server operations. Do not let
  these expand a stage.
