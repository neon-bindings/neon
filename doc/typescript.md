# TypeScript Declaration Generation for Neon

## Status

This is the agreed design, presented as a single coherent design rather than a
change-set, and the PR implements it. Type information for user data types comes
from third-party generators (via an adapter) rather than a Neon-owned derive. The
ts-rs adapter (`neon-ts-rs`) currently lives in-tree for end-to-end dogfooding and
will move to its own repository before release (see
[Crate & repository layout](#crate--repository-layout)).

## Motivation

Neon modules export Rust functions and classes to JavaScript via `#[neon::export]`.
Today, to give TypeScript consumers proper type declarations, a module author must
hand-write a `.d.ts` file (or a TypeScript wrapper) that redeclares every export
with its correct signature — tedious, error-prone, and a real barrier to a good
TypeScript experience.

The [tantivy-node](https://github.com/dherman/tantivy) project is a representative
example: a hand-written [wrapper](https://github.com/dherman/tantivy/blob/main/src/index.cts)
redeclares every function exported by the
[Rust addon](https://github.com/dherman/tantivy/blob/main/crates/tantivy-node/src/lib.rs).
Those raw addon declarations are entirely mechanical — they mirror the Rust
signatures with types translated to TypeScript — yet must be maintained by hand.

The goal is to **automatically generate `.d.ts` declarations** for a Neon module's
exports.

## Scope

A Neon module typically has two layers of TypeScript API:

1. **Raw addon declarations** — the flat functions, classes, and boxed types that
   `#[neon::export]` produces directly.
2. **Idiomatic wrapper API** — hand-authored types that wrap the raw addon into a
   pleasant surface.

Layer (2) is inherently authorial. **This feature targets layer (1)**: correct,
complete declarations for the raw exports. It's entirely mechanical, eliminates
the most tedious part of the workflow, and gives wrapper authors a typed
foundation.

## Design overview

The guiding principle is that **every declaration describes what actually happens
at runtime**, and where Neon can't know, it says `unknown` rather than guessing.
Precisely:

- **A return type includes every value the function can produce.** It may be
  wider, but it never promises something that doesn't happen. A return type
  narrower than the runtime is a bug.
- **An argument type matches what the runtime accepts, except where documented.**
  It's wider where TypeScript can't express the exact set or Neon can't know it
  (`object` admits functions; a type with no known TypeScript type is `unknown`),
  so `tsc` misses some invalid calls. It's narrower only in three documented cases,
  where an unusual but valid call may need a cast: JSON arguments, which are
  declared with the shape serde emits although serde may accept more on input
  (`#[serde(alias)]`, for example; see
  [Alternatives considered §9](#alternatives-considered)); a `Handle<JsArray>`,
  which is declared mutable, so it rejects a readonly array, because Rust may
  mutate it; and receivers, which are declared idiomatically although the runtime
  also accepts a wrapper object for a primitive (`f.call(new Number(3))` for
  `this: number`) and a boxed primitive for an object (`f.call(3)` for
  `this: object`). Any other mismatch is a bug.

The documented cases are `object` (in
[Where type information comes from](#where-type-information-comes-from)), map keys,
JSON integers and non-finite floats (in
[Serde fidelity](#serde-fidelity-is-the-generators-concern)), §9, including
JSON arguments' `JSON.stringify` conversion, and array handles and receivers (in
[Generation and output](#generation-and-output)). The TypeScript conformance test
(`test/napi/lib/conformance.js`) checks the rule for every shape Neon owns: it calls
each conversion with a set of sample values, asks `tsc` whether each call is allowed
by the generated declarations, checks every returned value against its declared
type (including, for a `Handle` or `Root`, each value it accepts, since it can be
returned as it came in), and fails on any difference not listed, with its reason,
in its table of exceptions. (It runs with the TypeScript version the repository's
lockfile pins, and checks that it's at least 5.9.) Two known
return-type mismatches come from outside Neon's own conversions, and both are
documented under [Serde fidelity](#serde-fidelity-is-the-generators-concern): a
ts-rs field with `skip_serializing_if` but no `default` is declared required though
it may be omitted (adding a serde or ts-rs attribute fixes it), and a non-finite
float in JSON is declared `number` though it arrives as `null`.

Every value that crosses a Neon export boundary goes through one of two
conversions, and the same Rust type can look different in each:

- **JSON** — `Json<T>`, or anything under `#[neon::export(json)]`. The value is
  serialized with serde, so its TypeScript type is whatever serde_json produces.
- **Bare** — everything else. The value goes through Neon's own `TryFromJs` (for
  arguments) or `TryIntoJs` (for return values).

| Rust type | through JSON | bare argument | bare return |
|---|---|---|---|
| `Vec<f64>` | `number[]` | `Float64Array` | `Float64Array` |
| `Option<T>` | `T \| null` | `T \| null \| undefined` | `T \| undefined` |
| `Arc<T>` | `T` (with serde's `rc` feature) | opaque box | opaque box |
| `()` | `null` | — | `undefined` (rendered `void`) |

Neither conversion changes; the two really do differ, and that's intentional (a bare
`Vec<f64>` *should* be a typed array). What Neon does is pick, for each argument and
return type, the TypeScript type of the conversion that actually runs there.

Responsibility for those types splits along the same line:

- **Neon owns the bare conversions and the export→declaration machinery.** Its
  conversions are sealed — every one is defined by Neon — so Neon knows the exact
  TypeScript type of each. The `#[neon::export]` / class macros collect type
  metadata at compile time; at runtime, `generate()` walks it and renders a `.d.ts`.

- **The JSON shape of user data types (and other foreign types) comes from a
  third-party generator** (ts-rs or specta), reached through a thin *adapter*. Neon
  does **not** own a serde-aware derive macro. Understanding serde's serialization
  (renames, enum tagging, flatten, optionality, generics) is an open-ended
  maintenance treadmill that tracks the evolution of serde and Rust; a mature crate
  like ts-rs already owns it. See [Design rationale](#design-rationale) for why.

The crate picture:

```
neon-typescript          the JSON contract: the TsJson trait + built-in impls
  (no third-party deps)   for std/core types. Rarely changes.
     ▲            ▲
     │            │
   neon        neon-ts-rs / neon-specta     the adapters
(TsFromJs, TsIntoJs,
 the macros, generate())
```

- **`neon-typescript`** — the `TsJson` trait (the JSON shape) and its impls for
  std/core types. No dependency on serde, ts-rs, specta, or `neon`. The contract the
  adapters bind to; deliberately minimal and semver-stable.
- **`neon`** — depends on `neon-typescript`. Defines `TsFromJs` / `TsIntoJs` (the
  bare shapes) next to its conversions, plus `generate()`, auto-attach, and the
  export/class metadata macros.
- **`neon-ts-rs` / `neon-specta`** — adapters. Each depends on `neon-typescript` and
  its upstream (ts-rs / specta) — **not** on `neon`. Versioned independently to track
  the upstream. See [Crate & repository layout](#crate--repository-layout).

## Architecture

### Three traits, one per conversion

Each trait is named after the Neon conversion it describes:

| Conversion that runs | TypeScript trait | Lives in |
|---|---|---|
| serde_json, via `Json<T>` | `TsJson` | `neon-typescript` |
| `TryFromJs` (bare arguments) | `TsFromJs` | `neon` |
| `TryIntoJs` (bare returns) | `TsIntoJs` | `neon` |

All three are deliberately minimal and string-based:

```rust
// neon-typescript
pub trait TsJson {
    /// The TypeScript type *expression*: "number", "string[]", "SearchResult", …
    fn ts_json() -> Cow<'static, str>;

    /// An optional top-level declaration this type needs (an interface or type
    /// alias). `None` for primitives.
    fn ts_json_decl() -> Option<Cow<'static, str>> { None }

    /// Add this type's own declaration plus its transitive declarations to
    /// `decls`, keyed by name for dedup.
    fn ts_json_collect(decls: &mut BTreeMap<String, String>) { /* add ts_json_decl */ }
}

// neon — sealed with the same trait as `TryFromJs` / `TryIntoJs`
pub trait TsFromJs: Sealed {
    fn ts_from_js() -> Cow<'static, str>;
    fn ts_from_js_collect(_decls: &mut BTreeMap<String, String>) {}
}
pub trait TsIntoJs: Sealed {
    fn ts_into_js() -> Cow<'static, str>;
    fn ts_into_js_collect(_decls: &mut BTreeMap<String, String>) {}
}
```

No derive, no serde parsing, no AST lives in any of them. (A structured-AST output is
deferred; see [Alternatives considered §1](#alternatives-considered).) The methods
have distinct names so a type implementing several traits (`String` implements all
three) is never ambiguous.

**Why the traits live where they do.** `TsJson` is what the adapters implement, and
adapters depend only on `neon-typescript` so they can version with their generator;
its std impls (`Option`, `Vec`, maps, tuples) can only be written in the trait's own
crate. `TsFromJs` / `TsIntoJs` describe Neon's own conversions: their impls need
Neon's types and traits (`Binary`, `Handle`, `Boxed`), they're sealed with the same
`Sealed` trait as the conversions, and the orphan rule only allows
`impl<T: Binary> TsFromJs for Vec<T>` if the trait is local to `neon`. Adapters never
touch them.

**The bare side is split by direction; the JSON side isn't.** A bare conversion's
input and output really differ — `TryFromJs` accepts `null` or `undefined` for
`None`, while `TryIntoJs` produces `undefined` — and Neon knows both exactly, so it
describes both. serde can also accept more than it emits (`#[serde(default)]`,
aliases, missing `Option` fields), but those differences come from the user's serde
attributes, which only the generator sees, and generators produce a single type. Using
the serialized shape for an input is stricter than serde rather than looser: it may
reject some valid input, but never accepts invalid input. See
[Alternatives considered §9](#alternatives-considered).

**Transitivity is decentralized.** There is no central tree-walk. Each composite
type's `*_collect` adds its own declaration and then collects from its component
types; the transitive walk emerges from that call chain. `generate()` seeds the walk
from each export's parameter and return types, and the `BTreeMap` keyed by type name
dedups declarations referenced from multiple places.

### Which conversion runs at a position

For each argument and return type, the macro decides which trait to consult:

1. **Peel control flow.** A returned `Result<T, E>` is not data: the `Err` is thrown,
   so only `T` is observable. The macro looks through it (including one-parameter
   aliases like `anyhow::Result<T>` and `NeonResult<T>`). Async and task exports wrap
   the result in `Promise<…>`.
2. **JSON positions** — the item is `#[neon::export(json)]`, or the type is a
   top-level `Json<T>` or `Option<Json<T>>`. The payload `T` is described with
   `TsJson` (and the adapter's `TsJsonExt`, if imported; see below). For
   `Option<Json<T>>`, the usual way to write an optional JSON argument, the result
   is wrapped the way the bare `Option` would wrap it: `T | null | undefined` as an
   argument, `T | undefined` as a return. The macro looks through these wrappers
   itself, rather than leaving them to the bare `Option` and `Json` impls, because
   only a lookup at the export site can see the user's `TsJsonExt` import; without
   it, a type that only implements `ts_rs::TS` would be `unknown`. A `Json<T>`
   nested anywhere else (say, in an `Either`) goes through the bare impls, which
   need a `TsJson` impl for `T`.

   A JSON *argument* of type `Option<T>`, whether a top-level `Json<Option<T>>` or
   an `Option<T>` parameter of a `json` item, is declared `T | null | undefined`
   rather than the JSON shape `T | null`. The `Json` extractor runs
   `JSON.stringify` on the argument, which returns `undefined` (not a string) for
   `undefined`. The extractor then deserializes a unit, and serde's `Option`
   reads a unit as `None`. Both facts are fixed (Neon's own extractor, and serde's
   built-in `Option` impl), not something the user's serde attributes control, so
   Neon can declare it for every `T`. With the
   [optional-argument rule](#generation-and-output), a trailing one is
   `options?: T | null`, the same as `Option<Json<T>>`, so the two spellings of an
   optional JSON argument have identical declarations. Returns keep the JSON shape,
   since a returned `None` serializes to `null`.
3. **Bare positions** — everything else: `TsFromJs` for arguments (looking through
   a reference such as `&Class`, which is extracted from the referent's JS value),
   `TsIntoJs` for returns and static properties.

A function or method with no declared return type is `void` on the bare path and
`null` on the JSON path (serde_json serializes the implicit `()` to `null`).

An exported `const` or `static` is converted like a return value and declared
`export declare const NAME: T;`. A `LazyLock<T>` converts through the value it holds,
so it's described as `T`.

### Where type information comes from

**JSON shapes (`TsJson`):**

1. **Built-in impls in `neon-typescript`**, matching serde_json:

   | Rust type | `ts_json()` |
   |---|---|
   | `f64`, `i32`, `u64`, `u8`, … | `number` (serde_json emits every number as a JSON number) |
   | `String`, `&str` | `string` |
   | `bool` | `boolean` |
   | `()` | `null` |
   | `Option<T>` | `T \| null` |
   | `Vec<T>`, `HashSet<T>`, `BTreeSet<T>` | `T[]` |
   | `HashMap<K, V>`, `BTreeMap<K, V>` | `Record<string, V>` (emitted as `globalThis.Record`; see [Generation and output](#generation-and-output)) |
   | `(A, B)`, `(A, B, C)` | `[A, B]`, `[A, B, C]` |
   | `Box<T>`, `Arc<T>`, `Rc<T>`, `RefCell<T>`, `&T` | `T` (serialized transparently; includes unsized `Box<str>`, `Arc<[T]>`, …) |
   | `Result<T, E>` (as data) | `{ Ok: T; Err?: never } \| { Err: E; Ok?: never }` (each variant excludes the other's key, which TypeScript's excess-property check wouldn't) |

   `HashMap` maps to `Record<string, V>` regardless of `K`, because JSON object keys
   are always strings. `Option<T>` is `T | null` because serde serializes `None` as a
   present `null` — see [Alternatives considered §2](#alternatives-considered).

2. **User data types**, via an adapter: the user derives the upstream generator's
   trait plus a trivial *bridge derive* that implements `TsJson` by delegating to it.
   See [Type providers](#type-providers).

3. **Foreign types** (e.g. `IndexMap`, `chrono::DateTime`) used directly as a JSON
   payload: described by the generator when the adapter's `TsJsonExt` is in scope
   (see [Type providers](#type-providers)). Neon owns no per-crate impls.

4. **Hand-written impls** for the rare user who uses no generator crate: a small
   `impl TsJson` (just `ts_json` + `ts_json_decl`). Neon is intentionally out of the
   derive business.

**Bare shapes (`TsFromJs` / `TsIntoJs`)** are implemented in `neon`, next to each
conversion:

| Rust type | argument (`TsFromJs`) | return (`TsIntoJs`) |
|---|---|---|
| `f64`, `i32`, `u32` (and more numbers for returns) | `number` | `number` |
| `String` (`&str`, `&String` for returns) | `string` | `string` |
| `bool` | `boolean` | `boolean` |
| `()` | `unknown \| undefined` (extraction ignores the argument; a trailing one is optional) | `undefined` |
| `Option<T>` | `T \| null \| undefined` | `T \| undefined` |
| `Result<T, E>` | — | `T` (the `Err` is thrown) |
| `Either<L, R>` | `L \| R` | `L \| R` |
| `Vec<T>` (`[T; N]`, `&[T]` for returns), `T: Binary` | the typed array (`Float64Array`, `BigInt64Array`, …; `u8` is `Uint8Array \| Uint8ClampedArray`) | the typed array (`Uint8Array` for `u8`) |
| `Array<T>` | `readonly Item[]` (a native JS array, which the extractor copies without mutating) | `Item[]` (a new array) |
| `ArrayBuffer<B>`, typed-array wrappers | `ArrayBuffer`, `Int8Array`, … (`Uint8Array<T>` is `Uint8Array \| Uint8ClampedArray`) | `ArrayBuffer`, `Int8Array`, `Uint8Array`, … |
| `Buffer<B>` | `NodeJS.ArrayBufferView` | `Buffer` |
| `Handle<JsX>`, `Root<JsX>` | the JS type (`string`, `object`, `Date`, `bigint`, …; `JsValue` is `unknown \| undefined`, `JsBuffer` is `NodeJS.ArrayBufferView`, `JsTypedArray<u8>` is `Uint8Array \| Uint8ClampedArray`) | the same, since a handle can be returned as it came in (`JsValue` is `unknown`) |
| `Boxed<T>`, `Arc<T>`, `Rc<T>`, `RefCell<T>`, `Ref<T>`, `RefMut<T>` | a branded box (see [Boxed types](#boxed-types)) | same |
| `Json<T>` (nested inside another bare type) | `T`'s JSON shape | same |
| a class | the class name | the class name |

Because the conversions are sealed, this table is closed: every bare conversion has a
shape, and a test can check that none is missing.

`Handle<JsObject>` is declared `object`, which is slightly wider than the runtime:
Neon's downcast rejects functions (their N-API type is `function`, not `object`),
but TypeScript's `object` includes them. TypeScript can't express "an object but not
a function": `Record<string, unknown>` would reject class instances, which are valid,
and tricks like `object & { call?: never }` reject real objects with a `call`
property. So a function passed where a `JsObject` is expected type-checks and throws.
As a return type, `object` is simply wider than what's produced, which is safe.

`ArrayBuffer` arguments are exact with TypeScript 5.9 and later. Earlier versions
compared `ArrayBuffer` structurally, so a typed array or `Buffer` was assignable to
it though Neon's downcast rejects them; for a consumer on such a version, the
declaration is wider, which is the allowed direction.

A buffer argument (`Buffer<B>`, `Handle<JsBuffer>`) is declared
`NodeJS.ArrayBufferView`, because N-API's buffer check, `napi_is_buffer`, accepts
any array-buffer view, including other typed arrays and `DataView`. It always has:
Node-API's first release (Node 8.0.0) already shipped with Node's internal buffer
check accepting any view, and Node now documents that `napi_is_buffer` accepts a
`Uint8Array`. Declaring only `Buffer` would make TypeScript reject calls that work.
A returned `Buffer<B>` creates a `Buffer`, so it's declared `Buffer`. A returned
`Handle<JsBuffer>` or `Root<JsBuffer>` is declared `NodeJS.ArrayBufferView`, because it may
be a handle that came in as an argument. A caller that knows it got a `Buffer` can
narrow with `Buffer.isBuffer(x)` or `x instanceof Buffer`, and a function that
creates a new buffer and wants callers to see `Buffer` can return `Buffer<B>`
instead.

`NodeJS.ArrayBufferView` is Node's own type for this (it's what Node's APIs take):
the union of the typed arrays and `DataView`. The global `ArrayBufferView` would be
simpler to read, but it's an interface, so TypeScript matches it structurally: any
object with `buffer`, `byteOffset`, and `byteLength` properties type-checks, though
the runtime rejects it. The union rejects such a look-alike. In exchange, a value
whose static type is the global interface (from an API that declares
`ArrayBufferView`) needs a cast, as any wider static type does.

The declaration isn't `Buffer | NodeJS.ArrayBufferView` either. The two admit the
same values, since every `Buffer` is a `Uint8Array`, but TypeScript merges the
method signatures of a union's members, so the union would allow
`x.toString("hex")`, whose encoding argument only a `Buffer` honors (a `Uint8Array`
ignores it and returns its comma-separated elements). `NodeJS.ArrayBufferView`
rejects that call until `x` has been narrowed to `Buffer`.

*Alternative considered:* tighten `JsBuffer`'s downcast to match `Buffer.isBuffer`
(`instanceof Buffer`), so that both directions could be declared `Buffer` exactly.
Every `JsBuffer` constructor already creates a real `Buffer`; only the downcast is
loose. But that would change runtime behavior Neon has had since it moved to
Node-API: code passing a `Uint8Array` (as `TextEncoder`, web streams, and `fetch`
produce) to a function taking a buffer would start throwing, against the direction
of both Node and the ecosystem. Functions that want "any bytes" can already take
`Uint8Array<T>`, `Vec<u8>`, or `Handle<JsTypedArray<u8>>`, all of which accept a
`Buffer` too.

Likewise, Neon's `u8` typed-array downcast accepts a `Uint8ClampedArray` as well as
a `Uint8Array`, so a `u8` typed-array argument (`Vec<u8>`, `Uint8Array<T>`,
`Handle<JsTypedArray<u8>>`) is declared `Uint8Array | Uint8ClampedArray`. TypeScript
5.9 doesn't treat one as assignable to the other. A returned `Vec<u8>` or
`Uint8Array<T>` creates a `Uint8Array`; a returned handle may be either.

An `Array<T>` argument is declared `readonly Item[]`: the extractor copies the
elements and never mutates the array, so a readonly array, or one frozen with
`Object.freeze`, is accepted, and TypeScript allows either. A `Handle<JsArray>` is
the caller's own array, which Rust may mutate, so it's declared `unknown[]` in both
directions, TypeScript's way of saying a function may mutate an array. That rejects
a readonly array even when the Rust code only reads it: a function that doesn't
mutate its argument can take `Array<T>` to say so. (Declaring the handle `readonly`
as an argument but mutable as a return would let a frozen array come back looking
mutable; declaring it `readonly` both ways would make every new array a function
returns readonly to its callers. A read-only alternative to `JsArray` that keeps
Rust from mutating it could get `readonly` declarations in both directions; see
[Follow-up work](#follow-up-work).)

`Handle<JsValue>` and `()` accept any argument, including an omitted one, so as
arguments they're `unknown | undefined`, which the optional-argument rule declares
`x?: unknown` when trailing. A fallback `unknown`, for a type Neon can't describe,
stays a required `unknown`, since nothing is known about whether it accepts
`undefined`.

### Graceful fallback: `unknown`

Enabling the `typescript` feature must never force a TypeScript impl on every type in
every export — a user typing part of their API should not be blocked by an export
that uses an opaque or un-annotated type. A type with no known TypeScript type is
declared **`unknown`** (not `any`): an `unknown` return must be narrowed before it can
be used, while `any` silently switches off type checking for everything it touches.
The same applies to types the macro can't name in a static context (`impl Trait`,
unsized slices). Being lenient by default is a deliberate, permanent commitment — see
[Alternatives considered §11](#alternatives-considered).

> The "probe" and "rung" vocabulary below is internal mechanism, for maintainers.
> Users never encounter it: the entire user-facing surface is one import,
> `use neon_ts_rs::prelude::*;`, explained in plain terms under
> [Type providers](#type-providers).

The fallback is achieved with **autoref-specialization probes** in the
macro-generated metadata, so the macros never emit a hard trait bound. There is one
probe per conversion. The JSON probe is a **three-rung ladder**, tried most-specific
first:

```rust
// In neon-typescript. (It lives here, not in `neon`, so that an adapter crate can
// hang its own rung on it; see below.)
pub struct TsJsonProbe<T>(pub PhantomData<T>);

// Rung 1 (most specific): inherent method, available only when T: TsJson.
impl<T: TsJson> TsJsonProbe<T> {
    pub fn neon_ts_type_of(&self) -> Cow<'static, str> { T::ts_json() }
}

// Rung 3 (fallback): reached via autoref for ALL T.
pub trait TsJsonFallback { fn neon_ts_type_of(&self) -> Cow<'static, str>; }
impl<T> TsJsonFallback for &TsJsonProbe<T> {
    fn neon_ts_type_of(&self) -> Cow<'static, str> { "unknown".into() }
}
```

**Rung 1** — the type has a `TsJson` impl (a built-in, a user type via the bridge
derive, or a hand-written impl). **Rung 3** — nothing matches; the type becomes
`unknown`, with no viral bounds and no compile error.

**Rung 2 (the adapter rung)** sits between them and is what lets a *foreign* payload
resolve through the generator instead of degrading to `unknown`. It is provided by the
adapter, because the orphan rule bars anyone but `neon-typescript` from implementing
`TsJson` for a foreign type — and `neon-typescript` can't name `ts_rs::TS`. So the
adapter defines its own trait and implements it for the *bare* probe:

```rust
// In neon-ts-rs. A new, adapter-local trait, so implementing it for a foreign
// type (TsJsonProbe is defined in neon-typescript) is orphan-legal ("you can
// always implement your own trait").
pub trait TsJsonExt { fn neon_ts_type_of(&self) -> Cow<'static, str>; }
impl<T: ts_rs::TS> TsJsonExt for TsJsonProbe<T> {
    fn neon_ts_type_of(&self) -> Cow<'static, str> { neon_ts_rs::ts_json::<T>() }
}
```

The `&`-levels are what order the rungs. The call site is `(&__probe).neon_ts_type_of()`,
so the receiver has type `&TsJsonProbe<T>`. Rung 2's method receiver is *also*
`&TsJsonProbe<T>` (`&self` on `impl … for TsJsonProbe<T>`), the same candidate as
rung 1's inherent method; since inherent methods outrank trait methods at the same
candidate, rung 1 wins whenever it applies and rung 2 catches the rest. Rung 3's
receiver is one autoref deeper (`&&TsJsonProbe<T>`, from `impl … for
&TsJsonProbe<T>`), so it is reached only after both.

The bare probes (`TsFromJsProbe`, `TsIntoJsProbe`, in `neon`) have the same shape
with **two rungs**: the conversion's shape, then `unknown`. There's no adapter rung,
because generators only describe serde shapes, which are never what a bare
conversion produces. Since every bare conversion has a shape, their fallback is only a
safety net. All three probe families use the same method names (`neon_ts_type_of`,
`neon_ts_collect_of`), so generated code can call whichever one applies. Every
method the generated code calls is prefixed `neon_ts_`, the probes' and the dispatch
chain's steps (below) alike: any in-scope trait with a method of the same name,
implemented broadly enough, is found before the fallback rung, so it would inject
its own text into the declarations at a probe, or break the build at a step; generic
names like `ts_type_of` or `bare` are too easy to share by accident.

**Looking through wrappers: the dispatch chain.** Rung 2 fires on the foreign type itself:
`Json<Foreign>: ts_rs::TS` is false and unfixable (the orphan rule bars anyone from
implementing ts-rs's trait for Neon's `Json`). So the JSON probe has to be
instantiated with the payload `T`, not the `Json<T>` wrapper. Likewise, a returned
`Result` is described by its `Ok` type, a JSON `Option` argument also accepts
`undefined`, and an exported `LazyLock<T>` converts through `T`. But a macro sees
only spellings, and a spelling can mislead (`type ApiResult<T> = Result<Vec<T>,
String>`), or contain pieces that aren't types on their own (`SIZE` in
`Result<SIZE>`, for a const-generic alias). So the macro doesn't look through
anything itself. It emits a **dispatch chain**: a sequence of method calls
that starts from the type exactly as written, `Shape::<R>::new()`, and steps through
it *by type* (`neon_ts_peel_result`, `neon_ts_bare`, `neon_ts_finish_return`, …), with the compiler
inferring each step's result. Each step is itself a small ladder, with a rung for
the wrapper it looks through and a fallback rung that passes anything else along.
The chain ends in the probe to call, which is called at the
export so that rung 2's trait is in scope. The steps, why they're split into
several stage types, and how to add one are documented for maintainers in the
`neon::typescript::dispatch` module (a private module: render it with
`cargo doc -p neon --features typescript,serde --document-private-items`). Peeling can't happen inside a generic helper
either way: there, a `T: TsJson` bound would exclude exactly the foreign types rung
2 exists for. The same constraint explains the one known gap:
a `Json` *nested* inside a bare wrapper the dispatch chain doesn't look through
(e.g. `Either<Json<A>, Json<B>>`; it does look through `Option<Json<T>>`) is
described by `impl<T: TsJson> TsFromJs for Json<T>`, which can't consult the adapter,
so a foreign payload there falls back to `unknown`. Workarounds: wrap the payload in
a newtype that derives `TsJson`, or set the type with `#[neon(ts_type = "...")]`.

**Lifetimes.** The metadata lives in statics, so a type's lifetimes are replaced
with `'static` before it's named there (`&'a str` becomes `&'static str`), except
those that are higher-ranked: lifetimes bound by a `for<'a>` binder, and elided or
`'_` lifetimes in a `fn(...)` pointer or `Fn(...)` bound, which are implicitly
higher-ranked (`fn(&str) -> &str` keeps them, since `fn(&'static str)` is a different
type). Since `type_name` isn't guaranteed to be unique, a box brand's owner is
recorded by its payload's `TypeId`, which is what the runtime compares, so two
different payloads with the same brand are reported as a collision (see
[Boxed types](#boxed-types)). Types that reach the macro through a
`macro_rules!` `$ty` fragment arrive wrapped in an invisible group, which the macro
looks through wherever it inspects a type's shape.

**Opting the adapter rung into scope.** Autoref specialization dispatches on an
*unqualified* method call, and for a *trait* method that only resolves if the trait is
`use`d in scope. Rung 1 is an inherent method (found via the fully-qualified probe
path — no import), and rung 3's fallback lives in a crate the macro knows, so the
macro brings it into scope itself (`use … as _;`). It cannot do that for rung 2's
trait, because it doesn't know which adapter the user chose. So the user brings it
in, once per module with exports, usually through the adapter's prelude:

```rust
use neon_ts_rs::prelude::*;   // includes `pub use TsJsonExt as _;`
```

This is the ordinary anonymous-extension-trait idiom (`use std::io::Write as _;`),
glob-imported: the name never appears in user code, and the methods are consumed
only by macro-generated code. If the import is absent (or the user uses no adapter),
resolution simply skips rung 2: real type or `unknown`.

### Metadata collection

Behind the `typescript` feature, the `#[neon::export]` / class macros emit a
metadata entry per export into a `linkme::distributed_slice`, matching the existing
`EXPORTS` pattern:

```rust
#[linkme::distributed_slice(TYPE_METADATA)]
static __META_search: ExportMeta = ExportMeta::Function(FunctionMeta {
    name: "search",
    params: &[ParamMeta {
        name: "query",
        // closures, resolved at runtime through the position's probe
        ts_type: || /* probe over the param type */,
        ts_collect: |decls| /* probe collect */,
    }],
    ret_type: || /* probe over the return type */,
    ret_collect: |decls| /* … */,
    is_async: false,
});
```

Using closures that resolve types at runtime (rather than baked-in strings) lets us
lean on Rust's trait resolution for delegation and generics. `generate()` walks
`TYPE_METADATA`, resolves each type, collects transitive declarations, and renders.

The metadata types (`ExportMeta`, `FunctionMeta`, `ParamMeta`, …) live in
`neon::macro_internal`: they're an implementation detail shared by the macros and the
generator, **not** public API. Macro expansions construct them with struct literals
inside user crates, so they could never be marked `#[non_exhaustive]`; keeping them
internal is what lets future work add fields (for example, source locations for
[generation-time reporting](#follow-up-work)) without a breaking change. This is
safe because `neon` pins `neon-macros` to an exact version, so the macros and the
types always change together.

Emission is gated so builds without the feature pay nothing, in two layers.
`neon`'s `typescript` feature enables `neon-macros/typescript`, and the macros only
generate metadata when `cfg!(feature = "typescript")` is set (resolved when
`neon-macros` compiles). But `neon-macros` is a proc-macro, built once for the host,
so its feature can be on because *another* `neon` in the build enabled it (a build
dependency, say) while the `neon` a crate compiles against has it off, and lacks the
probes the metadata refers to. So the macros wrap their metadata in a hidden
`neon::macro_internal::typescript_metadata!` macro, which keeps or discards it
according to how that copy of `neon` was compiled. With the feature off,
`#[neon::export]` contributes no metadata statics at all. `test/mixed-features`, a
crate with its own workspace (the main one would unify the features away), checks
this in CI.

### Boxed types

Several bare conversions store a Rust value in a `JsBox<P>`, which appears on the JS
side as an opaque value. Two boxes are interchangeable at runtime only if they hold
the same `P` (the downcast is by type), so the generated TypeScript is a *branded
interface* keyed on `P`:

```typescript
declare const __neon_tag: unique symbol;
export interface BoxedArcDatabase { readonly [__neon_tag]: 'Arc<Database>' }
```

`__neon_tag` is declared only within the file, without `export`: the addon has no
such export, so consumers can't import it, but the file's own declarations can use
it.

The payload `P` depends on the conversion: `Boxed<T>` boxes `T`, while a bare
`Arc<T>` boxes `Arc<T>` itself. So `Boxed<Database>` is `BoxedDatabase` and
`Arc<Database>` is `BoxedArcDatabase` — correctly distinct, since passing one where
the other is expected throws — while `Boxed<Arc<Database>>` and `Arc<Database>` share
a brand, since they produce the same `JsBox<Arc<Database>>`. `&RefCell<T>`, `Ref<T>`,
and `RefMut<T>` arguments borrow from a `JsBox<RefCell<T>>`, so they share the brand
of a returned `RefCell<T>`.

The brand string is `std::any::type_name::<P>()` with module paths stripped, and the
interface name is `Boxed` plus that string reduced to an identifier. Boxed types need
no TypeScript impl of their own. Two different types with the same name in different
modules would share a brand (see [Stability](#stability)).

### Class exports

`#[neon::export(class)]` / `#[neon::class]` know the full class structure at compile
time — constructor, methods (with receiver, attributes, return type), and const
properties — enough to emit a complete `declare class`. A class like:

```rust
pub struct Point { x: f64, y: f64 }

#[neon::export(class)]
impl Point {
    #[neon(name = "maxCoordinate")]
    const MAX_COORD: f64 = 1000.0;
    pub fn new(x: f64, y: f64) -> Self { /* … */ }
    pub fn distance(&self, other: &Self) -> f64 { /* … */ }
    pub fn translate(&mut self, dx: f64, dy: f64) { /* … */ }
    #[neon(task)]
    pub fn heavy_computation(self) -> f64 { /* … */ }
}
```

generates:

```typescript
export declare class Point {
    private readonly [__neon_tag]: unknown;
    constructor(x: number, y: number);
    static readonly maxCoordinate: number;
    distance(this: Point, other: Point): number;
    translate(this: Point, dx: number, dy: number): void;
    heavyComputation(this: Point): Promise<number>;
}
```

Notable rules: `#[neon(context)]` / `#[neon(this)]` parameters are internal plumbing
and hidden; the receiver (`&self` / `&mut self` / `self`) is declared as TypeScript's
non-positional `this` parameter (see [Receivers](#generation-and-output)); `async
fn` and `#[neon(task)]` methods return `Promise<T>`; a fallible constructor
(`Result<Self, E>`) drops the error (it becomes a throw); reference parameters
(`&OtherClass`) are typed as the class; const properties become `static readonly`.
Class members follow the same position rules as functions (methods marked
`#[neon(json)]` use JSON shapes).

The declaration is exported under the class's actual module binding, following
the same naming rules as the runtime (see PR #1117): a class is named by
`class(name = "...")` and its export binding by the export's `name = "..."`. When the
two differ (`#[neon::export(class(name = "X"), name = "Y")]`), the class is declared
as `X` and re-exported: `export { X as Y };`.

A bare `#[neon::class]` isn't exported by Neon. If user code exports it by hand
(`cx.export_value("Point", Point::constructor(&mut cx)?)`), Neon can't see under
what name, or whether it's exported at all. Mirroring JavaScript, where `class Point
{}` and `export class Point {}` differ by exactly the `export`, it's declared without
one: `declare class Point { … }`. Other exports can still refer to it (a function
returning a `Point` is declared as returning `Point`), but consumers can't import it
by name. To export a class with exact declarations, use `#[neon::export(class)]`.
Because a `.d.ts` module implicitly exports every top-level declaration unless it
contains an export statement, the generated file always ends with `export {};`.

A bare class takes the class-level TypeScript option, `#[neon::class(ts_skip)]`, and
rejects any other argument. Like every `ts_*` option, it's accepted whether or not
the `typescript` feature is on, so turning the feature off never breaks a build.

**Private constructors.** Some classes should only be constructed by Rust, because
an instance is only valid if Rust created it (a login session, or a handle tied to a
parent object, like a `Searcher` from `index.searcher()`). The rule is that the
`#[neon::class]` block is exactly what JavaScript sees: a `new` in it is a public
constructor, whose arguments must implement `TryFromJs`; with no `new` in it,
JavaScript can't construct the class, and its constructor throws a `TypeError`.
Rust-returned instances never go through a constructor: the class macro creates them
with a separate internal constructor and wraps the existing Rust value. Rust code
that needs a constructor of its own defines it in a separate, ordinary `impl` block,
where it isn't exposed to JavaScript, its arguments needn't implement `TryFromJs`,
and it's linted like any other Rust function. Such a class is declared
`private constructor();`, which matches the runtime: the type can be named and
checked with `instanceof`, but `new Session()` is a TS2673 error. (Omitting the
constructor from the declaration would be wrong: TypeScript would assume an implicit
public `constructor()`, and `new Session()` would type-check and then throw.)

*Why not an attribute.* An earlier revision marked a Rust-only constructor with
`#[neon(private)]` on `fn new`, plus a bodiless `#[neon(private)] fn new();` for a
class Rust builds with struct syntax, so that no unused function was generated.
Both worked, but nobody would guess them; keeping `new` out of the class block uses
nothing but ordinary Rust. That also retired the class macro's fallback for a class
with no `new`, a public constructor that called `Default::default()`: a class that
wants a public nullary constructor now writes `fn new() -> Self { Self::default() }`.
(That's a runtime change for classes written against `1.2.0-alpha.0`, which shipped
the fallback: they still compile, but their constructors now throw.) The earlier
TypeScript-only `ts_no_constructor` option and `ts_skip` on `fn new`, which declared a
constructor private while JavaScript could still call it, are compile errors that
explain the rule.

A class instance crosses the boundary through the class's own bare conversions, so
the class macro implements `TsFromJs` and `TsIntoJs` for the class type, both
returning the class name. Classes therefore appear by name when used as parameter or
return types in other exports (not as opaque boxes).

Every class declaration starts with `private readonly [__neon_tag]: unknown;`, which
makes it nominal. TypeScript compares classes structurally, so without it a plain
object with the same methods (`{ value: () => 42 }`) would type-check where a class
instance is expected, though Neon rejects anything that isn't a real instance. A
private member makes a class compatible only with itself, since each declaration's
private members are distinct, and the symbol key can't collide with a method name.
(TypeScript's own marker for this, `#private;`, would be the idiomatic choice, but it
fails under the default ES5 target.)

### Generation and output

`neon::typescript` exposes:

```rust
/// Render a complete `.d.ts` string, or report name collisions.
pub fn generate() -> Result<String, GenerateError>;
```

(A structured-AST API, `generate_ast()`, is deferred — see
[Alternatives considered §1](#alternatives-considered).)

The output is a `.d.ts` intended to sit beside the `.node` binary. Top-level items
are named `export declare` statements (with `export interface` / `export type` for
collected declarations):

```typescript
// Auto-generated by Neon. Do not edit.

declare const __neon_tag: unique symbol;
export interface BoxedArcSchema { readonly [__neon_tag]: 'Arc<Schema>' }
export type SearchResult = { /* … */ };

export declare function newSchema(schema: SchemaDescriptor): BoxedArcSchema;
export declare function commit(index: BoxedArcIndex): Promise<void>;

export declare class Point { /* … */ }

export {};
```

The trailing `export {};` matters: a `.d.ts` module implicitly exports every
top-level declaration unless it contains an export statement, which would make a
bare class (and the internal names behind aliased exports) importable.

**Names.** Every emitted name is made valid TypeScript, so one unusual name can't
make the whole file unparseable: a raw identifier's `r#` prefix is dropped from
parameter names and a reserved word gets a trailing `_` (`r#in` → `in_`), and from
default export and member names too (`fn r#match` is exported as `match`); a function
exported under a reserved word (`name = "delete"`), or as `eval` or `arguments`,
which strict mode forbids as bindings, is declared under an internal name and
re-exported (`export { __neon_export_delete as delete };`); a class whose name
TypeScript can't use as a class declaration (a predefined type like `number`), or
that would shadow a global type Neon's declarations use (`Date`, `Promise`, …), is
declared under an internal name and re-exported the same way
(`export { __neon_class_Date as Date };`), with other declarations referring to the
internal name; a reference to a global type that a declaration in the file shadows
(a ts-rs type named `Date`, say) is written `globalThis.Date`; a member name that
isn't an identifier (`#[neon(name = "two words")]`) is quoted, with control
characters written as `\uXXXX` (never as an octal escape like `\01`, which strict
mode forbids); and an export whose name isn't an identifier at all is omitted with a
comment (exporting it would need TypeScript 5.6's string export names).

Some names are compile errors instead, because they couldn't work at runtime, or
couldn't be declared: a class named `eval` or `arguments` (a class body is
strict-mode code); an export named `__proto__` (setting it on the exports object
replaces their prototype instead of adding an export); a static property named
`prototype` (a class's `prototype` can't be redefined, so the module would fail to
load) or `constructor` (TypeScript can't declare one, TS18006); and, as before, a
method named `constructor` or `__proto__`. A static property can be named `name` or
`length`, replacing the function's own; TypeScript allows that in a `declare
class`.

**Shadowed globals.** All of an addon's declarations share one file, so a JSON type
named after a global type (`Date`, `Record`, `Error`, …) hides that global for the
whole file. Neon writes its own references to global types as `globalThis.Date`,
then simplifies each to plain `Date` unless the file declares a type by that name,
so Neon's declarations are unaffected and the common case reads normally. That
covers every global type Neon itself emits. References written by someone else are
the exception: a `#[ts(type = "Record<string, unknown>")]` override, a `ts_type` or
`ts_returns` string, or ts-rs's own output (which writes `Vec<T>` as `Array<T>`).
Neon can't tell whether such a `Record` means the global or the file's own `Record`,
so it leaves it alone, and in a file that also declares `Record` it means the
latter. Write the reference as `globalThis.Record<string, unknown>` (Neon simplifies
it to `Record<string, unknown>` when nothing shadows it), or rename the JSON type's
declaration with `#[ts(rename = "...")]`, which changes only its TypeScript name,
not its JSON.

**Receivers.** A method unwraps its instance from JavaScript's `this`, and a
function that takes a `this` argument extracts it from `this` too, so both fail when
called without the right receiver: a detached method (`const f = point.x; f()`), or
a receiver function called as a property of the module (`addon.concat("!")`, whose
`this` is the module). Both are declared with TypeScript's `this` parameter
(`x(this: Point): number`, `concat(this: BoxedString, rhs: string): string`), which
isn't positional, so ordinary calls are unchanged, and `.call` and `.bind` with the
right receiver still type-check. A method's receiver is always declared, though
TypeScript libraries don't usually declare one: a detached JavaScript method fails
only if it uses `this`, but a Neon method always does. The receiver is the class
itself, not TypeScript's polymorphic `this`, since the runtime requires an instance
of the Neon class. Constructors and static properties have no receiver.

A native function gets its receiver the way a sloppy-mode JavaScript function does,
however it's called: a primitive receiver arrives boxed (`f.call(1)` passes a
`Number` object), and `null` or `undefined` arrives as the global object. So a
receiver that doesn't convert as it is, but is a boxed number, string, boolean, or
bigint, is converted from its primitive: `this: f64` accepts `f.call(1)` (and,
indistinguishably, `f.call(new Number(1))`), while `this: Handle<JsObject>` still
gets the `Number` object. (So the runtime accepts a little more than a receiver's
declared type: a wrapper object for a primitive type, and a boxed primitive for an
object type. The declarations stay idiomatic, `this: number` and `this: object`,
since a primitive and its wrapper can't be told apart once boxed.) The primitive is
read with the wrapper's original
`prototype.valueOf`, which is also the brand check; with Node-API 6, those are
captured when the module loads, so code that later replaces them, or rebinds
`globalThis.Number`, doesn't change how receivers convert. A receiver's declared type has no `null` or `undefined`
member, even for `this: Option<T>`, since the function can't receive either; a
receiver of `Option<T>` is declared `T`.

**Optional arguments.** A trailing parameter whose type has an `undefined` member is
declared optional, with `undefined` dropped from the union: a bare `Option<T>`
argument is `options?: T | null` rather than `options: T | null | undefined`. N-API
fills a missing argument with `undefined`, so the runtime can't tell an omitted
argument from an explicit `undefined`, and anything that accepts one accepts the
other. Without the `?`, TypeScript would still require the argument, and
`f(a, b)` would be a TS2554 error though it works. Only a *trailing* run is optional,
because TypeScript doesn't allow a required parameter after an optional one; an
`Option` argument followed by a required one keeps `| undefined`. The rule reads the
declared type, so it also applies to `ts_type` overrides (`"number | undefined"`
becomes `x?: number`), and to JSON `Option` arguments, which are declared with
`undefined` (see [Which conversion runs at a position](#which-conversion-runs-at-a-position)).
It doesn't apply to `unknown`, which admits `undefined` only implicitly. A JSON
`Option` is recognized by type, so an alias (`type Maybe<T> = Option<T>` in a `json`
export, or `type Payload<T> = Json<Option<T>>`) is declared the same way. A JSON
`Option` nested inside a bare type, as in `Array<Vec<Json<Option<T>>>>`, is declared
with its JSON shape alone (`(T | null)[]`), though an `undefined` element is
accepted too: a JSON shape serves both directions, so only the top-level argument
can add `undefined` (see [Alternatives considered §9](#alternatives-considered)).
The nested declaration is narrower than the runtime, never wider.

**Collisions.** Two different items declared under one name can't both be right:
`a::Config` and `b::Config` would get one declaration, silently mistyping every use
of the other; a data type and a class with the same name make the file invalid
(TS2300); and two exports with the same name would read as overloads, though at
runtime the last one replaces the first (#1152). Generation therefore checks two
scopes:

- **Export names,** what consumers import: functions, consts, exported class
  bindings, and the collected declarations (which are all exported).
- **Local names** inside the file: class declarations, collected declarations, the
  internal names behind aliased exports, and `__neon_tag`.

Each check follows TypeScript's declaration spaces: a type alias or interface
declares a type, a function or `const` declares a value, and a class declares both.
A type and a value can share a name (`type Config` and `function Config` are both
valid), so only two types or two values under one name collide. Collected
declarations are added with `neon_typescript::insert_decl`. If the same type is
reached from two places, its identical declaration is stored once; if a *different*
declaration arrives under a name that's already taken, it's recorded as a conflict. Box brands drop module paths, so they also record which payload
type owns each brand; otherwise `a::Database` and `b::Database` would produce
identical brands and silently become interchangeable.

A collision makes `generate()` return an error that lists every collision, with how
to rename (`name = "..."`, `class(name = "...")`, or the generator's rename, such as
ts-rs's `#[ts(rename = "...")]`). Auto-attach never fails `require()`: on a
collision, reading `Symbol.for("neon:types")` throws the error instead, so the
failure surfaces where the declarations are extracted. (They're only generated on
that read; see [Auto-attach](#generation-and-output).) Neon doesn't rename anything
itself, since the types are written by name into other declarations, and a
generated name would be an unpredictable part of the API.

**Supported TypeScript versions.** The generated declarations type-check with
TypeScript 4.5 and later, under `strict`. That was verified against the full output
of the test addon, which covers every shape Neon emits, with TypeScript 4.5, 4.7,
4.9, 5.0, and 5.9 (older versions produced no errors in the declarations, but
couldn't be checked cleanly, since no version of `@types/node` parses on them). One
behavior differs by version: before TypeScript 5.9, `ArrayBuffer` arguments are less
strict, accepting a typed array that Neon rejects at runtime, which is the allowed
direction (see [Bare shapes](#where-type-information-comes-from)). CI checks the
output with the TypeScript version the repository's lockfile pins (currently 5.9);
the conformance test requires at least 5.9, but that's a requirement of Neon's own
test suite, not of code consuming the declarations.

**Auto-attach.** When the `typescript` feature is on, Neon attaches the generated
declarations to the addon's module exports under `Symbol.for("neon:types")`, so a
small Node script can extract them without a Rust-side shim:

```js
const addon = require("./index.node");
require("fs").writeFileSync("index.d.ts", addon[Symbol.for("neon:types")]);
```

Auto-attach runs before user-defined exports, so it works even with a custom
`#[neon::main]`. During module init, it only defines the property, as a
non-enumerable getter (so copying the exports, as in `{ ...addon }`, doesn't read
it); the
declarations are generated the first time it's read, once per process. They're a
diagnostic that nothing at runtime depends on, so `require()` shouldn't pay for
them: generating them at load cost about 0.6 ms per process (3.3 ms in a debug
build) for the test addon's 387 metadata entries, every time it loaded, including
in production. Generating on read also keeps any failure, including a bug that
panics, out of `require()`. Module scoping (wrapping the output in `declare module "…" { … }`
for addons loaded through a shim) is out of scope for this iteration; a consumer who
needs it can wrap the flat output themselves.

### Escape-hatch attributes

The codegen handles common cases; a few per-item overrides cover the ragged edges:

- `#[neon(ts_skip)]` — exclude an item from the `.d.ts`. Works on functions,
  classes, methods, and static properties. Skipping a class omits its
  `declare class`, so other exports that use the class declare it as `unknown`. (To
  hide a constructor, leave `new` out of the `#[neon::class]` block; see
  [Class exports](#class-exports).)
- `#[neon::export(ts_returns = "...")]` (also on methods) — override the inferred
  return type with a literal TS string (e.g. for a type Neon can't infer). It's the
  declared return type exactly as written, so an async or task export writes the
  `Promise<…>` itself.
- `#[neon(ts_type = "...")]` on an individual function/method parameter — override
  that parameter's inferred type.

A deliberate `unknown` is written with these overrides (`ts_returns = "unknown"`),
which keeps it distinguishable from a type Neon simply couldn't describe.

### Feature-gating

TypeScript generation is behind a `typescript` feature on `neon`:

```toml
neon = { version = "...", features = ["typescript"] }
```

When off (the default), no metadata is emitted, `neon`'s TypeScript dependencies
(`neon-typescript` and `unicode-ident`) aren't pulled in, the `neon::typescript`
module doesn't exist, and there is zero impact on existing users (verified across
the napi feature matrix). (`neon-macros` uses `unicode-ident` regardless, to check
JavaScript identifiers in class and export names, but `proc-macro2` already depends
on it.)

## Type providers

User data types (the structs and enums carried across the boundary by `Json<T>`)
get their JSON shape from a third-party generator, reached through an adapter.

### The bridge derive

Rust's orphan rule forbids a blanket `impl<T: ts_rs::TS> TsJson for T` in an adapter
crate (and it would collide with the built-in impls). But the *user owns their type*,
so the adapter ships a trivial derive that generates the bridge impl in the user's
crate:

```rust
// neon-ts-rs generates, for the user's MyType:
impl neon_typescript::TsJson for MyType {
    fn ts_json() -> Cow<'static, str> { neon_ts_rs::ts_json::<Self>() }
    fn ts_json_collect(decls: &mut BTreeMap<String, String>) {
        neon_ts_rs::ts_json_collect::<Self>(decls);
    }
}
```

`neon_ts_rs::ts_json` / `ts_json_collect` delegate to `<Self as ts_rs::TS>`,
assembling a flat declaration set via ts-rs's `TypeVisitor`. For a generic type, the
impl is bounded by exactly that, `where Self: ts_rs::TS + 'static`, rather than by
`T: ts_rs::TS` on each parameter, so it inherits whatever bounds the type's `TS` impl
has (such as `#[ts(bound = "T: TS + Clone")]`). This bridge derive is
*trivial*: it reads none of the type's fields or serde attributes — it emits a fixed
delegation. All serde understanding stays in ts-rs. The generated impl names the trait
through a hidden re-export in the adapter (`::neon_ts_rs::__private::TsJson`) and
otherwise uses only fully-qualified `::std` / `::ts_rs` paths, so a consumer depends
on just `neon` + `neon-ts-rs` (+ `ts-rs`) — never on `neon-typescript` directly, which
stays a pure implementation detail. (This is the serde-derive convention: the derive
references its own crate's re-exports, not the underlying contract crate.)

### What the user writes

```rust
// ts-rs path: one import per module, and ts-rs's own derive.
use neon_ts_rs::prelude::*;

#[derive(Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
struct SearchResult { doc_id: u32, /* … */ }

#[neon::export(json)]
fn search(q: String) -> SearchResult { /* … */ }   // Json extraction unchanged
```

- **ts-rs user** — import `neon_ts_rs::prelude::*` and derive `TS`; the types are
  also visible to any ts-rs tooling. The prelude brings in `TS`, the `TsJsonExt`
  rung (anonymously), and the `TsJson` bridge derive, which is only needed for a
  `Json<T>` nested inside another bare type.
- **specta user** — derive `specta::Type` + `neon_specta::TsJson`; the types plug
  into the specta/Tauri ecosystem, with the (less stable) specta dependency
  quarantined in its adapter crate.
- **neither** — hand-write `impl TsJson` (see
  [Where type information comes from](#where-type-information-comes-from)).

Different types in one signature may use different adapters: each derive produces its
own `TsJson` impl, and Neon consumes only `TsJson`. (A single type can't use two
bridge derives, since that would be two impls of `TsJson` for one type.)

The prelude's `TsJsonExt` is what lets ts-rs describe a type in any JSON position
(`Json<T>`, `Option<Json<T>>`, or `#[neon::export(json)]`) without a `TsJson` impl:
the user's own `#[derive(TS)]` types, and **foreign types used directly as a JSON
payload**, such as `Json<IndexMap<String, Field>>`, which can't carry a derive you
didn't write. Without the import, such a type falls back to `unknown`. It can also be
imported on its own:

```rust
use neon_ts_rs::TsJsonExt as _;   // once per module with exports

#[neon::export]
fn fields(&self) -> Json<IndexMap<String, FieldDescriptor>> { /* … */ }
```

The `IndexMap` then renders through ts-rs (enable ts-rs's own `indexmap-impl`
feature) at your pinned ts-rs version, and the types reachable through it stay in
the output.

**Its reach is exactly the generator's type coverage.** `TsJsonExt` only covers a
foreign type that ts-rs itself implements; a foreign type ts-rs doesn't know still
types as `unknown`. In practice, reach for a generator-supported type: e.g. ts-rs 12
ships `indexmap-impl` but has no `ordermap` impl, so `IndexMap` works while
`ordermap::OrderMap` (insertion-ordered identically, and a thin layer over `IndexMap`)
does not. See [Graceful fallback](#graceful-fallback-unknown) for the mechanism, and
[Alternatives considered §4–5](#alternatives-considered) for why this beats
Neon-owned per-crate impls or a per-boundary wrapper.

### Adapter responsibilities

The generators are faithful to the *Rust type*; the JSON boundary is faithful to
*what serde_json serializes*. These differ in essentially one fixed place, so the
adapter carries a tiny bit of reconciliation:

- Configure large ints to `number` (ts-rs defaults `u64`/`i64` to `bigint`, but
  serde_json emits JSON numbers). Fixable via ts-rs `Config::with_large_int`.
- Add declarations with `neon_typescript::insert_decl`, so two different types
  with the same name are reported (see [Collisions](#generation-and-output)) rather
  than silently merged.

That is nearly the whole list. The adapter deliberately does **not** add `Option`
leniency (optionality is user-expressible via serde — see
[Alternatives considered §2](#alternatives-considered)) and does **not** normalize
output styling (bridged types render in their provider's idiom —
[§3](#alternatives-considered)). This is a *fixed* surface: it does not grow when
serde adds an attribute.

### Serde fidelity is the generator's concern

Because a user's types are described by ts-rs / specta, matching serde's actual
serialization is those crates' job, not Neon's. In particular, **optionality is
expressed with standard serde attributes.** ts-rs marks a field TypeScript-optional
(`f?`) exactly when it can be absent in both directions — i.e. with
`#[serde(skip_serializing_if = "Option::is_none", default)]`, which yields
`f?: T | null` (accepts a value, `null`, `undefined`, or omission). A plain
`Option<T>` renders as `T | null` (present, maybe null). Neon owns no optionality
policy.

**Pitfall: `skip_serializing_if` without `default`.** On its own,
`#[serde(skip_serializing_if = "...")]` leaves the field *required* in ts-rs's output
(`opt: number | null`, or `tags: Array<string>` with `Vec::is_empty`), while
serde_json omits the key, so a returned object can lack a field its declaration
says is present. This is a deliberate ts-rs choice (see ts-rs issue #394): one
declaration has to serve both directions, and serde still requires the field when
deserializing a non-`Option` type. Add `#[serde(default)]` (giving `f?: T | null`)
or `#[ts(optional)]` (giving `f?: T`) alongside it. Neon can't fix this in the
adapter, which sees only ts-rs's output, not the serde attributes. (Unlike ts-rs,
Neon knows each position's direction, so it could in principle do better, but only
if `TsJson` had separate input and output types; see
[Alternatives considered §9](#alternatives-considered).)

**Non-finite floats.** JSON has no representation for `NaN` or `±Infinity`, so
serde_json serializes them as `null`, while a float in a JSON position is declared
`number`, by Neon's built-in `TsJson` and by ts-rs alike. A JSON return of
`f64::NAN` therefore arrives as `null` despite its declaration. *Decision:* declare
`number` and document the mismatch, rather than `number | null`: the `null` arises
only for values JSON can't represent, a nullable declaration would burden every
float for a rare case, and it would contradict the generator's output for the same
float inside a ts-rs type, which Neon can't change. ts-rs maps floats to `number`
without addressing this either. To return non-finite values faithfully, return a
bare `f64`, which crosses as a JavaScript number, including `NaN` and `Infinity`.
The same limit applies to arguments in reverse: a JSON float argument rejects `NaN`
(which `JSON.stringify` turns into `null`) though `number` includes it, and
TypeScript can't exclude it.

**JSON integers.** Every Rust number type is `number` in JSON, so a JSON integer
argument (`Json<u32>`, an `i64` field) is declared `number`, but serde_json rejects
a value that's fractional, negative for an unsigned type, or out of the type's range
(`Json<u8>` rejects `256`). TypeScript has no integer or range types to express
this, so such a call type-checks and throws. Bare integer arguments don't have this
gap: `i32` and `u32` accept any number and convert it (N-API's
`napi_get_value_int32` and `napi_get_value_uint32` truncate it, and make `NaN` and
`±Infinity` zero).

**Map keys.** JSON object keys are always strings. Neon's built-in `TsJson` for maps
ignores the key type and declares `Record<string, V>`. ts-rs describes a map by its
key type instead: `HashMap<u32, V>` becomes `{ [key in number]: V }`, and an enum
key becomes `{ [key in Color]?: V }`. Both are sound. A number index signature is
TypeScript's own model for an object whose keys are numeric strings (it's how arrays
are typed): `m[7]` and `m["7"]` both type-check, and only indexing with an arbitrary
`string` (say, from `Object.keys`) needs a cast, as with an array. The built-in form
is wider; matching ts-rs would need the built-in impl to know how the key type
renders, and a non-primitive key would produce invalid TypeScript, which is why it
ignores the key.

## Crate & repository layout

- **`neon-typescript`** lives in the main neon monorepo — part of neon's stable
  contract, evolving with neon.
- The **adapter crates** live in a **separate repository**, versioned
  **independently**, each tracking its upstream's major (`neon-ts-rs 12.x` for ts-rs
  12; a new major when ts-rs 13 breaks the `TS` trait). This keeps neon core from
  moving for an upstream bump, isolates upstream churn (especially specta's
  release-candidate cadence) from neon's repo and CI, and keeps ts-rs/specta out of
  neon's build graph. It matches `tauri-specta`, which is its own repo distinct from
  both specta and tauri.
- **Hard rule:** adapters version and release on their own line — never lockstepped
  to neon, regardless of repo layout.

**For this PR:** an initial `neon-ts-rs` ships *in-tree, temporarily*, so the
dogfooding PR ([dherman/tantivy#3](https://github.com/dherman/tantivy/pull/3)) can
consume it via a **git dependency** for full end-to-end validation. It is extracted
to its own repository and published before release; the git dependency then becomes
a normal versioned dependency. `neon-specta` is not part of this PR and starts in
the separate repo.

## Stability

The **Rust API** — the `TsJson`, `TsFromJs`, and `TsIntoJs` traits, `generate()`,
and the macro attributes — follows the normal semver guarantees of the crate that
defines it (as do `neon-ts-rs`'s `TsJson` derive and `TsJsonExt`, on that crate's own
version line). The metadata types in `neon::macro_internal` are
**not** part of the API and may change in any release.

**Lenient by default is a commitment.** A type with no known TypeScript type is
declared `unknown`, and that will stay the default: making missing types a compile
error by default could break builds that never opted into TypeScript (see
[Alternatives considered §11](#alternatives-considered)).

The **generated output format** — the exact text of the `.d.ts` — is **not yet
covered by semver** and may change while the feature settles. In particular, box
brand names are derived from `std::any::type_name`, whose format Rust doesn't
guarantee, and two same-named types from different modules currently share a brand.
If you commit generated declarations to source control, expect to regenerate them
across Neon upgrades until the format is declared stable.

Async exports (`#[neon::export(task)]`, `async fn`) render as `Promise<T>`; a unit
return normalizes to `Promise<void>`. A promise resolved with a promise, or any
thenable, adopts its eventual value, so when `T` mentions `Promise`, it renders as
`Promise<Awaited<T>>`, TypeScript's own type for that (a returned `Root<JsPromise>`
resolves to `unknown`, not to a promise). A class with a `then` method, declared or
`ts_skip`ped, is a thenable too, but its declared parameters (`resolve: Function`)
don't tell `Awaited` what it fulfills with, so an async result that may be an
instance of one is `Promise<unknown>`. So is an opaque `object` (`Handle<JsObject>`,
`Root<JsObject>`), which could be any thenable. Other types keep their precision,
although JavaScript lets any object be given a `then` property at runtime: that's
the structural-typing limitation TypeScript accepts for its own `Promise.resolve`.

## Follow-up work

- **Capture `JSON.stringify` and `JSON.parse` at module load** (#1161). The `Json`
  extractor caches them on first use; receiver extraction captures the wrappers'
  `valueOf` functions at load (see [Receivers](#generation-and-output)), so code
  that patches a built-in after the addon loads can't change it. `Json` could do
  the same.

- **A read-only array handle.** A `JsArray` alternative whose API doesn't let Rust
  mutate the array could be declared `readonly unknown[]` in both directions, so
  functions that keep or return the caller's array (rather than copying it with
  `Array<T>`) could accept readonly arrays.

- **Generation-time reporting of `unknown`s.** Record each position that fell back
  to `unknown` (the export, the position, and the Rust type) and report them when the
  `.d.ts` is generated, with file/line and targeted advice (e.g. "add
  `use neon_ts_rs::prelude::*;`"); a `--strict` mode would make them fatal in CI.
  This needs no breaking changes, because the metadata types are internal and the
  fallback is Neon-owned. See [Alternatives considered §11](#alternatives-considered).
- **Extract `neon-ts-rs`** to its own repository and publish it before release.
- **Resolve local-name collisions automatically.** Some collisions are artifacts of
  how the file is written, not of the user's API: a class declared as `Foo` and
  exported as `Bar` collides with an exported function `Foo`, though the runtime
  exports (`Bar` and `Foo`) are distinct. The generator could rename its internal
  declaration instead of reporting it, but class names are already written into
  other declarations as strings, so it would have to rewrite those references.

---

## Design rationale

### Why Neon doesn't own a serde-aware derive

A Neon-owned derive that understands serde attributes (`rename_all`,
`tag`/`content`/`untagged`, `flatten`, `skip`, `default`, `transparent`, generics) is
the single largest and most volatile part of this feature. Keeping it correct is an
**open-ended maintenance treadmill** that tracks the evolution of serde and Rust —
and it is tangential to Neon's mission. A mature, widely-used crate (ts-rs) already
owns that surface. By owning only minimal string traits and sourcing user-type
information from such a crate through a version-isolated adapter, Neon sheds the
treadmill while still giving users the same result with one extra derive.

### Prior art and ecosystem research

Three crates generate TypeScript from Rust:

- [**specta**](https://github.com/specta-rs/specta) — a language-agnostic type
  introspection system with an intermediate representation, integrated with the
  Tauri/rspc ecosystem. It has the ecosystem, but **no dependable release**: there
  is no stable 2.0 (the ecosystem runs on exact-pinned `2.0.0-rc.*` release
  candidates that break between RCs; adoption is fragmented across RCs), and stable
  1.x is ~3 years old and effectively legacy. Not something to put in a foundational
  crate's public API today.
- [**ts-rs**](https://github.com/Aleph-Alpha/ts-rs) — a focused, TypeScript-only
  generator. The opposite profile: **healthy and semver-normal** (~13M downloads,
  real shipping majors, a major roughly every 4–9 months, multi-contributor), so it
  can be `^`-pinned — but a *standalone generator* with essentially **no consumer
  ecosystem** to interoperate with.
- [**typeshare**](https://github.com/1Password/typeshare) — source-level parsing via
  a CLI; multi-language, but its static analysis can't resolve types through macros
  or trait impls.

So there is no external crate that offers *both* a healthy project and a valuable
ecosystem. The design accommodates this by supporting **multiple adapters**: ts-rs
as the healthy default, specta for users who want its ecosystem (with its instability
quarantined in the adapter crate), and hand-written impls for anyone using neither.

The autoref-specialization probe is an established stable-Rust idiom: `anyhow` and
`eyre` use the same technique in their macros to dispatch on whether an argument
implements `std::error::Error`.

A spike (real ts-rs 12) validated the adapter shape end-to-end (~40 lines of
adapter) and compared ts-rs's output to serde_json's actual serialization:

| Feature | serde_json runtime | ts-rs type | Verdict |
|---|---|---|---|
| `rename_all = "camelCase"` | `docId` | `docId` | match |
| `#[serde(skip)]` | field omitted | field omitted | match |
| internally-tagged enum | `{"kind":"circle",…}` | `{ "kind": "circle", … }` | match |
| `Vec<String>` | `["a"]` | `Array<string>` | match (cosmetic) |
| `u64` | `42` (JSON number) | `bigint` (default) | mismatch — configurable |
| `Option<u32>` | key present, `null` | `number \| null` | accepted (leniency via serde) |

### Alternatives considered

**1. Structured AST — string-only traits, and `generate_ast()` deferred.**
The feature could also emit a structured, TSESTree-shaped AST (for programmatic
transforms). *Decision:* the traits are string-only, and `generate_ast()` plus the
string→AST parser that would back it are **deferred**; this iteration ships the
`.d.ts` string only. *Rejected:* putting an AST method in the traits — it would drag
the AST node types and parser into `neon-typescript`, inflating the crate we most
want minimal, and bridged types are parser-sourced regardless (so built-ins being
specially native buys inconsistency, not fidelity). *Why defer at all:* the
dogfooding consumes only the string (`Symbol.for("neon:types")`) and never touches
the AST, so shipping an unused, semver-affecting API (and its parser) from day one is
a cost with no current payoff. If a concrete consumer materializes, the AST can be
added later, produced in `neon` by parsing the strings.

**2. `Option` leniency in JSON — user-expressible via serde, not adapter policy.**
serde's default `Option<T>` serializes `None` to a present `null` (`T | null`), while
deserialization leniently accepts absent/`null`/`undefined` → `None`. *Decision:* the
adapter owns no leniency policy; a user expresses an optional field with
`#[serde(skip_serializing_if = "Option::is_none", default)]`, which ts-rs renders as
`f?: T | null` — fully lenient and accurate in both directions. The built-in JSON
`Option<T>` matches this at `T | null` for consistency. *Rejected:* post-processing
every `Option` to be lenient (bakes a uniform policy that's loose for return types,
reintroduces an output-format transform in the adapter, and can't even distinguish
`Option` from other nullables once ts-rs has stringified it). *Consequence:* JSON
leniency is opt-in — the honest default for a plain `Option<T>` is `T | null`. (A
*bare* `Option<T>` is a different conversion; see §7.)

**3. Bridged output styling — accept each provider's idiom.** ts-rs renders
semantically-identical TypeScript in a different style than Neon's built-ins
(`Array<string>` vs `string[]`, quoted discriminant keys). *Decision:* do not
normalize; bridged types render in their provider's style, mixing with Neon's own
style for built-in types. *Rejected:* normalizing (fragile string-rewriting that
reintroduces the "understand and rewrite the output format" ownership we're shedding)
and adopting the provider's style wholesale (impossible — Neon's own types stay
Neon-styled). The cost is cosmetic inconsistency across a file, consistent within any
one type.

**4. Foreign JSON payloads — an adapter rung, not Neon-owned batteries or a
per-boundary wrapper.** A foreign, non-std type used directly as a JSON payload (e.g.
`Json<IndexMap<String, Field>>`) has no `TsJson` impl: the orphan rule bars both the
adapter and the user from writing one, and the bridge derive reaches only user-owned
types. Left alone it falls back — and because collection recurses only through
*typed* components, every type reachable *only* through it silently vanishes from the
output, turning graceful degradation into a downstream `tsc` break located far from
its cause. *Decision:* close it with the adapter-provided `TsJsonExt` rung (see
[Graceful fallback](#graceful-fallback-unknown)), which resolves any `T: ts_rs::TS`
through the generator at the user's own version. *Rejected — feature-gated built-in
impls in `neon-typescript`* (`typescript-indexmap`, `typescript-chrono`, …): the
trait's crate is the only orphan-legal home for such a generic impl, but putting it
there re-couples the foreign crate's *version* to `neon-typescript`'s declared range
and silently fails to apply across a semver-major bump (the impl is then for a
different type) — exactly the per-crate maintenance surface the adapter design sheds,
reintroduced one crate at a time. *Rejected — an explicit per-boundary wrapper* (a
generic `TsRs<T>` the user wraps around foreign types in each signature): always
correct and version-safe, but it leaks into every affected signature (plus body
wrap/unwrap), forces the user to track which types need wrapping, and recurs with
every new foreign boundary. A hand-written `impl TsJson` on a local newtype remains
the last-resort escape for types the generator can't describe at all.

**5. Bringing the rung into scope — a per-module prelude import.** For the
rung to dispatch, its trait must be in lexical scope at each export site (autoref
specialization resolves on an unqualified call, which only sees imported traits), and
it must be defined in the adapter (orphan-legality). Rust scope is per-module, so the
cost is one import per exporting module. *Decision:* the adapter offers a prelude,
`use neon_ts_rs::prelude::*;`, which re-exports the rung trait anonymously
(`pub use crate::TsJsonExt as _;`) along with the derives a user needs (ts-rs's `TS`
and the `TsJson` bridge). It's the pattern Rust users know from `std::io::prelude`,
an import whose point is to make things work rather than to name them, so it needs
no explanatory comment at the use site. The trait can still be imported on its own,
`use neon_ts_rs::TsJsonExt as _;` (the same `use … as _` idiom Neon's macros emit
internally); dogfooding showed that line needed a comment to explain, since its
name describes the mechanism rather than the effect. *Rejected — a
Cargo feature that auto-wires the rung* (`neon = { features = ["ts-rs"] }`, macro
emits the import for you): zero source overhead, but it forces `neon` to take an
optional dependency on a *specific* adapter, inverting the dependency arrow the crate
split establishes and — decisively — not scaling to third-party adapters `neon` ships
no knowledge of. (Proc-macros also can't carry a crate-level "which adapter" choice
across invocations, so a configure-once-in-code form isn't available.) *Rejected — a
per-item attribute* (`#[neon_ts_rs::export]` or an extra marker per export):
per-boundary overhead, no better than the wrapper it replaces. *Rejected —
overloading one name* so a single `use neon_ts_rs::TsJson;` pulls in both the bridge
derive (macro namespace) and the rung trait (type namespace), à la
`use serde::Serialize;`: maximally terse, but the rung trait would be a *different*
trait from the contract trait `neon_typescript::TsJson`, so a bound naming it would
silently mean the wrong thing — serde's overload works because its trait and derive
are two faces of one concept; ours would be two concepts sharing a name. `TsJsonExt`
reads as "this adapter extends `TsJson` coverage to additional types."

Dogfooding also showed why the macro looks through `Option<Json<T>>` (see
[Which conversion runs at a position](#which-conversion-runs-at-a-position)): with
the rung reaching only a top-level `Json<T>`, the bridge derive was needed exactly
for types used in `Option<Json<T>>`. That rule is too subtle to learn, so the
dogfood derived `TsJson` on all 11 of its types, where 3 were needed. With the
look-through, the prelude alone covers every type in it.

**6. Collapsing `neon-typescript` into `neon`.** Considered dropping the standalone
contract crate and defining `TsJson` in `neon` directly. *Rejected:* it relieves no
orphan-rule constraint (a foreign-type impl must live in the trait's crate either way,
and the adapter rung still needs a shared probe to hang on — which is exactly why
`TsJsonProbe` lives in `neon-typescript`), and it *worsens* versioning — adapters
would pin a `neon` version instead of a tiny, semver-stable contract crate, recoupling
adapter releases to neon's. The split is what lets an adapter depend only on the
stable trait plus its upstream.

**7. One trait for both conversions — rejected in favor of one trait per
conversion.** An earlier version had a single `TypeScript` trait giving each Rust type
one TypeScript type, and the macro consulted it at every position. But Neon's two
conversions disagree: the built-in `Option` and `Vec` impls described the JSON shape,
so a bare `Option<u32>` return was declared `number | null` while the runtime returns
`undefined` (code that checks `x !== null` compiles and then crashes), and a bare
`Vec<f64>` was declared `number[]` when the runtime wants a `Float64Array`. Meanwhile
the smart-pointer impls described the bare shape, so the same types inside `Json<T>`
were declared opaque boxes. *Decision:* one trait per conversion, chosen by position
(see [Which conversion runs at a position](#which-conversion-runs-at-a-position)).
This changes no runtime behavior; it makes each declaration describe the conversion
that actually runs. *Rejected — one trait with separate argument/return methods:*
blocked by the orphan rule, since the bare shape of `Vec<T>` depends on `T: Binary`,
which `neon-typescript` can't name, while `neon` can't implement `neon-typescript`'s
trait for `Vec`; it would also put Neon-specific conversion knowledge into the trait
adapters implement. *Rejected — keep one trait but only trust it at bare positions
for a whitelist of types whose two shapes agree:* cheap and safe, but bare `Vec` and
`Option` become `unknown`, and it does nothing for the JSON side.

**8. Naming — `TsJson`, `TsFromJs`, `TsIntoJs`.** Each trait is named after the Neon
conversion it describes (`Json<T>`, `TryFromJs`, `TryIntoJs`), so a reader who knows
Neon's conversions can guess what each covers. *Rejected — keeping the name
`TypeScript`:* it suggests one TypeScript type per Rust type, which is the exact
misconception behind §7. *Rejected — `TsSerde`:* the shape is specifically
serde_json's (e.g. `u64` → `number`, map keys become strings), not serde's
format-neutral data model. *Rejected — spelled-out (`TypeScriptJson`, …) or
`…Shape` names:* longer, or not obviously about TypeScript.

**9. Not splitting `TsJson` by direction.** serde can accept more than it emits
(`#[serde(default)]`, aliases, missing `Option` fields), so in principle a JSON
argument and a JSON return have different types. *Decision:* one JSON shape. Those
differences come from the user's serde attributes, which only the generator sees, and
the generators produce a single type; splitting the trait would just make adapters
fill two methods with the same string. Using the serialized shape for an input is the
safe direction (it may reject some valid input, but never accepts invalid input). If a
generator ever offers distinct input and output types, an input method defaulting to
the output one could be added without breaking anyone. (One input difference is
handled anyway, because it doesn't depend on user attributes: an `Option` JSON
argument also accepts `undefined`; see
[Which conversion runs at a position](#which-conversion-runs-at-a-position).)
Neon's `Json` extractor adds one more input difference of its own: it converts the
argument with `JSON.stringify` before deserializing, so any value with the same JSON
as a declared one is accepted. A `Date` is accepted for a string (via `toJSON`), a
typed array, `ArrayBuffer`, `Error`, or `Promise` for a map (each becomes an
object), and a function or symbol for an `Option` or `()` (each becomes
`undefined`). Declaring all of that isn't practical, and it's the narrower, safe
direction.

**10. Fallback type — `unknown`, not `any`.** *Decision:* a type with no known
TypeScript type is declared `unknown`. An `unknown` return must be narrowed before
use, while `any` silently disables type checking for everything it flows into. (For
arguments the two accept the same values, which is part of why strictness, §11,
remains interesting.)

**11. Strictness — lenient by default; reporting at generation time, later.** Even
with `unknown`, a missing type is silent: a forgotten `TsJsonExt` import goes
unnoticed, types reachable only through a fallback vanish from the output, and an
`unknown` argument accepts anything. *Rejected — a per-item `ts_strict` attribute:*
an earlier version had one; it had gaps (syntactic fallbacks bypassed it) and asks for
the same per-site vigilance that causes the problem. *Rejected — strict by default at
compile time,* with leniency opted into per module by a `use` (an import can only add
method-resolution candidates, so it can opt into leniency but never into strictness,
which is why the default would have to flip): Cargo unifies features across a build,
so if one crate enables `neon/typescript`, another crate built alongside it would
start emitting metadata and fail to compile without ever having asked for TypeScript —
and its authors couldn't fix it without writing newtypes. The errors would also be
hard to read (an E0599 in macro-generated code that
`#[diagnostic::on_unimplemented]` can't improve). *Decision:* lenient by default,
permanently, and a follow-up that reports `unknown`s **at generation time** with
messages Neon controls (see [Follow-up work](#follow-up-work)), where whoever
generates the `.d.ts` decides whether they're fatal.

**12. No TypeScript-only renaming.** An earlier version had a `ts_name` attribute
that renamed a function, class, method, or property in the declarations only. Every
use of it declared a name that doesn't exist at runtime and hid the one that does:
`ts_name = "publicName"` on a method made `obj.publicName()` type-check and throw,
and `obj.realName()` a type error. That breaks the guiding principle that
declarations describe what happens at runtime. *Decision:* there is no
declaration-only rename. To change a name, change the runtime name, with
`name = "..."` on the export or method or `class(name = "...")` on a class, and the
declarations follow it. To rename a JSON data type, rename it in its generator (for
ts-rs, `#[ts(rename = "...")]`), which also changes nothing at runtime, since a data
type's name never appears there.

## Implementation plan

1. The contract crate (`neon-typescript`: `TsJson`, its built-ins, and the JSON
   probe) and the in-tree ts-rs adapter (`neon-ts-rs`: the `TsJson` bridge derive,
   collection helpers, and `TsJsonExt`).
2. Neon's bare shapes (`TsFromJs` / `TsIntoJs` next to each conversion, box brands,
   the bare probes), `generate()`, and auto-attach.
3. The export and class macros: per-position trait selection, `Result` peeling,
   `unknown` fallbacks, and the escape-hatch attributes; metadata types internal to
   `neon::macro_internal`.
4. End-to-end tests, including a `tsc --noEmit --strict` check over the full generated
   output and runtime round-trips confirming each declaration matches the runtime.
5. Validate against the dogfooding PR
   ([dherman/tantivy#3](https://github.com/dherman/tantivy/pull/3)).
6. Before release, extract `neon-ts-rs` to its own repository and publish it; the
   dogfooding git dependency becomes a normal versioned dependency.
