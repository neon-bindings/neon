# Generating TypeScript declarations for Neon addons

## Summary

We propose that Neon generate a TypeScript declaration file (`.d.ts`)
for the JavaScript module defined by an addon's Rust exports. An addon
author opts in by enabling the `typescript` feature of the `neon` crate.
A build script can then load the compiled addon and ask it for the text
of the declaration file.

## Motivation

Consider a search engine written in Rust. It has a Node.js binding,
implemented with Neon, and a library written in TypeScript that uses
the binding. Suppose the binding exports this function.

```rust
#[neon::export]
fn first_score(scores: Vec<f64>) -> Option<f64> {
    scores.first().copied()
}
```

The TypeScript compiler can't see into a native binary. For it to check
calls to `firstScore`, somebody has to write a declaration like this one.

```typescript
export declare function firstScore(scores: Float64Array): number | undefined;
```

Even this small example requires the author to know a fair amount about
Neon. The JavaScript name is `firstScore`. The argument is a typed array.
And if the list of scores is empty, the function returns `undefined`.

Now suppose the author decides that most callers already have an ordinary
JavaScript array. A one-word change to the Rust attribute lets the
function accept one.

```rust
#[neon::export(json)]
fn first_score(scores: Vec<f64>) -> Option<f64> {
    scores.first().copied()
}
```

This change makes *both* halves of the old declaration wrong. The new
declaration should be

```typescript
export declare function firstScore(scores: number[]): number | null;
```

It's easy to imagine updating the argument type and missing the change
to the result. For instance, a caller that checks `score !== undefined`
could now try to call `toFixed()` on `null`. Neither compiler would
point out the stale declaration.

In a project like [tantivy-node](https://github.com/dherman/tantivy),
this maintenance problem applies to every function in the
[Rust binding](https://github.com/dherman/tantivy/blob/main/crates/tantivy-node/src/lib.rs)
that the [TypeScript library](https://github.com/dherman/tantivy/blob/main/src/index.cts)
uses. Neon already chooses the JavaScript name and the conversions for
the argument and result when it generates the code for a call. We propose
to use those decisions a second time, to generate the declarations.

### Scope

The file describes the native module itself. It includes the functions,
classes and constants registered with Neon, along with the types used in
their declarations. The TypeScript library remains free to offer a
different API to its own clients. The immediate benefit to that library
is that its calls to the native module are checked against a fresh
description of the module whenever the declarations are regenerated.

## Design overview

### What does the addon accept? What does it produce?

We use two terms throughout this design. Both take the point of view
of the addon, and both refer to JavaScript values.

- **Accepts** describes the values that Neon can convert to a given
  Rust argument type.
- **Produces** describes the values that Neon can return to JavaScript
  from a given Rust result type when the call succeeds.

There is one more piece of information we need before we can answer
either question. Which conversion does the export use?

The original `firstScore` uses Neon's ordinary conversions. We call
these **bare** conversions. With the `json` attribute, Neon exchanges
data with Rust by serializing and deserializing it as JSON. Neon's
`serde` feature enables this conversion using the Rust libraries serde
and serde_json.

| Version of `firstScore` | Accepts for `scores` | Produces on success |
|---|---|---|
| Bare | `Float64Array` | `number \| undefined` |
| JSON | `number[]` | `number \| null` |

A single function can use both kinds of conversion. For instance,
`Json<SearchOptions>` on one parameter selects JSON for just that
parameter. So we make the choice separately for each argument and
for the result.

### What goes into the file?

Suppose a second module exports a function that looks up a search hit
by document ID and returns it as JSON. Here's how the addon author
makes the definition of a hit available to Neon.

```rust
use neon_ts_rs::prelude::*;

#[derive(serde::Serialize, TS)]
#[serde(rename_all = "camelCase")]
struct SearchHit {
    doc_id: u32,
    score: Option<f64>,
}
```

Deriving `TS` lets the Rust library [ts-rs](https://github.com/Aleph-Alpha/ts-rs)
describe `SearchHit` in TypeScript. The import tells Neon to use ts-rs
for JSON in this module's exports. Here are the two lines Neon generates
for the lookup function and its result type.

```typescript
export type SearchHit = { docId: number; score: number | null };
export declare function lookup(id: number): SearchHit;
```

In the return position, the **type expression** is the name `SearchHit`.
The line beginning `export type` is a **supporting declaration**. It tells
TypeScript what that name means. A dozen functions can use the expression
`SearchHit` and share that one supporting declaration.

We call the component that supplies a type expression and its supporting
declarations a **type provider**. Neon can supply both for many types on
its own. [Chapter 2](02-json.md) follows `SearchHit` through three
functions that share its definition.

If Neon can convert a value but has no provider for its type, the
declaration says `unknown`. That lets the addon compile while its authors
add type information incrementally. TypeScript then accepts any argument
in that position and requires a check before the caller can use the
properties of an unknown result.

### When does the file get generated?

We call the part of Neon that assembles the `.d.ts` text the
**declaration generator**. When Rust compiles an addon, each export macro
contributes a description of its export. The declaration generator can
consult all those descriptions once the module has been built.

Consider a program that loads the original, bare version of `firstScore`,
calls it once and then requests the declaration file.

```js
const addon = require("./index.node");
const score = addon.firstScore(new Float64Array([9, 7]));
const declarations = addon[Symbol.for("neon:types")];
```

The second line reads an ordinary export, `addon.firstScore`, and calls
it. It gets `9`. No declarations are generated.

The third line reads a special property installed by Neon. Its key is
the symbol `Symbol.for("neon:types")`. The first read of *that property*
runs the declaration generator and returns the text for the entire
module. It never calls `firstScore`.

A build script needs only the first and third lines. It can
write the text to disk with
`require("node:fs").writeFileSync("index.d.ts", declarations)`.
Loading the addon and using its ordinary exports never requires a file
to be generated.

## How we check the design

For the bare `firstScore`, passing `[9, 7]` should be a TypeScript error
because Neon rejects an ordinary array. Passing `new Float64Array()`
should type-check. Its result, `undefined`, must be included in the
declared return type.

Those observations give us three tests for each conversion.

1. If TypeScript allows an argument, can Neon convert it?
2. If Neon can convert an argument, does TypeScript allow it?
3. Is every value Neon produces assignable to the declared result type?

The first two questions concern argument conversion. A function can still throw
after successfully reading its arguments. The third question concerns
successful returns. The [conversion reference](05-conversion-reference.md) records the known
discrepancies and how the conformance tests handle them.

## Companion documents

The first three documents explain the proposed behavior. The others
are for work on the implementation, for looking up a particular
conversion and for revisiting design decisions.

| Document | Starting point |
|---|---|
| [1 · Function signatures](01-signatures.md) | A function takes and returns the same Rust type. Why are the two TypeScript types different? |
| [2 · JSON data types](02-json.md) | Where does the definition of `SearchHit` come from? |
| [3 · Classes, boxes and names](03-objects-and-names.md) | Why does TypeScript need to know that a `Point` came from Rust? |
| [4 · Implementation](04-generation.md) | How can a macro describe a type it can't resolve? |
| [5 · Conversion reference](05-conversion-reference.md) | What does each conversion accept and produce? |
| [6 · Rationale and alternatives](06-decisions.md) | Which tradeoffs did we make? What can still change? |
