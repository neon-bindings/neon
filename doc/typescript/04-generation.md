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

#[derive(Serialize, Deserialize, TS, TsDeclare)]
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
| Expansion of `TS` and `TsDeclare` | ts-rs describes `SearchHit` and the adapter makes the description available to Neon. | `ts-rs`, `neon-ts-rs-macros` and `neon-ts-rs` |
| Expansion of `#[neon::export]` | The macro records the exported name, parameter names and code to describe each type. | `crates/neon-macros/src/ts.rs`, `export/` and `class/` |
| Type checking | Rust sees through `Lookup<SearchHit>` and resolves the methods that can describe `SearchHit`. | `crates/neon/src/typescript/dispatch.rs` |
| Linking | The description of `lookup` joins the descriptions from other modules. | `TYPE_METADATA` in `crates/neon/src/macro_internal/mod.rs` |
| Module initialization | Neon installs the getter that makes generation available to JavaScript. | `crates/neon/src/context/internal.rs` |
| Generation | Neon calls the description code, collects `SearchHit`, checks names across the module and renders the file. | `crates/neon/src/typescript.rs` |

## What the two derives generate

Neon can ask for the TypeScript description of a hit in two places.
For `lookup`, the generated code can name `SearchHit` directly. For
[`display`](02-json.md#a-hit-or-a-message), the code that describes
`Either<L, R>` has to describe its left alternative for any supported
`L`. That code lives in Neon. It can't depend on ts-rs or see imports
in the module that defines `display`.

The adapter connects two traits.

- `ts_rs::TS` describes a Rust type in TypeScript. Its derive reads
  fields, serde attributes and ts-rs options.
- `neon_typescript::TsJson` describes the JSON representation of a Rust
  type for Neon. It gives Neon's generic conversions a way to obtain
  that description independently of the library that produced it.

Deriving `TS` gives `SearchHit` the first implementation. Options such
as `#[ts(rename = "Hit")]` on a type and `#[ts(optional)]` on a field
are interpreted by ts-rs.

### The bridge derive

The **bridge derive**, `neon_ts_rs::TsDeclare`, implements `TsJson`
by delegating to the type's `TS` implementation. The two names reflect
two ways of looking at the same code. An addon author uses `TsDeclare`
to contribute a type to Neon's declaration file. A maintainer working
on the `Json<T>` conversion looks for `T: TsJson`, just as a maintainer
working on bare arguments looks for `TsFromJs`.
[Decision 8](06-decisions.md#8-name-the-traits-after-those-conversions)
explains the naming convention.

Why generate this code for each type? The adapter owns neither
`neon_typescript::TsJson` nor the arbitrary `T` in a blanket
`impl<T: ts_rs::TS> TsJson for T`. Rust's orphan rules forbid that
implementation. The crate that defines `SearchHit` can implement the
trait for it. Here is the code the bridge generates there.

```rust
impl ::neon_ts_rs::__private::TsJson for SearchHit
where
    Self: ::ts_rs::TS + 'static,
{
    fn ts_json() -> ::std::borrow::Cow<'static, str> {
        ::neon_ts_rs::ts_json::<Self>()
    }

    fn ts_json_collect(decls: &mut ::std::collections::BTreeMap<String, String>) {
        ::neon_ts_rs::ts_json_collect::<Self>(decls);
    }
}
```

The derive places the bound on `Self` as a whole. It inherits both stronger
bounds such as `#[ts(bound = "T: TS + Clone")]` and weaker ones allowed by
the actual `TS` implementation. The derive inspects no fields or serde
attributes. Fully qualified paths and the hidden trait re-export mean
consumers need no direct dependency on `neon-typescript`.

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

Here is the part of `describe_lookup_result` that selects the expression.
The prelude in this snippet brings Neon's own fallback methods into scope.
The import of `neon_ts_rs::prelude::*` in the `lookup` module is
still in scope too.

```rust
use neon::macro_internal::{dispatch_prelude::*, Shape};

let result = Shape::<Lookup<SearchHit>>::new();
let success = (&result).neon_ts_peel_result();
let stage = (&success).neon_ts_bare();
let (probe, suffix) = (&stage).neon_ts_finish_return();
let expression = (&probe).neon_ts_type_of();
```

| After | Inferred value or type |
|---|---|
| Start | `Shape<Result<Json<SearchHit>, String>>` |
| Select the success type | `Shape<Json<SearchHit>>` |
| Identify the outer conversion | `JsonStage<SearchHit>` |
| Finish the return position | `TsJsonProbe<SearchHit>` and the empty suffix |
| Ask the probe | The expression `SearchHit`, via its generated `TsJson` implementation |

The value called `probe` represents the last question in the chain.
Now that Rust has established which type crosses the boundary, is there
a provider for it? The `suffix` is extra text needed by the surrounding
conversion. It's empty here. For an optional JSON argument it can add
` | null | undefined` without changing the description of the inner type.

The collection closure repeats the chain and ends with
`(&probe).neon_ts_collect_of(decls)`. The two closures must select the
same provider. Otherwise a name in the signature could be missing from
the file or have the wrong definition.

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

### Why the order of questions matters

One step can recognize an outer wrapper without knowing yet how the
inner type will be handled. For example, both `Json<P>` and
`Json<Option<Q>>` match the type `Json<Option<u32>>`. Rust wouldn't let
us define overlapping methods for those two cases on `Shape`.

Instead `bare` first distinguishes `JsonStage<P>`, `OptionStage<X>` and
`BareStage<W>`. The finishing method on each stage then handles its own
cases. That is how `Json<Option<T>>` and `Option<Json<T>>` can have
different return types even though each contains the same wrappers.

The following sequences omit the common `neon_ts_` prefix. Here `bare`
means the macro starts on the ordinary Neon path. Its
first lookup can still discover a `Json` wrapper. The final
question about the provider is common to all rows.

| Position | Steps |
|---|---|
| Bare argument | `bare → finish_param` |
| Bare return or bare class property | `peel_result → bare → finish_return` |
| JSON argument | `json_param` |
| JSON function or method return | `peel_result → json_return` |
| JSON class property | `json_return` |
| Exported constant or static | `peel_lazy_lock`, then the corresponding class-property sequence |

### How the last call finds a provider

For a JSON payload, one more candidate fits between the direct method
and the fallback. An adapter can define a trait method on the same
receiver as the direct method. That gives the following priority for
`(&probe).neon_ts_type_of()`.

| Priority | Candidate | Receiver | Answer |
|---|---|---|---|
| 1 | Inherent method on `TsJsonProbe<T>` where `T: TsJson` | `&TsJsonProbe<T>` | Built-in, hand-written or bridge implementation |
| 2 | Adapter trait `TsJsonExt` for `TsJsonProbe<T>` where `T: TS + 'static` | `&TsJsonProbe<T>` | Ask ts-rs |
| 3 | `TsJsonFallback` for `&TsJsonProbe<T>` | `&&TsJsonProbe<T>` | `unknown`, no declarations |

The direct method wins when both apply to the same receiver. The
fallback still needs an extra borrow. The bare probes `TsFromJsProbe`
and `TsIntoJsProbe` have only the first and last choices because a JSON
provider has no information about bare conversions.

For `lookup` both of the first two candidates apply. `TsDeclare`
supplies the `TsJson` implementation, so the first wins. Its methods
delegate to ts-rs. The same implementation lets the description of
`Either<Json<SearchHit>, String>` use `SearchHit` as the left side of
a union. There the ordinary Rust bound on `Json<T>` requires
`T: TsJson`. No adapter lookup takes place inside `Either`.

Why keep the second candidate? Suppose `lookup` returns a type from a
dependency that implements `TS` alone. The generated method call is
in the module that defines `lookup`. Rust knows the concrete type there
and the prelude import brings `TsJsonExt` into scope. This is enough
for the adapter to supply the expression and supporting declarations.
Without the import the third candidate returns `unknown`.

The macro can bring its own fallback traits into scope anonymously
through `dispatch_prelude::*`. Only the addon knows which adapter to
import. Without that import the second candidate disappears.

Another consequence of resolving methods in the addon's module is that
unrelated traits there may contribute methods. Every step and every
probe method has a `neon_ts_` prefix to reduce the risk of a collision.
An unrelated blanket implementation could otherwise supply arbitrary
text at the last step or make the next step fail to compile.

## The three traits

We use the names `TsFromJs` and `TsIntoJs` for the traits that describe
bare conversions. They correspond to Neon's existing `TryFromJs` and
`TryIntoJs` traits. The JSON trait, `TsJson`, describes the data serde writes as JSON.
The [conversion reference](05-conversion-reference.md) lists the implementations.

| Question the declaration generator asks | Trait | Type expression | Supporting declarations |
|---|---|---|---|
| What does a bare argument accept? | `TsFromJs` in `neon` | `ts_from_js()` | `ts_from_js_collect` |
| What does a bare result produce? | `TsIntoJs` in `neon` | `ts_into_js()` | `ts_into_js_collect` |
| How is this value represented in JSON? | `TsJson` in `neon-typescript` | `ts_json()` | `ts_json_collect` |

In `lookup`, the bare argument `id` has the type expression `number`
and no supporting declarations. For the successful result, the generated
`TsJson` implementation supplies the expression `SearchHit` and collects
the supporting declaration of `SearchHit`. Both methods use the same
adapter functions as the extension trait.

Here are the essential parts of the three traits.

```rust
pub trait TsJson {
    fn ts_json() -> Cow<'static, str>;
    fn ts_json_decl() -> Option<Cow<'static, str>> { None }
    fn ts_json_collect(decls: &mut BTreeMap<String, String>) {
        if let Some(decl) = Self::ts_json_decl() {
            insert_decl(decls, Self::ts_json().into_owned(), decl.into_owned());
        }
    }
}

pub trait TsFromJs: Sealed {
    fn ts_from_js() -> Cow<'static, str>;
    fn ts_from_js_collect(_: &mut BTreeMap<String, String>) {}
}

pub trait TsIntoJs: Sealed {
    fn ts_into_js() -> Cow<'static, str>;
    fn ts_into_js_collect(_: &mut BTreeMap<String, String>) {}
}
```

`Cow` allows a borrowed literal for a primitive and an owned string for
a composite. The distinct method names avoid ambiguity for a type like
`String` that implements all three traits. No trait parses serde attributes
or requires a TypeScript AST.

The bare traits are sealed along with the conversions. Neon owns their
implementations, including the class impls generated by its macros.
Other crates can implement `TsJson` for their own types.
[Decisions 6–9](06-decisions.md#6-keep-the-shared-contract-independent) explain why
these traits live in different crates.

### Collecting the complete set of declarations

A function can refer to a named type in its receiver, a parameter or its
result. Classes and globals can introduce additional references. Each
description contributes what it needs to a shared
`BTreeMap<String, String>` keyed by declaration name.
`neon_typescript::insert_decl` keeps identical text once. If different
text arrives under the same name it preserves the first declaration and
records the conflict for reporting.

The default `ts_json_collect` above handles a single type declaration.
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

For the worked implementation and checklist, render the private
`neon::typescript::dispatch` module locally. Open it under `typescript`.

```sh
cargo doc -p neon --features typescript,serde --document-private-items --open
```

The module is crate-private. Only the hidden `macro_internal` paths needed
by downstream macro expansions are re-exported. The maintainer guide
doesn't appear in the public API docs.

[Next · Conversion reference →](05-conversion-reference.md)
