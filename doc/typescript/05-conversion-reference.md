# 5 · Conversion reference

[Overview](00-typescript.md) · [Signatures](01-signatures.md) · [JSON data types](02-json.md) · [Classes](03-objects-and-names.md)

This reference describes the TypeScript types Neon generates. It uses
the same two questions for each Rust type.

- **Accepts** — Which JavaScript values can Neon read as an argument
  of this Rust type?
- **Produces** — Which JavaScript values can Neon create or return
  from a successful result of this Rust type?

The columns give the declared TypeScript types. The text following the
tables records cases where the runtime accepts or produces a different
set of values.

| Area | Rules |
|---|---|
| Ordinary Neon conversions | [Bare types](#bare-types), [arrays](#arrays-and-binary-data), [handles](#handles-and-roots) |
| Functions and methods | [Receivers](#what-node-passes-to-a-native-function), [optional values](#optional-values), [promises](#promise-fulfillment) |
| JSON | [Built-ins](#built-in-json-types), [providers](#json-provider-coverage), [serde differences](#omitted-fields) |
| Testing | [Conformance](#conformance) |

## Bare types

A bare argument requires a Rust implementation of `TryFromJs`. A bare
return requires `TryIntoJs`. Neon describes each bare conversion itself.
When a conversion contains a `Json<T>`, the export's [JSON provider](#json-provider-coverage)
describes `T`. For example, in `Either<Json<SearchHit>, String>`,
Neon forms the union and describes the string. The provider describes
the hit. [Chapter 4](04-generation.md#how-the-provider-reaches-a-nested-json-value)
explains how the provider reaches that part of the argument.

**Unsupported** means the corresponding bare conversion doesn't exist.
For example, the following export fails to compile.

```rust
#[neon::export]
fn take_byte(value: u8) {}
```

Rust reports E0277 because `u8` doesn't implement `TryFromJs`. This is
true even with TypeScript generation disabled. Returning a `u8` works.
Accepting a `Json<u8>` also works because that uses a different conversion.

This distinction matters for `unknown`. A function that can convert an
argument but has no description for it can compile and get an `unknown`
parameter. An unsupported conversion cannot be rescued by a declaration.

For a generic type, `T` in the Accepts column means the type accepted for
its element. In the Produces column it means the type produced for that
element. The usual Rust bounds on the conversion still apply.

| Rust | Accepts | Produces |
|---|---|---|
| `f64`, `i32`, `u32` | `number` | `number` |
| `f32`, `i8`, `i16`, `u8`, `u16` | Unsupported | `number` |
| `bool` | `boolean` | `boolean` |
| `String` | `string` | `string` |
| `&str`, `&String` | Unsupported | `string` |
| `()` | `unknown \| undefined` | `undefined` |
| `Option<T>` | `T \| null \| undefined` | `T \| undefined` |
| `Result<T, E>` | Unsupported | `T` on success. An error throws. |
| `Either<L, R>` | `L \| R` | `L \| R` |
| `Box<T>` with a convertible result | Unsupported | `T` |
| `Date` with Node-API 5 or later | `Date` | `Date` |
| `Json<T>` nested inside a bare type | Serialized type of `T` | Serialized type of `T` |
| Neon class | An instance of that class | An instance of that class |
| `Boxed<T>`, `Arc<T>`, `Rc<T>` | Box with the matching Rust payload | Box with the same payload type |
| `&RefCell<T>`, `Ref<T>`, `RefMut<T>` as borrows | Box holding `RefCell<T>` | A returned `RefCell<T>` produces that box |

The string references in the table are return conversions. Rust may
borrow a string when producing a JavaScript string. The ordinary
extraction of a JavaScript string into Rust yields an owned `String`.
For an argument borrowing a class instance, such as `&Point`, Neon
accepts the JavaScript instance itself. Box identity is covered in
[Chapter 3](03-objects-and-names.md#how-boxes-use-the-same-symbol).

A `()` parameter ignores its argument. It can occur at the end as
`x?: unknown`. A bare function returning `()` has an inferred return
type of `void`. An explicit override of `"undefined"` is retained.

An exported `const` or `static` becomes `export declare const NAME: T;`.
For a `LazyLock<T>`, Neon describes the value inside it. A bare
`Result` value throws on `Err`. A JSON constant or JSON class property
serializes the whole result as data.

## Arrays and binary data

The Rust type determines whether Neon copies the elements into Rust,
retains the JavaScript object or reads binary data.

| Rust | Accepts | Produces |
|---|---|---|
| `Array<C>` with element type `T` | `readonly T[]` | `T[]` |
| `Handle<JsArray>` | `unknown[]` | `unknown[]` |
| `Vec<T>` with supported binary elements | Typed array for `T` | Typed array for `T` |
| `[T; N]` for binary elements | Unsupported | Typed array for `T` |
| `&[T]` for binary elements | Unsupported | Typed array for `T` |
| `ArrayBuffer<B>` | `ArrayBuffer` | `ArrayBuffer` |
| Typed-array wrappers | The corresponding typed array | The corresponding typed array |
| `Buffer<B>` | `NodeJS.ArrayBufferView` | `Buffer` |
| `Handle<JsBuffer>` or `Root<JsBuffer>` | `NodeJS.ArrayBufferView` | `NodeJS.ArrayBufferView` |

There are two important qualifications to this table. Byte arrays have
an extra accepted type, detailed below. And a Rust slice is a source of
elements for a return conversion. The matching ordinary argument
conversion reads the elements into a `Vec<T>`.

### Ordinary arrays

`Array<Vec<f64>>` copies the elements and never mutates the JavaScript
array. It accepts `readonly number[]`, including `Object.freeze([1, 2])`.
Returning an `Array` produces a new mutable array.

A `Handle<JsArray>` gives Rust access to the caller's own object. Rust
may mutate it or give the same object back. Neon declares a mutable
array in both directions. This excludes some calls with readonly arrays
that would work for functions that happen to read only.

### Typed arrays

For `Vec<T>`, `[T; N]` and `&[T]` the binary element type determines
which typed array Neon creates. The same mapping applies to typed-array
wrappers such as `Float64Array<T>`.

| Element | Accepts when reading a vector | Produces when creating an array |
|---|---|---|
| `i8`, `i16`, `i32` | `Int8Array`, `Int16Array`, `Int32Array` respectively | Same |
| `u8` | `Uint8Array \| Uint8ClampedArray` | `Uint8Array` |
| `u16`, `u32` | `Uint16Array`, `Uint32Array` respectively | Same |
| `f32`, `f64` | `Float32Array`, `Float64Array` respectively | Same |
| `i64`, `u64` | `BigInt64Array`, `BigUint64Array` respectively | Same |

### Bytes and object identity

Consider two Rust functions. `copyBytes` reads the bytes into a `Vec<u8>`
and returns the vector. `sameView` takes and returns a
`Handle<JsTypedArray<u8>>`, a reference to the original JavaScript
typed array.

Both accept a `Uint8ClampedArray`. What happens when they return?

```js
const bytes = new Uint8ClampedArray([1, 2]);
const copy = addon.copyBytes(bytes);
const view = addon.sameView(bytes);
```

`copy` is a new `Uint8Array`. The vector held bytes, and that's the
array type Neon creates from bytes. In contrast, `view === bytes`
is true. The result of `sameView` is still a `Uint8ClampedArray`.

```typescript
export declare function copyBytes(
    bytes: Uint8Array | Uint8ClampedArray
): Uint8Array;

export declare function sameView(
    view: Uint8Array | Uint8ClampedArray
): Uint8Array | Uint8ClampedArray;
```

The Rust wrapper `Uint8Array<T>` follows the `copyBytes` rule. TypeScript
5.9 distinguishes the two array types. A Node `Buffer` also works as
an argument here because it is a `Uint8Array`.

### Node buffers

Neon uses Node-API's `napi_is_buffer` to check a `JsBuffer`. That
check accepts any array-buffer view, including other typed arrays and
`DataView`. Node calls the union of these types `NodeJS.ArrayBufferView`.

A bare `Buffer<B>` return creates a Node `Buffer`. A `Handle<JsBuffer>`
or `Root<JsBuffer>` can return any view that passed the original check.
For those results a caller needs a check such as `Buffer.isBuffer(value)`
or `value instanceof Buffer` before using Buffer-specific methods.

An `ArrayBuffer` parameter requires the buffer itself. Before TypeScript
5.9 the compiler could also accept a typed array or Node `Buffer` for
that parameter. Neon rejects such views at runtime.

## Handles and roots

A `Handle` refers to a JavaScript value. A `Root` keeps a JavaScript
object available beyond the current scope. Where either is supported,
its Produces type must cover every value the corresponding JavaScript
type check accepts. A function can simply give the object back.

| Referent | Accepts | Produces |
|---|---|---|
| `JsValue` | `unknown \| undefined` | `unknown` |
| `JsString`, `JsNumber`, `JsBoolean` | `string`, `number`, `boolean` respectively | Same |
| `JsNull`, `JsUndefined` | `null`, `undefined` respectively | Same |
| `JsBigInt` with Node-API 6 | `bigint` | `bigint` |
| `JsObject` | `object` | `object` |
| `JsFunction` | `Function` | `Function` |
| `JsPromise` | `Promise<unknown>` | `Promise<unknown>` |
| `JsError`, `JsDate`, `JsArrayBuffer` | `Error`, `Date`, `ArrayBuffer` respectively | Same |
| `JsArray`, `JsBuffer` | `unknown[]`, `NodeJS.ArrayBufferView` respectively | Same |
| `JsTypedArray<T>` | All typed arrays accepted for `T` | Same, including the clamped array for `u8` |
| `JsBox<P>` | Box with payload `P` | Same |

`JsDate` requires Node-API 5. Roots require an object type. The explicit
`undefined` in the Accepts entry for `JsValue` makes a trailing parameter
optional.

For `Handle<JsObject>`, the declared Accepts type `object` includes
functions. Node-API assigns functions a separate kind, so Neon's object
check rejects them. This lets some invalid calls compile. In the Produces
direction, `object` covers all values the handle can return.

### What Node passes to a native function

Even with a strict JavaScript caller, a native function receives `this`
as a non-strict JavaScript callee would. Node boxes primitives and
substitutes the global object for `null` or `undefined`.

For example, `f.call(1)` and `f.call(new Number(1))` both deliver a
`Number` object. The Rust receiver type determines how Neon reads that object.

Neon first tries the value it actually received. A receiver of type
`Handle<JsObject>` gets the `Number` object. If conversion reports a
mismatch, Neon checks for a boxed number, string, boolean or bigint and
tries its primitive value. A receiver of type `f64` therefore works for
both calls.

The checks use the built-in wrappers' `prototype.valueOf` functions.
An arbitrary object's own `valueOf` can't establish that it is a genuine
wrapper. With Node-API 6 or later Neon captures these functions per module
instance at load, retrying on first use if capture fails. Replacing a
global constructor or a prototype method afterwards normally has no effect.
Earlier Node-API versions look them up on demand. No version can guarantee
pristine built-ins if code changed them before load.

The declared types `this: number` and `this: object` describe the usual
calls. They exclude some working calls because the original distinction
between a primitive and its wrapper is lost. The callback can't recover
a nullish receiver either. Neon removes explicit top-level `null` and
`undefined` members from receiver unions. A receiver of `Option<f64>`
therefore becomes `this: number`. If nothing remains, the type is `never`.

## Optional values

In this table `T` stands for the JavaScript type of the payload under
the given conversion. Both columns describe the entire value.

| Rust position | Accepts | Produces |
|---|---|---|
| Bare `Option<T>` | `T \| null \| undefined` | `T \| undefined` |
| Bare `Option<Json<T>>` | `T \| null \| undefined` | `T \| undefined` |
| `Json<Option<T>>` | `T \| null \| undefined` | `T \| null` |
| `Option<T>` in a `json` function | `T \| null \| undefined` | `T \| null` |

The outermost conversion decides how to produce `None`. Bare `Option`
produces `undefined` before JSON is involved. Serde serializes `None`
as `null`. Aliases such as `type Payload<T> = Json<Option<T>>` have
the same behavior as the types they name.

Only a top-level optional JSON argument gets the extra `undefined` in
its Accepts type. For `Array<Vec<Json<Option<u32>>>>` the declaration
accepts `readonly (number | null)[]`. The runtime also accepts an
`undefined` element, but a nested JSON type uses the serialized
description shared with results. The [positional argument rule](01-signatures.md#positional-arguments)
determines when a parameter gets a question mark.

## Promise fulfillment

For an inferred async or task result, Neon starts with the successful
result type `T`. It applies the first applicable rule below.

1. If a top-level union member is `unknown`, `object` or a Neon class
   with a runtime `then` method, the declaration is `Promise<unknown>`.
   This includes the case where `T` itself is one of those types.
2. If the expression contains the identifier `Promise`, the declaration
   is `Promise<Awaited<T>>`. TypeScript's
   [`Awaited`](https://www.typescriptlang.org/docs/handbook/utility-types.html#awaitedtype)
   models the value reached by following a promise to fulfillment.
3. Otherwise the declaration is `Promise<T>`.

| Successful result | Declaration | Reason |
|---|---|---|
| Bare `f64` or bare `()` | `Promise<number>` or `Promise<void>` | Ordinary fulfillment |
| JSON `()` | `Promise<null>` | JSON unit is still `null` |
| `Root<JsPromise>` (a retained JavaScript promise) | `Promise<Awaited<Promise<unknown>>>` | The outer promise adopts the inner one |
| An opaque `object`, including in a union | `Promise<unknown>` | It could have a callable `then` |
| A Neon class `Job` with a `then` method, or `Job \| undefined` | `Promise<unknown>` | The method can resolve to something other than a `Job` |
| An array of those jobs | `Promise<Job[]>` | Adoption stops at the array |

The method `then(this: Job, resolve: Function): void` doesn't specify
what `resolve` receives. Applying `Awaited<Job>` can even yield `never`.
A method renamed to `then` counts, including a method omitted from
the file by `ts_skip`. The check considers the value being returned,
so a `Job` inside an array doesn't cause the array to be treated as a
thenable. As with TypeScript's `Promise.resolve`, the model can't predict
arbitrary JavaScript adding `then` to an object later.

## Built-in JSON types

These are the serialized types that `neon-typescript` supplies in a
module without an adapter. An [adapter import](#json-provider-coverage)
gives the adapter priority even for standard library types.

Neon uses the same type for Accepts and Produces, subject to the top-level
optional argument rule and the limitations below. A component type such
as `T` must itself have a `TsJson` implementation where the containing
type needs its description.

| Rust | TypeScript |
|---|---|
| `f32`, `f64`, signed and unsigned integers through 64 bits, `isize`, `usize` | `number` |
| `String`, `str` and `&str` | `string` |
| `bool` | `boolean` |
| `()` | `null` |
| `Option<T>` | `T \| null` |
| `Vec<T>`, `[T]` slices, `HashSet<T>`, `BTreeSet<T>` | `T[]` |
| `HashMap<K, V>`, `BTreeMap<K, V>` | `Record<string, V>` |
| `(A, B)`, `(A, B, C)` | `[A, B]`, `[A, B, C]` |
| `Box<T>`, `Arc<T>`, `Rc<T>`, `RefCell<T>`, `&T`, `&mut T` | `T` |
| `Result<T, E>` *as data* | `{ Ok: T; Err?: never } \| { Err: E; Ok?: never }` |

Transparent wrappers include unsized payloads such as `Box<str>` and
`Arc<[T]>`. Serializing `Arc` and `Rc` requires serde's `rc` feature.
Slices and fixed-size arrays differ. The slice rule doesn't imply
a `TsJson` implementation for every `[T; N]`.

### Results stored as data

For `Json<Result<i32, String>>`, serde writes either `{"Ok": 1}` or
`{"Err": "failed"}`. The built-in declaration excludes the other key
in each variant. A caller can read `x.Ok` as `number | undefined`.
TypeScript rejects `{ Ok: 1, Err: "failed" }`, as serde does.

With the ts-rs adapter, the type is `{ Ok : number } | { Err : string }`.
TypeScript allows an object with both keys. It also requires narrowing
before reading `x.Ok`, for example with `"Ok" in x`. Both differences
matter to callers even though the JSON is unchanged.

A function returning `Result<T, E>` directly is
[different](01-signatures.md) because the error controls the call.

## JSON provider coverage

The [`SearchHit` example](02-json.md) combines two choices. Deriving
`TS` gives ts-rs a description of the hit. Importing the adapter in
the module that exports `echo_hit` tells Neon to use that description.

### The lookup rule

`use neon_ts_rs::prelude::*;` brings in `TS` and anonymously imports
`UseTsRs`. The narrower `use neon_ts_rs::UseTsRs as _;` suffices when
the module only needs the adapter. Importing just `ts_rs::TS` makes
the derive available but leaves Neon using its built-in provider.

1. With the adapter in scope, Neon first tries ts-rs for JSON payloads.
   The adapter supports types implementing `TS + 'static`.
2. If that fails, or if no adapter is in scope, Neon tries the built-in
   provider. It uses `TsJson` implementations supplied by Neon or written
   by hand.
3. If neither works, Neon emits `unknown` and collects no supporting
   declarations for that position.

For a bare conversion like `Either`, each attempt must describe the
[whole conversion](04-generation.md#what-if-the-selected-provider-cant-describe-the-type).
Two adapters in scope make the choice ambiguous. Rust reports a compile
error when the `typescript` feature enables that lookup.

### What the adapter can describe at an export

The same `SearchHit` implements `TS` in both columns. Only the import
in the exporting module changes. Aliases have the same coverage as
the types they name.

| Rust position | With ts-rs adapter | Without adapter |
|---|---|---|
| `hit: SearchHit` in a `json` export | `hit: SearchHit` | `hit: unknown` |
| `hit: Json<SearchHit>` | `hit: SearchHit` | `hit: unknown` |
| `hit: Option<Json<SearchHit>>` as the last argument | `hit?: SearchHit \| null` | `hit: unknown` |
| `Result<Json<SearchHit>, String>` as a result | `SearchHit` | `unknown` |
| `hits: Json<Vec<SearchHit>>` | `hits: Array<SearchHit>` | `hits: unknown` |
| `result: Either<Json<SearchHit>, String>` | `result: SearchHit \| string` | `result: unknown` |

The import also affects types both providers support. The JSON version
of [`firstScore`](00-typescript.md#motivation) accepts `number[]` with
the built-in provider and `Array<number>` with ts-rs. Both describe
the same arrays. [Map keys](#map-keys) and [results stored as data](#results-stored-as-data)
can differ in which programs type-check.

### Types defined in other crates

The addon can't add a derive to a dependency's type. If that type
implements `TS`, the adapter can use it even inside another conversion.

The test addon has a function whose `fields` parameter has type
`Either<Json<IndexMap<String, FieldDescriptor>>, bool>`. It enables
serde support for `IndexMap` and the `indexmap-impl` feature of ts-rs.
Neon generates this declaration.

```typescript
export declare function tsForeignNested(fields: { [key in string]: FieldDescriptor } | boolean): boolean;
```

The adapter also collects the definition of `FieldDescriptor` even if
the map is the only route to it.

Support depends on the version and features of ts-rs in the addon.
For example, ts-rs 12 supports `IndexMap` but has no implementation for
`ordermap::OrderMap`, even though the latter wraps an `IndexMap` and
preserves the same order. The same dependency on generator support
applies to types such as `chrono::DateTime`.

If neither provider supports a foreign type, the addon can wrap it in
a local type with the same JSON representation or supply a
[type override](03-objects-and-names.md#overrides-and-omissions).
An override that names another type still needs a definition for it.

### A shared types crate

A library shared by an addon and a Rust application can remain
independent of Neon. Its definition of a hit can stay as follows.

```rust
#[derive(serde::Serialize, serde::Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    pub doc_id: u32,
    pub score: Option<f64>,
}
```

The addon imports the adapter in each module that exports functions
using these hits. Even a hit inside `Either` needs no change to the
shared crate. Its existing ts-rs options still apply, and the library
can continue to generate its own files.

### A manual implementation

A manual implementation shows how little information Neon actually needs.
Here a document ID serializes as a single string. The addon gives that
string a name in the generated API.

```rust
#[derive(serde::Serialize)]
#[serde(transparent)]
struct DocumentId(String);

impl neon::typescript::TsJson for DocumentId {
    fn ts_json() -> std::borrow::Cow<'static, str> {
        "DocumentId".into()
    }

    fn ts_json_decl() -> Option<std::borrow::Cow<'static, str>> {
        Some("type DocumentId = string;".into())
    }
}
```

`ts_json()` supplies the expression `DocumentId`. The default collection
logic picks up the declaration returned by `ts_json_decl()`. Returning
`string` directly from `ts_json()` would eliminate the need for a separate
declaration. A more complex implementation that refers to other named
types must also collect those declarations.

The built-in provider can use this implementation even in a module
with the adapter import because `DocumentId` lacks `TS`. If it also
implemented `TS`, ts-rs would take precedence in that module.

Now consider a return type of `Either<Json<SearchHit>, Json<DocumentId>>`.
Only ts-rs can describe the hit and only the built-in provider can
describe the ID. Neither can describe the whole return type, so Neon
declares it as `unknown`.

`DocumentId` uses Neon's re-export of the trait. The `echoHit` addon uses
`neon`, `serde` with derives, `ts-rs` and `neon-ts-rs`. Neither arrangement
requires a direct dependency on the crate that defines the shared
`TsJson` trait, `neon-typescript`.

## Omitted fields

In the [`echoHit` example](02-json.md), the Rust field `score: Option<f64>`
produces a required JavaScript property. The value for `None` is `null`.

Now suppose the addon changes the serialization policy to omit scores
that are absent. The table shows just the `score` field, with `docId`
left out for clarity.

| Attributes on `score` | JSON for `None` | ts-rs 12 declaration |
|---|---|---|
| None | `{"score":null}` | `score: number \| null` |
| `#[serde(skip_serializing_if = "Option::is_none")]` | `{}` | `score: number \| null` **(mismatch)** |
| `#[serde(skip_serializing_if = "Option::is_none", default)]` | `{}` | `score?: number \| null` |
| `skip_serializing_if` as above plus `#[ts(optional)]` | `{}` | `score?: number` |

The second row is a *return-type bug*. A TypeScript caller can check
`hit.score !== null` and then call `hit.score.toFixed()`. If the key is
absent the check succeeds and the call throws. The third and fourth rows
show two ways to make the possibility of omission visible to TypeScript.
Only the serde attribute changes the actual JSON.

A skipped field of another type may still be required on input.
For example, `tags: Vec<String>` can be omitted on output when empty
while the declaration still requires `tags: Array<string>`. See
[ts-rs #394](https://github.com/Aleph-Alpha/ts-rs/issues/394).

### Additional values that work on input

TypeScript can reject a working call when an `Option` field is missing
or serde accepts a field via `#[serde(default)]` or `#[serde(alias = "…")]`.

Neon also runs `JSON.stringify` before deserializing. A `Date` can supply a string via
`toJSON`. A typed array, `ArrayBuffer`, `Error` or `Promise` may supply a
JSON object acceptable to a map. A function or symbol can stringify to
`undefined`, accepted as unit or `None`. We don't try to list every value
with an equivalent serialization. The predictable exception for an optional
*argument* is covered in [Signatures](01-signatures.md).

### Numbers

- **Large integers.** serde_json writes JSON numbers. ts-rs defaults to
  `bigint` for large integers. The adapter sets `Config::with_large_int`
  to `"number"`. JavaScript represents these values as numbers
  and can lose integer precision.
- **Range and integrality.** TypeScript's `number` admits fractions,
  negatives and out-of-range values. `Json<u8>` rejects `256`. An unsigned
  field rejects `-1`. By contrast, bare `i32` and `u32` use Node-API's
  `napi_get_value_int32` and `napi_get_value_uint32`. They convert numbers,
  truncating fractions and mapping `NaN` and infinities to zero.
- **Non-finite floats.** JSON can't represent `NaN` or either infinity.
  serde_json writes `null`, *even though the declaration says `number`*.
  In reverse, `JSON.stringify` turns these numbers into `null`, which a
  JSON float rejects. TypeScript can't exclude them from `number`. A bare `f64` preserves non-finite values.

### Map keys

A JSON object has string keys. The built-in map implementation uses
`Record<string, V>` regardless of `K`. This doesn't guarantee that serde
can parse every key as `K`. A string key that fails to parse can therefore
lead to a conversion error even when the argument type-checks.

With the adapter in scope, ts-rs describes the keys of a map whether
the map is a whole JSON value, a field or part of a larger conversion.
For `HashMap<u32, f64>` it emits `{ [key in number]: number }`. A
numeric index signature models numeric strings. The JSON keys are
still strings.

- **Reading a map.** With TypeScript 5.9 and `strict`, `m[7]`, `m["7"]`,
  `for (const k in m) m[k]` and `Object.entries(m)` all work.
  `Object.keys(m).forEach(k => m[k])` fails with TS7015 because `k`
  is a `string`. Indexing with `m[Number(k)]` or a type assertion works.
- **Passing a map.** TypeScript rejects the literal `{ abc: 1 }`.
  `Record<string, number>` admits it, but serde can't parse `"abc"` as
  a `u32`. Even a numeric index signature admits negative, fractional
  and out-of-range keys.

For `char` keys ts-rs uses `{ [key in string]: V }`. A unit enum
`Color` gives `{ [key in Color]?: V }` and a newtype `Id` over `u32`
gives `{ [key in Id]: V }`.

**Known limitation with boolean keys.** serde_json can write a
`HashMap<bool, V>` as an object such as `{"true":1}`. ts-rs 12 emits
`{ [key in boolean]: V }`. TypeScript rejects `boolean` as a key type
(TS2322), so the declaration file fails to compile. This affects both
fields and top-level maps in modules using the adapter. Neon passes
through the provider's output. This is reported upstream as
[ts-rs#517](https://github.com/Aleph-Alpha/ts-rs/issues/517), with a
proposed fix in [ts-rs#518](https://github.com/Aleph-Alpha/ts-rs/pull/518).

## Conformance

`test/napi/src/js/conformance.rs` supplies representative Neon exports.
That module uses the built-in provider. The consumer tests in
`test/napi/lib/typescript.js` also check declarations from modules
that import the ts-rs adapter.
In `test/napi/lib/conformance.js` each sample pairs an actual JavaScript
value with a TypeScript expression for that value.

For the Accepts column, the test calls the export and asks TypeScript to check
the corresponding call. It compares the two answers. An exception needs
a reason in the test table. For example, the declaration excludes some
working calls involving JSON inputs, mutable array handles and boxed
receivers. A declared `object` argument admits some calls that fail.

For the Produces column, the test checks that each returned sample is assignable
to the declared type. For a handle or root it includes values that the
addon accepted and can return unchanged. A value outside the declared
type is a bug. Two known hazards outside the bare conversions are
non-finite JSON numbers and conditionally omitted fields described as
required by ts-rs.

[Next · Rationale and alternatives →](06-decisions.md)
