# 1 · Function signatures

[Summary and motivation](00-typescript.md) · [Conversion reference](05-conversion-reference.md)

## Summary

For each parameter, Neon generates a TypeScript type describing what
the addon accepts from JavaScript. For the result, it generates a
type describing what the addon produces on success. The distinction
matters even for a function that just returns its argument.

## A function that returns its argument

Consider `echoScore`.

```rust
#[neon::export]
fn echo_score(score: Option<f64>) -> Option<f64> {
    score
}
```

What should `echoScore(null)` return?

On the way into Rust, Neon accepts either `null` or `undefined` for a
missing score. Both become `None`. By the time the function runs, the
distinction has disappeared. On the way back to JavaScript, Neon always
converts `None` to `undefined`.

| JavaScript call | Rust value received and returned | JavaScript result |
|---|---|---|
| `echoScore(9)` | `Some(9.0)` | `9` |
| `echoScore(null)` | `None` | `undefined` |
| `echoScore(undefined)` | `None` | `undefined` |
| `echoScore()` | `None` | `undefined` |

The declaration we want is

```typescript
export declare function echoScore(score?: number | null): number | undefined;
```

In the parameter, `?` accounts for both an omitted argument and an
explicit `undefined`. The caller can also pass `null`. In the result,
a caller that has ruled out `undefined` can rely on having a number.

The two occurrences of `Option<f64>` have different jobs. On the way
in, `null` is a useful way to express the absence of a score. On the
way out the caller can rely on a single representation for absence.

## Changing the conversion

Now let serde handle the optional score. We'll give this version a
different name so that the two functions can coexist in the same addon.

```rust
#[neon::export(json)]
fn echo_score_json(score: Option<f64>) -> Option<f64> {
    score
}
```

The body is unchanged. A missing score is still `None` in Rust. The
difference is that serde_json writes `None` as JSON `null`. So
`echoScoreJson(null)` returns `null`, and `echoScoreJson()` does too.

```typescript
export declare function echoScoreJson(score?: number | null): number | null;
```

Here are the rules we have used so far, all for the same Rust type.

| Conversion of `Option<f64>` | Accepts | Produces |
|---|---|---|
| Bare | `number \| null \| undefined` | `number \| undefined` |
| JSON | `number \| null \| undefined` | `number \| null` |

Why does the JSON version accept `undefined` at all? JSON has no such
value. When Neon tries to serialize the argument with
`JSON.stringify(undefined)`, the result is itself `undefined`. There is
no JSON text to read. In that case Neon's JSON conversion passes a unit
value to serde's deserializer. Serde's implementation for `Option`
interprets that value as `None`.

This rule applies to the argument itself. Whether an object can have a
missing *field* is a question about how that object is serialized.
[Chapter 2](02-json.md) takes up that question.

## A function that can fail

The search addon also provides a function called `scoreAt`. It accepts a
typed array and an optional index. An omitted index selects the first
score.

```rust
use neon::types::extract::Json;

#[neon::export]
fn score_at(scores: Vec<f64>, index: Json<Option<u32>>) -> Result<f64, String> {
    let position = index.0.unwrap_or(0) as usize;
    scores.get(position).copied().ok_or_else(|| "no such score".to_owned())
}
```

The `scores` parameter is bare. The `Json` wrapper on `index` selects
JSON for that parameter alone. In particular, `scores` still takes a
`Float64Array`.

The result is a Rust `Result`. Neon uses the variant to decide whether
the JavaScript call returns or throws. On `Ok`, it converts the enclosed
`f64` to a JavaScript number. On `Err`, it throws the enclosed string.
Only the successful value belongs in the return type.

```typescript
export declare function scoreAt(scores: Float64Array, index?: number | null): number;
```

Suppose `scores` is `new Float64Array([9, 7])`.

| Call | What happens |
|---|---|
| `scoreAt(scores)` | The function uses the default index `0` and returns `9`. |
| `scoreAt(scores, 1)` | The function returns `7`. |
| `scoreAt(scores, 2)` | Index `2` is outside the two-element array. The function throws `"no such score"`. |
| `scoreAt(scores, "1")` | TypeScript rejects the string. At runtime Neon fails to convert it to a Rust index. The function body never runs. |

The first three calls all type-check. In particular `2` is a perfectly
good `u32`. Only the function body knows that the index is out of range.
This is the distinction between accepting an argument and successfully
completing a call.

### When is a result ordinary data?

The position of `Result` tells us which behavior to describe.

| Rust return type | What happens on `Err(e)` |
|---|---|
| `Result<Json<T>, E>` | The call throws. On success the addon produces the JSON representation of `T`. |
| `Json<Result<T, E>>` | The call returns an object with an `Err` property containing the serialized error. |

A `json` attribute on a function applies to its successful result.
In particular a function marked `json` returning `Result<T, E>` still
throws on failure. Rust aliases such as `NeonResult<T>` and
`anyhow::Result<T>` follow the same rule.

## From individual types to a signature

So far we've considered a single argument or result at a time. To finish
a function declaration, Neon also needs the order of the arguments and
the way the function is called.

### Positional arguments

Suppose the addon exports two search functions with the same two
parameters in opposite orders. In both, the Rust parameter `limit` has
type `Option<u32>`.

```typescript
export declare function query(text: string, limit?: number | null): void;
export declare function queryAt(limit: number | null | undefined, text: string): void;
```

Node-API supplies `undefined` for a missing argument. The first signature
therefore allows `query("rust")`. In the second, the string must occupy
the second position. The call without a limit is
`queryAt(undefined, "rust")`.

The declaration generator walks backwards from the last parameter. It
marks a parameter optional if its type explicitly includes `undefined`
as a top-level alternative and removes that alternative from the printed
type. It stops at the first required parameter. This preserves the order
of all subsequent arguments. Just printing `number | null | undefined`
for `limit` in the first signature would cause TypeScript to reject
`query("rust")` with TS2554.

There is an important difference between *knowing* that a conversion
accepts every JavaScript value and *having no information* about what it
accepts. For example, a `Handle<JsValue>` can refer to any JavaScript
value, including `undefined`. Neon records `unknown | undefined` and a
final parameter becomes `x?: unknown`. When a description is missing,
Neon records only `unknown`. The parameter stays required.

An addon author can also supply the parameter type explicitly. This is
called a **[type override](03-objects-and-names.md#overrides-and-omissions)**. For
example, a final parameter annotated with
`#[neon(ts_type = "number | undefined")]` becomes `x?: number`. The rule
for omission applies after the parameter type has been chosen.

### Parameters supplied by Neon

Neon supplies context and channel parameters itself. They occupy no
argument positions in JavaScript. A receiver comes from the value of
`this` at the call site. The [class proposal](03-objects-and-names.md) shows how this lets
TypeScript check a method call with one argument even when the Rust
method has two parameters.

### Functions without an explicit return type

A Rust function without a return type returns `()`. The bare conversion
produces `undefined`. Neon writes an inferred function return type of
exactly `undefined` as `void`. The JSON conversion produces `null`.

### Async functions and tasks

An `async fn` or a function marked `#[neon::export(task)]` produces a
JavaScript promise. An error from the operation rejects the promise.
For example, an asynchronous version of `scoreAt` would have return type
`Promise<number>`. A successful call would fulfill with a score.

There is a subtlety when the successful Rust result itself represents a
JavaScript promise. Suppose it represents a promise that fulfills with
`9`. JavaScript makes the outer promise adopt the inner promise's
outcome. Awaiting the call produces `9`.

TypeScript provides the utility type
[`Awaited<T>`](https://www.typescriptlang.org/docs/handbook/utility-types.html#awaitedtype)
to describe this operation. When the result type `T` mentions `Promise`,
Neon normally emits `Promise<Awaited<T>>`, following TypeScript's
`Promise.resolve`.

Other JavaScript objects can participate in the same process by defining
a method named `then`. If all Neon knows is that the object has such a
method, there may be no way to tell what value it will deliver. In that
case the return type is `Promise<unknown>`. The
[reference rules for promises](05-conversion-reference.md#promise-fulfillment) spell out
the cases, including classes with a `then` method.

## How we teach this

A function signature answers two questions about a JavaScript call.
What can the caller pass in? If the call succeeds, what can the caller
get back? Even for `echoScore`, those questions have different answers.
A caller can pass `null` but will never get it back.

Suppose we now have two functions that echo an optional score. Both
accept a number, `null` or an omitted argument. Both use JSON. To predict
what each will return when the caller leaves out the score, it helps to
ask one question. Who converts the missing score?

| Rust argument and result | What goes through JSON? | Result when omitted |
|---|---|---|
| `Option<Json<f64>>` | Only the number, if there is one | `undefined` |
| `Json<Option<f64>>` | The entire optional value, including `None` | `null` |

In the first function, Neon handles `None` before there's any JSON to
write. It returns `undefined` just as it does for `echoScore`. In the
second, serde serializes `None` itself and writes `null`.

The qualification “if the call succeeds” matters too. The declaration of
`scoreAt` tells a caller that an index can be a number and that a result
will be a number. It says nothing about whether the index is in range.

[Next · JSON data types →](02-json.md)
