# 2 · JSON data types

[Overview](00-typescript.md) · [Function signatures](01-signatures.md) · [Implementation](04-generation.md)

## Summary

A search engine can give JavaScript a hit as an ordinary object with
two properties, `docId` and `score`. We want every function that takes
or returns a hit to use the same TypeScript definition. The addon author
derives `TS` on the Rust struct and imports `neon_ts_rs::prelude::*`
in each module that exports those functions. The same definition works
for a single hit, a list of hits and a choice between a hit and a message.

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

There are two quite different things a JavaScript program might want
to do with a Rust value. It might keep the value around and call
methods on it. A [Neon class](03-objects-and-names.md) supports
that use. The Rust value lives behind a JavaScript object, and the
class declaration describes the operations available on that object.

For a search hit, the program just wants to read the document ID and
the score. The addon sends a copy of the data through JSON. The two
derives let serde read and write a hit. Serde decides which fields to
include and what to call them. Here the `rename_all` attribute turns
`doc_id` into `docId`. That's why the TypeScript definition needs to
describe the JSON representation of the hit.

Consider the smallest function that uses this type in both directions.
Like `echoScore` in [Chapter 1](01-signatures.md), the Rust function
returns the value it receives. What will JavaScript get back?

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

## Where does the definition of `SearchHit` come from?

The export macro on `echo_hit` can see that the argument and the result
both have type `SearchHit`. It can't inspect the struct. The definition
might even be in a different crate. And while serde knows how to write
an individual hit as JSON, it doesn't give Neon a TypeScript definition
for all possible hits.

At this point the addon works, but the generated file says only

```typescript
export declare function echoHit(hit: unknown): unknown;
```

TypeScript allows any argument and requires a check before the caller
can read a property of the result. It has no way to suggest `docId`
when the programmer types `hit.` in an editor.

A Rust library called [ts-rs](https://github.com/Aleph-Alpha/ts-rs)
already knows how to generate TypeScript definitions from Rust structs
and enums. It runs on the type definition itself, where it can read
the fields and the serde attributes. We provide a small library,
`neon-ts-rs`, that makes those definitions available to Neon. We'll
call it the **ts-rs adapter**.

Here is the complete example with type information.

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

Neon now generates these two lines.

```typescript
export type SearchHit = { docId: number; score: number | null };
export declare function echoHit(hit: SearchHit): SearchHit;
```

The first line comes from deriving `TS` on `SearchHit`. That's where
ts-rs learns that the field is called `docId`. The second line comes
from the export of `echo_hit`. Neon needs a name for the parameter
type and the return type, and a definition for that name.

The import connects the two lines. It brings `TS` into scope for the
derive and tells Neon to ask ts-rs about JSON types in this module's
exports. Suppose `SearchHit` already lives in a library that uses
ts-rs. Then the struct can stay exactly as it is. Importing the adapter
in the module that exports `echo_hit` is enough.

The `json` option on `echo_hit` still determines what happens at runtime.
Adding type information lets TypeScript catch the spelling mistake in
`hit.doc_id` without changing the JavaScript call.

## A list of hits

Suppose the engine has already ranked its hits. The following function
picks the first one, returning `None` when there are no hits.

```rust
#[neon::export(json)]
fn best_hit(hits: Vec<SearchHit>) -> Option<SearchHit> {
    hits.into_iter().next()
}
```

The adapter asks ts-rs about the whole argument, `Vec<SearchHit>`,
and the whole result, `Option<SearchHit>`. The new function adds one
line to the file.

```typescript
export declare function bestHit(hits: Array<SearchHit>): SearchHit | null;
```

The result of `bestHit([])` is `null`. The result of
`bestHit([{ docId: 7, score: null }])` is an object. There are two
different `Option`s involved. One says whether a hit exists. The other
says whether that hit has a score.

This example illustrates the two pieces of information that a **type
provider** supplies for one argument or result. The **type expression**
is what goes in the signature. A **supporting declaration** defines
a name used by that expression.

| Rust type in a JSON export | Type expression | Supporting declarations needed |
|---|---|---|
| `u32` | `number` | None |
| `SearchHit` | `SearchHit` | The definition of `SearchHit` |
| `Vec<SearchHit>` | `Array<SearchHit>` | The same definition of `SearchHit` |
| `Option<SearchHit>` as a result | `SearchHit \| null` | The same definition of `SearchHit` |

Neon collects the supporting declarations from both functions and
writes each definition once. Even if the addon exported only `bestHit`,
the file would still include the definition of `SearchHit`.

## A hit or a message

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

Neon describes `Either` as a union. Only the first alternative uses
JSON, so Neon asks ts-rs to describe `SearchHit` and combines the
answer with its own description of a bare `String`.

```typescript
export declare function display(result: SearchHit | string): string;
```

Both `display({ docId: 7, score: 9 })` and `display("indexing in progress")`
type-check. TypeScript rejects `display(7)`. Nothing in the definition
of `SearchHit` had to anticipate the use of `Either`.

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

> Derive `TS` on each type the addon exchanges as JSON. Import
> `neon_ts_rs::prelude::*` in each module with exports that use those
> types.

Suppose `display` moves to a new module. The new module imports
`SearchHit` from the original one. The hit still has its TypeScript
definition, so why does the declaration now say
`display(result: unknown): string`?

The derive belongs to the type. The choice to use ts-rs belongs to
the module that exports the function. Adding `use neon_ts_rs::prelude::*;`
to the new module restores `SearchHit | string`. Within that module,
a function can take one hit, a list of hits or a hit inside `Either`
without any further change to `SearchHit`.

[The conversion reference](05-conversion-reference.md#json-provider-coverage)
covers shared crates, third-party containers and the effect of the
import on built-in types.

[Next · Classes, boxes and names →](03-objects-and-names.md)
