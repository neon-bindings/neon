# 2 · JSON data types

[Overview](00-typescript.md) · [Function signatures](01-signatures.md) · [Implementation](04-generation.md)

## Summary

An addon can export functions that exchange Rust structs and enums with
JavaScript as JSON. We propose to let the addon use a library that
understands those data types to supply their TypeScript definitions.
Neon remains responsible for generating the declarations of the functions
that use them.

## Motivation

Suppose the search engine represents each matching document by its
document ID and, when available, a score. We'll call the Rust type
`SearchHit`.

```rust
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SearchHit {
    doc_id: u32,
    score: Option<f64>,
}
```

The two derives let serde read and write a `SearchHit`. The `rename_all`
attribute specifies how to spell its fields in the serialized data. In
particular, the Rust field `doc_id` becomes the JSON property `docId`.

Let's start with the smallest function that uses this type in both
directions. Like `echoScore` in [Chapter 1](01-signatures.md), `echoHit` returns its
argument unchanged.

```rust
#[neon::export(json)]
fn echo_hit(hit: SearchHit) -> SearchHit {
    hit
}
```

A JavaScript program that has loaded the addon can make this call.

```js
const hit = addon.echoHit({ docId: 7, score: 9 });
```

Neon serializes the argument with `JSON.stringify`. Serde reads the
result into a `SearchHit` with `doc_id: 7` and `score: Some(9.0)`. On
return, serde_json writes the hit back out using the name `docId`, and
Neon parses the JSON into a JavaScript object.

The resulting `hit.docId` is `7`. A program that reads `hit.doc_id`
gets `undefined`. We want the TypeScript compiler to catch that spelling
mistake.

Here is what the declaration file should contain.

```typescript
export type SearchHit = { docId: number; score: number | null };
export declare function echoHit(hit: SearchHit): SearchHit;
```

The difficulty is that the macro on `echo_hit` can see only the name
`SearchHit`. It has no access to the fields or the `rename_all` attribute.
The struct might even be defined in a different crate.

## What information is missing?

Consider just the argument of `echoHit`. To write `hit: SearchHit`, Neon
needs the text that goes after the colon. We call that text the **type
expression**. In this case it's the single identifier `SearchHit`.

Writing the identifier creates a second obligation. Somewhere in the
file there has to be a definition of `SearchHit`. We call the
`export type SearchHit = …` line a **supporting declaration**.

A **type provider** supplies the expression and any supporting declarations
it needs. The provider might supply an expression that needs no other
definitions, or one that refers to several. For example, here are three
possible JSON arguments.

| Rust argument | Type expression in the parameter list | Supporting declarations needed |
|---|---|---|
| `u32` | `number` | None |
| `SearchHit` | `SearchHit` | The definition of `SearchHit` |
| `Vec<SearchHit>` | `Array<SearchHit>` | The same definition of `SearchHit` |

These are two pieces of output for *one argument*. The same distinction
arises for a result. In `echoHit`, the parameter and the result both use
the expression `SearchHit`. Neon collects supporting declarations from
both uses and writes the definition only once.

## Getting the definition of `SearchHit`

A Rust library called [ts-rs](https://github.com/Aleph-Alpha/ts-rs)
already generates TypeScript definitions for Rust structs and enums.
It supplies a derive named `TS`. Like the serde derives, it runs on the
struct definition itself. It can see the fields and the instruction to
rename them.

To use that information we provide a small library, `neon-ts-rs`. We'll
call it the **ts-rs adapter**. It translates the information available
through the `TS` trait into the type expression and supporting
declarations Neon needs.

Here is the complete version of `echoHit` using the adapter.

```rust
use neon_ts_rs::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
struct SearchHit {
    doc_id: u32,
    score: Option<f64>,
}

#[neon::export(json)]
fn echo_hit(hit: SearchHit) -> SearchHit {
    hit
}
```

There are two additions to the original program.

1. **The struct derives `TS`.** This makes the TypeScript definition of
   `SearchHit` available from ts-rs.
2. **The module imports the adapter's prelude.** The prelude brings the
   `TS` derive into scope. It also makes the adapter available to the code
   generated at `echo_hit`.

The Rust function and the JSON exchanged with JavaScript are unchanged.
The new information is used only when producing TypeScript declarations.

## How Neon chooses a description

The same Rust function can give rise to three different situations
when Neon looks for type information. We can reproduce all three by
varying the imports and derives in the `echoHit` program. In each case
`SearchHit` still derives `Serialize` and `Deserialize`, so the values
`echoHit` accepts and produces stay the same.

### Case A. Only serde knows about `SearchHit`

Start with the original program. There is no `TS` derive and no adapter
import. Serde can serialize an instance of `SearchHit`, but that ability
alone doesn't give Neon a TypeScript definition for all possible hits.

Neon emits the following function declaration.

```typescript
export declare function echoHit(hit: unknown): unknown;
```

There is no definition of `SearchHit` in this file. TypeScript accepts
any argument for `hit` and requires the caller to check the result before
reading its properties. The Rust build still succeeds.

### Case B. The adapter can describe `SearchHit`

Now take the complete version with `TS` and the prelude import. Neon
asks the adapter for a description. The adapter obtains the name
`SearchHit` and the definition with the `docId` and `score` properties
from ts-rs. Neon can now emit the declaration we wanted.

```typescript
export type SearchHit = { docId: number; score: number | null };
export declare function echoHit(hit: SearchHit): SearchHit;
```

Why does the import matter if the struct already derives `TS`? Consider
moving the struct to a separate crate. The derive goes with it. The
addon still has to say which library Neon may consult when compiling
`echo_hit`. It does that by importing the adapter in the module that
defines the export.

In fact, changing just `use neon_ts_rs::prelude::*;` to `use ts_rs::TS;`
leaves the derive available but removes the adapter. The declaration
goes back to Case A. We return to the Rust mechanism behind this
difference in [the implementation](04-generation.md#how-the-last-call-finds-a-provider).

### Case C. The Rust type has its own description

Neon defines a trait called `TsJson` for Rust types that supply their own
TypeScript description of their serialized data. Neon implements it for
many familiar types. For example, `u32` supplies the expression `number`
and no supporting declarations.

An addon can implement the same trait for `SearchHit`. The ts-rs adapter
provides a shortcut for doing so. A single change to the derive list
in Case B suffices.

```rust
#[derive(Serialize, Deserialize, TS, TsJson)]
```

The extra derive generates an implementation of `TsJson` that calls
ts-rs. We call it the **bridge derive** because it makes a type that
implements the library's `TS` trait implement Neon's `TsJson` trait as
well.

Adding `TsJson` leaves the declaration of `echoHit` unchanged. So why
offer a second derive? The import makes ts-rs available in one module.
The derive makes the description available wherever the type is used.
We'll see [when that matters](#when-does-searchhit-need-tsjson)
after looking at a function that takes a list of hits.

### The lookup rule

The cases above are in the order in which an addon author might add
support. Neon checks for them in the opposite order. An implementation
written specifically for a type takes precedence over an adapter that
can describe many types.

For each JSON type `T` that the export macro needs to describe, Neon
stops at the first answer it finds.

1. If `T` implements `TsJson`, use that implementation (Case C).
2. Otherwise, if the module containing the export has imported an adapter
   that can describe `T`, use the adapter (Case B).
3. Otherwise, use the expression `unknown` and collect no supporting
   declarations (Case A).

For `echoHit` the type `T` in this rule is `SearchHit`. What happens if
the parameter is a collection of hits?

## A list of hits

Suppose the engine has already ranked its hits. The following function
picks the first one, returning `None` when there are no hits.

```rust
#[neon::export(json)]
fn best_hit(hits: Vec<SearchHit>) -> Option<SearchHit> {
    hits.into_iter().next()
}
```

For the parameter of `bestHit`, the type Neon needs to describe is
`Vec<SearchHit>`. Neon has a built-in description for a vector, provided
that the element type implements `TsJson`. It takes the element's type
expression and adds array brackets.

In Case B, `SearchHit` implements `TS` but lacks `TsJson`. The built-in vector
description doesn't apply. The adapter can ask ts-rs about the entire
vector, since ts-rs understands both `Vec` and `SearchHit`.

In Case C, `SearchHit` also implements `TsJson`. Now the built-in vector
description applies. It asks `SearchHit` for its expression and appends
`[]`. The difference in spelling lets us see which path was taken.

| Version of `SearchHit` | Who describes `Vec<SearchHit>`? | Generated parameter |
|---|---|---|
| Case A | No description is available | `hits: unknown` |
| Case B | The ts-rs adapter | `hits: Array<SearchHit>` |
| Case C | Neon's `TsJson` implementation for `Vec` | `hits: SearchHit[]` |

Cases B and C accept the same arrays. Both collect the definition of
`SearchHit`. For example, the full declaration in Case B is

```typescript
export type SearchHit = { docId: number; score: number | null };
export declare function bestHit(hits: Array<SearchHit>): SearchHit | null;
```

The result of `bestHit([])` is `null`. The result of
`bestHit([{ docId: 7, score: null }])` is an object. There are two
different `Option`s involved. One says whether a hit exists. The other
says whether that hit has a score.

## When does `SearchHit` need `TsJson`?

Suppose a search result can be either a hit or a short message such as
`"indexing in progress"`. The addon already knows how to read a hit as
JSON and a message as an ordinary JavaScript string. Neon's `Either`
conversion lets one parameter accept either kind of value.

```rust
use either::Either;
use neon::types::extract::Json;

#[neon::export]
fn display(result: Either<Json<SearchHit>, String>) -> String {
    match result {
        Either::Left(hit) => format!("Document {}", hit.0.doc_id),
        Either::Right(message) => message,
    }
}
```

What should TypeScript allow in a call to `display`? Both
`display({ docId: 7, score: 9 })` and `display("indexing in progress")`
should work. We'd like TypeScript to reject `display(7)`.

Suppose `SearchHit` derives `TS` and the module imports the adapter, as
in Case B. That was enough for `bestHit`. For `display`, TypeScript
allows all three calls. Here's the declaration Neon generates.

```typescript
export declare function display(result: unknown): string;
```

The difference from `bestHit` is where the JSON conversion begins.
In `bestHit` the whole list is JSON. The adapter can ask ts-rs for
one description of the list, including its elements. In `display`,
Neon is responsible for describing the two alternatives. Only the
first one uses JSON.

The Rust code that describes `Either` lives in Neon. It can't use an
import from the module that defines `display`. It has to ask `SearchHit`
itself for its JSON description. Without a description of the first
alternative, Neon falls back to `unknown` for the entire parameter.

Adding `TsJson` to the derives on `SearchHit` gives Neon the missing
description. Now the declaration rules out the number.

```typescript
export declare function display(result: SearchHit | string): string;
```

[The conversion reference](05-conversion-reference.md#json-provider-coverage) covers
types defined in other crates, manual implementations and the precise
limits of adapter lookup.

## What if the score is missing?

It is tempting to read `score: Option<f64>` as saying that the JavaScript
property is optional. Consider what actually happens when the caller
omits it.

```js
const result = addon.echoHit({ docId: 7 });
```

Serde accepts the missing field as `None`. When the function returns the
same hit, serde writes `{ "docId": 7, "score": null }`. In other words,
`echoHit` accepts an object without `score` but produces an object
with a `score` property.

The ts-rs adapter supplies one definition of `SearchHit`. Neon uses that
definition in both directions. It describes the serialized result, so
`score` is required and its value can be `null`. TypeScript consequently
rejects the working JavaScript call above. The
[reference on field omission](05-conversion-reference.md#omitted-fields) describes
the more serious case where a change to serde attributes can make the
declared result promise a property that is actually absent.

## How we teach this

Deriving `TS` on `SearchHit` tells ts-rs how to describe a hit.
Importing `neon_ts_rs::prelude::*` in the module that defines the
exports lets Neon use that description.

When does `SearchHit` also need to derive `TsJson`? It helps to look at
what surrounds `Json` in the signature.

- **JSON for the whole value.** With `#[neon::export(json)]` or a
  parameter or result of type `Json<T>`, `TS` is enough for any `T`
  that ts-rs can describe. The value can be a single hit or an entire
  collection. An outer `Option` can make the value optional, and a
  function can return a `Result` to signal failure. Neither change
  requires another derive.
- **JSON inside another Neon conversion.** If a conversion such as
  `Either` uses `Json<SearchHit>` for one of its parts, the hit needs
  `TsJson` as well.

| Rust type | JavaScript value | Derives for TypeScript on `SearchHit` |
|---|---|---|
| `Json<Vec<SearchHit>>` | A list of hits | `TS` |
| `Option<Json<SearchHit>>` as an argument | A hit, `null` or `undefined` | `TS` |
| `Result<Json<SearchHit>, String>` as a result | A hit on success | `TS` |
| `Either<Json<SearchHit>, String>` as a result | A hit or a string | `TS, TsJson` |

Why do the last two rows differ? In the `Result` case, the function
*throws* the string on failure. Every successful return is a JSON hit.
In the `Either` case, the function can *return* the string. The hit
is only one of two possible return values.

The extra derive changes what TypeScript can check. The JavaScript
values and the Rust code that converts them stay the same.

[Next · Classes, boxes and names →](03-objects-and-names.md)
