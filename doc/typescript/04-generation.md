# 4 · Implementation

[Overview](00-typescript.md) · [JSON data types](02-json.md) · [Conversion reference](05-conversion-reference.md)

## Summary

The export macro generates Rust code to describe a signature. The Rust
compiler resolves the types and selects the implementations that supply
the description. A build script can later request the text of the entire
declaration file by reading `addon[Symbol.for("neon:types")]`.

Each stage has access to information that the preceding stage lacks.
The interesting implementation problem is deciding how much work to
leave for the next stage.

## Running example

We'll add one function to the [`SearchHit` example](02-json.md).
Suppose that several operations in the search engine can either return
some JSON data or throw a string. The addon author gives that pattern a
name, `Lookup<T>`. For simplicity `lookup` below always succeeds and
returns a hit with no score.

```rust
use neon::types::extract::Json;
use neon_ts_rs::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
struct SearchHit {
    doc_id: u32,
    score: Option<f64>,
}

type Lookup<T> = Result<Json<T>, String>;

#[neon::export]
fn lookup(id: u32) -> Lookup<SearchHit> {
    Ok(Json(SearchHit { doc_id: id, score: None }))
}
```

The derives on `SearchHit` have access to the struct definition. The
export macro on `lookup` has access to the function signature. Neither
needs to find the other in the source tree. Together they give us the
following lines, with formatting simplified.

```typescript
export type SearchHit = { docId: number; score: number | null };
export declare function lookup(id: number): SearchHit;
```

The export macro sees `Lookup<SearchHit>`. Only the Rust compiler knows that
this is an alias for `Result<Json<SearchHit>, String>`. That information
is essential. The `Result` determines whether the call throws, and the
`Json` determines how the successful value is converted. Rust resolves
the method calls that describe those conversions without invoking
`lookup` or constructing a `SearchHit`.

## What is known at each stage?

| Stage | What happens to `lookup` | Implementation |
|---|---|---|
| Expansion of `TS` | The derive generates an implementation of `TS` for `SearchHit` from its fields and attributes. | `ts-rs` |
| Expansion of `#[neon::export]` | The macro records the exported name, parameter names and code to describe each type. | `crates/neon-macros/src/ts.rs`, `export/` and `class/` |
| Type checking | Rust selects the module's JSON provider, resolves `Lookup<SearchHit>` and finds the methods that describe the hit. | `crates/neon/src/typescript/dispatch.rs` and `bare.rs` |
| Linking | The description of `lookup` joins the descriptions from other modules. | `TYPE_METADATA` in `crates/neon/src/macro_internal/mod.rs` |
| Module initialization | Neon installs the getter that makes generation available to JavaScript. | `crates/neon/src/context/internal.rs` |
| Generation | Neon calls the description code, collects `SearchHit`, checks names across the module and renders the file. | `crates/neon/src/typescript.rs` |

## How Neon gets a type description from ts-rs

Consider two uses of the same hit. In `lookup` the successful result is
`Json<SearchHit>`. In [`display`](02-json.md#a-hit-or-a-message), the
argument is `Either<Json<SearchHit>, String>`. The code in Neon that
describes `Either<L, R>` needs descriptions of both `L` and `R`. It has
no dependency on ts-rs and can't see the imports in `display`'s module.
How can it get the same definition of `SearchHit` as `lookup`?

The export passes its choice of **JSON provider** to the code that
describes the conversion. A provider is a Rust type `P`. The bound
`P: JsonProvider<T>` means that `P` can supply a TypeScript expression
and supporting declarations for the JSON representation of `T`.

| Provider | Where it's defined | Which types it can describe |
|---|---|---|
| `Builtin` | `neon-typescript` | Types implementing `TsJson`, including Neon's built-in descriptions and hand-written implementations |
| `TsRs` | `neon-ts-rs` | Types implementing `ts_rs::TS + 'static` |

The adapter implements `JsonProvider<T>` for `TsRs` once, for every
`T: TS + 'static + ?Sized`. Rust permits this blanket implementation
because the adapter owns `TsRs`. It works even when the addon owns
neither `T` nor its `TS` implementation.

For `SearchHit`, the `TS` implementation comes from the derive.
ts-rs interprets the serde attributes and options such as
`#[ts(rename = "Hit")]` or `#[ts(optional)]`. For a generic type, the
adapter follows the actual bounds on its `TS` implementation, including
custom bounds such as `#[ts(bound = "T: TS + Clone")]`.

## What the export macro records

The macro generates one static entry for `lookup`. This is the metadata
for the function, meaning the information the declaration generator needs to
describe it. Here is a schematic version.

```rust
#[linkme::distributed_slice(TYPE_METADATA)]
static META_LOOKUP: ExportMeta = ExportMeta::Function(FunctionMeta {
    name: "lookup",
    this: None,
    params: &[ParamMeta {
        name: "id",
        ts_type: describe_id,
        ts_collect: collect_id,
    }],
    ret_type: describe_lookup_result,
    ret_collect: collect_lookup_result,
    is_async: false,
});
```

The macro knows that `lookup` has no receiver, has one
parameter named `id` and is synchronous. For the parts it can't resolve,
it stores function pointers. The names `describe_lookup_result` and
`collect_lookup_result` stand for two non-capturing closures that the
macro generates. One produces the text `SearchHit` to put after the colon in
the return position. The other adds the definition of `SearchHit` to the set
of declarations.

The same representation accommodates receivers separately from positional
parameters. Class entries record the local and exported names, constructor
visibility, methods and static properties. The macro records the presence
of a runtime `then` method *before* omitting methods hidden by `ts_skip`.
Otherwise hiding a method from the declaration could change how the
generator models [promise fulfillment](05-conversion-reference.md#promise-fulfillment).

The `linkme::distributed_slice` attribute lets many modules contribute
entries to a single static slice. Neon already uses that mechanism for
the `EXPORTS` registry. The parallel `TYPE_METADATA` slice lets generation
see all the declarations without requiring a central list of exports.

## How Rust finds the success type

There is a useful constraint on the code the macro can generate.
`Lookup<SearchHit>` is known to be a complete, valid Rust type. We can
put that entire type into a new piece of Rust code and rely on the
compiler to resolve it. We can't make the same assumption about an
individual argument between the angle brackets. An argument written as
`SIZE`, for instance, might be a constant.

The generated code therefore starts with the *whole type*.
`Shape<T>` is a zero-sized Rust value that carries `T` in its type.
It lets the macro ask a question about `T` without constructing a `T`.
The answer to each question is another value whose type determines which
methods are available at the next step. The implementation calls this
sequence a **dispatch chain**.

Here is the part of `describe_lookup_result` that finds the type
expression, with intermediate values named for clarity. The macro uses
full paths for `ProviderProbe` and `Shape`. Its `dispatch_prelude` import
supplies Neon's fallback methods. The addon's `neon_ts_rs::prelude::*`
import is also in scope.

```rust
use neon::macro_internal::{dispatch_prelude::*, ProviderProbe, Shape};

let provider = (&ProviderProbe).neon_ts_provider();
let result = Shape::<Lookup<SearchHit>>::new();
let success = (&result).neon_ts_peel_result();
let (probe, suffix) = (&success).neon_ts_bare_return(provider);
let expression = (&probe).neon_ts_type_of();
```

| Step | Inferred value or type |
|---|---|
| Select the module's JSON provider | `PhantomData<TsRs>` |
| Start with the whole return type | `Shape<Result<Json<SearchHit>, String>>` |
| Select the success type | `Shape<Json<SearchHit>>` |
| Prepare to describe a bare result | `TsIntoJsProbe<Json<SearchHit>, TsRs>` and an empty suffix |
| Ask for the type expression | `SearchHit` |

The **probe** carries the type to describe and the provider to use.
Here Rust finds an implementation of `TsIntoJs<TsRs>` for
`Json<SearchHit>` because `TsRs` implements `JsonProvider<SearchHit>`.
That implementation asks ts-rs for the name of the hit.

The closure appends the `suffix` to the expression if needed. For
example, an optional JSON argument adds ` | null | undefined` to
the inner type. The collection closure repeats the chain and ends with
`(&probe).neon_ts_collect_of(decls)`. Both closures must select the same
provider or a name in the signature could lack its definition.

### How one method call chooses between two answers

Consider just `(&result).neon_ts_peel_result()`. Its job is to select
the success type when the return is a `Result` and leave every other type
alone. We want a single generated expression that works for either case.

- For `Shape<Result<T, E>>`, a method defined directly on the type takes
  `&self` and returns `Shape<T>`. In the example Rust can call that
  method on `&Shape<Lookup<SearchHit>>` because it knows what the alias means.
- For `Shape<f64>` the direct method doesn't exist. A fallback trait
  implemented for `&Shape<Whole>` has a method of the same name. It too
  takes `&self`, so its receiver is `&&Shape<Whole>`. Rust can reach it
  by borrowing the original reference once more. It returns
  `Shape<Whole>` unchanged.

Rust tries the first receiver before the extra borrow. This technique
is known as **autoref specialization** and works on stable Rust. The
`anyhow` and `eyre` macros use it to ask whether a value implements
`std::error::Error`.

The [dispatch module](#maintainer-checklist-for-a-new-conversion) calls the ordered candidates for a single
method a **ladder**. That order solves one question. The chain above
combines the results of several such questions.

### How the export selects a provider

The provider lookup uses the same technique. Rust resolves
`(&ProviderProbe).neon_ts_provider()` in the module that defines the
export. Both candidates are trait methods.

| Priority | Trait | Receiver | Result |
|---|---|---|---|
| 1 | `UseTsRs` from `neon-ts-rs` | `&ProviderProbe` | `PhantomData<TsRs>` |
| 2 | `BuiltinProvider` from `neon-typescript` | `&&ProviderProbe` | `PhantomData<Builtin>` |

The adapter prelude imports `UseTsRs` anonymously. Without it or an
equivalent import, Rust takes the extra borrow and selects `Builtin`.
Two adapters in scope at the first priority make the method call
ambiguous. This is a compile error when declaration generation is enabled.

The result carries the choice as a type parameter. Both providers are
empty enums. No provider instance is constructed.

### Which steps does the macro emit?

Each position has a short sequence of steps on `Shape`. Only the last
step takes the provider and returns a probe and suffix. The table omits
the common `neon_ts_` prefix.

| Position | Steps |
|---|---|
| Bare argument | `bare_param(provider)` |
| Bare return or bare class property | `peel_result → bare_return(provider)` |
| JSON argument | `json_param(provider)` |
| JSON function or method return | `peel_result → json_return(provider)` |
| JSON class property | `json_return(provider)` |
| Exported constant or static | `peel_lazy_lock`, then the corresponding class-property sequence |

A returned `Result` determines whether the call succeeded. A JSON
property containing a `Result` serializes it as data, so that row keeps
both variants.

A bare argument usually goes straight to the bare argument probe.
There is one exception. A `Json<Option<R>>` argument accepts `undefined`
as well as the serialized values of `Option<R>`. The `bare_param` step
returns a JSON probe for `R` and the suffix ` | null | undefined`.
The `json_param` step does the same for `Option<R>` in a JSON export.

Why doesn't `bare_param` also have a special method for `Json<T>`?
Both methods would apply to `Json<Option<u32>>`. Rust disallows
overlapping inherent methods. The ordinary bare conversions already
handle `Json<T>` and `Option<Json<T>>`. A future pair of overlapping
cases would need separate steps, each examining one layer of the type.

## How the provider reaches a nested JSON value

The internal traits for bare conversions take the provider `P` as a
type parameter. The methods below describe the values accepted and produced
by a type `T`. They correspond to Neon's `TryFromJs` and `TryIntoJs`
conversions. The third row describes the JSON that serde writes.

| Question | Bound | Type expression | Supporting declarations |
|---|---|---|---|
| What does a bare argument accept? | `T: TsFromJs<P>` | `ts_from_js()` | `ts_from_js_collect` |
| What does a bare result produce? | `T: TsIntoJs<P>` | `ts_into_js()` | `ts_into_js_collect` |
| How does `T` appear in JSON? | `P: JsonProvider<T>` | `ts_json()` | `ts_json_collect` |

Consider `display` again. Its argument is
`Either<Json<SearchHit>, String>`. These are the relevant bounds,
with method bodies omitted.

```rust
impl<P, L: TsFromJs<P>, R: TsFromJs<P>> TsFromJs<P> for Either<L, R> { /* … */ }
impl<P: JsonProvider<T>, T> TsFromJs<P> for Json<T> { /* … */ }
impl<P> TsFromJs<P> for String { /* … */ }
```

1. `Either` passes the same `P` to both alternatives and joins their
   expressions with ` | `. It also collects declarations from both.
2. On the left, `Json<SearchHit>` asks `P` to describe `SearchHit`.
   For `P = TsRs` this gives the name and definition of `SearchHit`.
3. On the right, `String` accepts `string` for any `P`.

The result is `SearchHit | string`. The same reasoning works with
another `Either` inside the first. Only `Json` needs to ask the provider
about a payload. On the return path, both `Json<T>` and `&Json<T>` use
`P` to describe `T`. Primitive types and generated class implementations
work for any `P`.

### What if the selected provider can't describe the type?

For each probe, Rust first tries an inherent method, then a trait method
on the same receiver, then a fallback requiring one more borrow.

| Probe | Inherent method | Trait method | Extra borrow |
|---|---|---|---|
| `TsJsonProbe<T, P>` | `P: JsonProvider<T>` | `BuiltinJson` if `T: TsJson` | `unknown` |
| `TsFromJsProbe<T, P>` | `T: TsFromJs<P>` | `TsFromJsBuiltin` if `T: TsFromJs<Builtin>` | `unknown` |
| `TsIntoJsProbe<T, P>` | `T: TsIntoJs<P>` | `TsIntoJsBuiltin` if `T: TsIntoJs<Builtin>` | `unknown` |

This ordering keeps a type describable when the addon imports an
adapter that lacks support for it. The retry applies to the *whole type
in the probe*. For `display` that means trying both sides of `Either`
with `TsRs`, then both with `Builtin`. There is no independent choice
of provider inside each alternative. If neither attempt works, the
parameter is `unknown` and contributes no declarations.

Every method in these lookups has a `neon_ts_` prefix. An unrelated
blanket implementation in scope at the export could otherwise supply
arbitrary text at the last step or make the next step fail to compile.

### Trait definitions

These are the essential parts of the provider and bare traits.

```rust
pub trait JsonProvider<T: ?Sized> {
    fn ts_json() -> Cow<'static, str>;
    fn ts_json_collect(_: &mut BTreeMap<String, String>) {}
}

pub trait TsFromJs<P = Builtin>: Sealed {
    fn ts_from_js() -> Cow<'static, str>;
    fn ts_from_js_collect(_: &mut BTreeMap<String, String>) {}
}

pub trait TsIntoJs<P = Builtin>: Sealed {
    fn ts_into_js() -> Cow<'static, str>;
    fn ts_into_js_collect(_: &mut BTreeMap<String, String>) {}
}
```

`Cow` allows a borrowed literal for a primitive and an owned string for
a composite. The methods distinguish the conversions without requiring
a TypeScript syntax tree.

The default for `P` lets Neon's tests describe a conversion as it
would appear in an export without an adapter. For example,
`<Json<Option<f64>> as TsIntoJs>::ts_into_js()` uses `Builtin` and
returns `"number | null"`. The export macros pass the selected
provider explicitly when constructing the probes.

The two bare traits are sealed and live in the crate-private
`neon::typescript::bare` module. Neon supplies their implementations,
including the ones its class macro generates in the addon's crate.
Those implementations name the traits through hidden re-exports in
`neon::macro_internal`. [Decision 20](06-decisions.md#20-keep-the-bare-traits-internal)
explains why these traits are internal.

`Builtin` delegates to `TsJson`. Other crates can implement that trait
for their own types, as in the [manual example](05-conversion-reference.md#a-manual-implementation).
[Decisions 6–9](06-decisions.md#6-keep-the-shared-contract-independent)
explain why these traits live in different crates.

## Collecting the complete set of declarations

A function can refer to a named type in its receiver, a parameter or its
result. Classes and globals can introduce additional references. Each
description contributes what it needs to a shared
`BTreeMap<String, String>` keyed by declaration name.
`neon_typescript::insert_decl` keeps identical text once. If different
text arrives under the same name it preserves the first declaration and
records the conflict for reporting.

The default `TsJson::ts_json_collect` collects the optional declaration
returned by `ts_json_decl`.
A composite type has to follow the references inside that declaration.
For example, a map can mention a named type only through one of its
generic arguments. Losing that reference would leave the map in the file
but omit the definition of its value type.

The ts-rs adapter uses the configured ts-rs name for an expression and
a `TypeVisitor` to collect the declarations. It visits both dependencies
and generic arguments, including those of inline containers that supply
no declaration of their own.

A recursive type such as `Tree { children: Vec<Tree> }` would otherwise
lead the visitor back to its starting point indefinitely. The visitor
tracks the Rust `TypeId` of every visited type, including containers.
This also lets it follow different instantiations of one generic type
separately. The adapter configures large integers as `number` and leaves
field optionality and formatting to ts-rs.

## Generating the file

The Rust entry point is
`neon::typescript::generate() -> Result<String, GenerateError>`.
It walks the registry, evaluates each pair of description functions
and checks [local and exported names](03-objects-and-names.md#two-declarations-claim-one-name)
across the module. Only at this point can Neon tell whether every use
of `SearchHit` agrees on its definition.

The declaration generator sorts the output so that link order doesn't
affect the file. It adds the private brand symbol if a class or box
requires one. A file that uses `Buffer` or `NodeJS` gets a
`/// <reference types="node" />` directive. Such a file requires
compatible Node declarations (`@types/node`).

Two rendering decisions depend on the rest of the file or the surrounding
signature. Neon shortens a qualified reference to a global type only if
no local type shadows it. And when determining which parameters are
optional or how a promise will be fulfilled, it examines the outermost
union members of the type expression. A union nested inside brackets,
a string, a function return or a conditional type is outside that check.

### The JavaScript entry point

During initialization Neon installs a configurable, non-enumerable getter
on the native exports object. The key is `Symbol.for("neon:types")`.
Neon attempts this before running user code, including a custom
`#[neon::main]`. If a replaced global prevents installation, module
loading still proceeds.

The following operations have different effects.

| Operation | Effect on declaration generation |
|---|---|
| `require("./index.node")` | Installs the getter when the module is initialized. |
| `addon.lookup` or `addon.lookup(7)` | Neither reads the getter. |
| `{ ...addon }` or `Object.assign({}, addon)` | Skips the non-enumerable property. |
| First read of `addon[Symbol.for("neon:types")]` | Invokes `generate()` and caches its result. |
| Subsequent reads of the symbol property | Return the cached text or throw the cached collision report. |

The cache is a process-wide `OnceLock` shared by instances of the addon,
including workers. A panic in generation surfaces as an exception on
the read and leaves the cache uninitialized. These caching rules apply
to the JavaScript getter. Rust code can also call `generate()` directly.

## Constraints on the macro implementation

### Which parts of the spelling still matter?

Rust resolves the meaning of a type, but the macro still has to emit
a valid reference to it. In particular, a lifetime in a function
signature may be out of scope in a generated static. The macro replaces
free lifetimes with `'static` for the metadata. This leaves the lifetimes
in the runtime conversion unchanged.

Lifetimes introduced by a higher-ranked binder such as `for<'a>` belong
to the type itself and must survive. Elided and `'_` lifetimes in
function-pointer signatures and `Fn(...)` bounds can be implicitly
higher-ranked too. Rewriting `fn(&str) -> &str` as
`fn(&'static str) -> &'static str` could change the `TypeId` that
identifies a [boxed payload](03-objects-and-names.md#how-boxes-use-the-same-symbol).

The macro replaces class `Self` with the concrete class. For a bare
reference argument it can name the referent directly because that is
already a complete type. It looks through invisible outer groups around
`macro_rules!` type fragments when inspecting syntax and preserves
groups inside the type that affect parsing. If the metadata can't name
a type, as with `impl Trait`, the generated description is `unknown`.

### How the macro and runtime stay compatible

The `ExportMeta` types are internal to Neon even though macro expansions
in an addon must be able to name them. The expansions construct struct literals, so
`#[non_exhaustive]` would prevent them from working. Instead `neon` pins an
exact `neon-macros` version. The two can evolve together, for example to add
source locations, without making metadata a public compatibility promise.

### Why there are two feature checks

`typescript` is off by default. Enabling it brings in `neon-typescript`,
Neon's direct `unicode-ident` dependency, `neon::typescript`, and
`neon-macros/typescript`. JSON conversion separately needs `serde`.
The macros already use `unicode-ident` for JS identifiers independently of
generation. `proc-macro2` also depends on it.

1. The proc-macro checks `cfg!(feature = "typescript")` when the macro
   crate is built. Normally it emits nothing for TypeScript when off.
2. A build dependency can enable that feature on the shared *host*
   proc-macro while the *target* copy of Neon lacks its probes. The
   expansion therefore wraps the items in
   `neon::macro_internal::typescript_metadata!`. The consuming copy of
   Neon keeps or discards the tokens according to its own build.

With generation disabled there are no contributed metadata statics. The
fixture in `test/mixed-features` has a separate workspace so workspace
feature unification won't hide the case. Addons don't need to define a Cargo feature
of their own named `typescript`.

## Maintainer checklist for a new conversion

1. For the runtime conversion, record what it accepts and what it produces.
   Does a handle preserve more values than a fresh return?
2. Add the corresponding expression and collection behavior. For a new
   dispatch step, give every type a valid path, prefix the method, re-export
   its fallback through the prelude, and update both generated closures.
   Test the ordinary spelling, an alias and a same-named unrelated type.
3. Add fixtures in `test/napi/src/js/conformance.rs`. In
   `test/napi/lib/conformance.js`, each sample pairs a JS value factory with
   a TypeScript expression. The suite compares runtime acceptance with
   type-checking, checks returned samples for assignability, and checks
   handles and roots in both directions. The suite fails on every difference outside its
   table of documented exceptions. Give a reason for each exception.
4. Check the generated file as a consumer with `tsc --noEmit --strict`.
   Use `test/napi/lib/typescript.js` for nominal types, calling conventions,
   promise fulfillment, naming and whole-file interactions. Keep the UI
   compile tests, feature matrix and mixed-feature fixture passing.

To inspect the implementation in rustdoc, include private items.

```sh
cargo doc -p neon --features typescript,serde --document-private-items --open
```

Under `neon::typescript`, `bare` lists the implementations for each
conversion. It also defines `TsValue` for JavaScript values and
`TsTypedArrayElem` for typed array elements. The `dispatch` module
walks through method resolution and explains how to add a step.
Both modules are crate-private. Only the items needed by downstream
macro expansions are re-exported through `neon::macro_internal`.

For the public view, `cargo +nightly neon-doc` includes the `typescript` feature
and omits both private modules.

[Next · Conversion reference →](05-conversion-reference.md)
