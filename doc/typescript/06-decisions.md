# 6 · Rationale and alternatives

[Overview](00-typescript.md) · [Implementation](04-generation.md) · [Conversion reference](05-conversion-reference.md)

## Summary

Neon describes its own conversions. For data exchanged through JSON,
it can use a description supplied by an independent library such as
[ts-rs](https://github.com/Aleph-Alpha/ts-rs). This document records the costs of that
choice, the evidence behind it and the alternatives we considered.

Suppose ts-rs releases a new major version tomorrow. Which parts of Neon
should have to change? Ideally, only the adapter. Now suppose Neon adds
a new typed array conversion. An addon author using the old ts-rs should
still get the new declaration.

These two changes have different owners. Keeping them independent explains
much of the design, including where the traits live, what the export macro
can ask them for and why an addon sometimes needs an import.

## Division of responsibilities

| Component | Responsibility | Depends on |
|---|---|---|
| `neon-typescript` | `JsonProvider`, `ProviderProbe`, the `Builtin` provider with its `TsJson` implementations, and declaration collection | Neither Neon nor serde nor a generator |
| `neon` and its export macros | Describe Neon's conversions, decide how each position crosses the boundary and assemble the file | `neon-typescript` when generation is enabled |
| `neon-ts-rs` | Supply the `TsRs` provider, select it through `UseTsRs` and collect the declarations used by ts-rs types | `neon-typescript` and ts-rs |
| Addon | Choose a provider, configure serialization and supply any overrides | Neon and whichever providers it uses |

### Why Neon delegates the interpretation of serde attributes

We built a serde-aware derive in Neon before adopting the adapter
design. It had its own code for interpreting attributes, renaming
fields and parsing structs and enums. We removed that implementation
when we switched to the adapter. One field in the search example
illustrates why.

Suppose the author of [`SearchHit`](02-json.md) changes its serialization
so that an absent score disappears from the JSON. A Neon derive that
examined only the Rust type of `score` would miss that change. A derive
capable of handling the change would need to understand which attributes
control omission and how a missing field behaves on input.

That is just one field. The same derive would have to follow changes to renaming,
tagged and untagged enums, `tag` and `content`, `flatten`, `skip`, `default`,
`transparent`, generic bounds and combinations of all of these. Maintaining
that code would be a large, continuing commitment. An existing generator
can do that work for Neon and other users of serde. The tradeoff is that
we inherit its [limits](05-conversion-reference.md#omitted-fields) as well as its coverage.

### What we learned from existing projects

These observations describe the options *when we chose the first
adapter*. Versions and download counts are historical context.

- [ts-rs](https://github.com/Aleph-Alpha/ts-rs) focused on TypeScript.
  It had multiple contributors, about 13 million downloads and published
  major releases roughly every four to nine months. We could use a normal
  compatible version range. It was largely a standalone generator, with
  little surrounding tooling that depended on its types.
- [specta](https://github.com/specta-rs/specta) offered a language-independent
  representation and integration with Tauri and rspc. Its users were split
  across exact pins of incompatible `2.0.0-rc.*` releases. Stable 1.x was
  about three years old. Making specta part of Neon's public API would have
  tied our users to that release cycle.
- [typeshare](https://github.com/1Password/typeshare) supported several
  languages through a CLI that reads source. Source inspection alone
  can't resolve the types introduced by macros and trait implementations
  that determine a Neon call.

We started with ts-rs. A future `neon-specta` adapter could let authors
derive `specta::Type` and share types with Tauri. Each module can select
one adapter for its exports. An addon could use different adapters in
different modules. The cost is that a single export can't combine two
adapters to describe its JSON types.

### What we tested

An initial adapter of about 40 lines was enough to compare real ts-rs 12
output with serde_json. Here are the observations that shaped its policy.

| Rust feature | JSON observed | ts-rs output | Consequence |
|---|---|---|---|
| `rename_all = "camelCase"` | `docId` | `docId` | Use the provider's spelling. |
| `#[serde(skip)]` | Field absent | Field absent | No adapter rule needed. |
| Internally tagged enum | `{"kind":"circle",…}` | `{ "kind": "circle", … }` | Keep the discriminant. |
| `Vec<String>` | `["a"]` | `Array<string>` | Accept the provider's style. |
| `u64` | `42` | `bigint` by default | Configure `number` for JSON. |
| `Option<u32>` field with `None` | Key present with `null` | `number \| null` | Let serde attributes express omission. |

The [tantivy-node integration](https://github.com/dherman/tantivy/pull/3)
tested a different question. What would an author have to remember across
a *whole addon*? The answer changed how we handle optional JSON payloads
(Decision 5).

## Drawbacks

The declaration of a function can depend on an import whose use is
visible only in generated code. Moving `display` to a module without
the adapter import changes its parameter from `SearchHit | string` to
`unknown`. A type referenced only through that parameter can disappear
from the file. Rust counts the generated use of the import, so an unused
import warning is reliable for that build.

The import can also change the declarations of other exports in that
module. For example, a function returning a map with numeric keys can
now require changes to a TypeScript loop over the keys.
[Decision 19](#19-describe-a-json-type-once) explains the choice.

The addon also depends on two libraries' interpretations
of the same serde attributes. If the serializer and ts-rs disagree, the
file can compile cleanly and still describe a value that the addon never
produces. The [omitted field example](05-conversion-reference.md#omitted-fields)
illustrates this failure.

Finally, the implementation has to work in a procedural macro, where
the meaning of a type alias is unavailable, and in a public Rust API,
where generator-specific dependencies would constrain every addon.
The [implementation](04-generation.md) pays for this flexibility with a fairly
intricate set of generated Rust method calls.

## Alternatives considered

| Question | Decisions |
|---|---|
| What should a provider return, and how much should Neon rewrite? | [1–3](#1-return-declaration-text-first) |
| How can an adapter support types from other crates and remain independent of Neon? | [4–6](#4-let-an-adapter-describe-foreign-types-at-the-export) |
| Why describe bare arguments and results separately and share one JSON shape? | [7–9](#7-describe-each-conversion-separately) |
| What happens when information is missing or a declaration gets out of sync with JavaScript? | [10–12](#10-use-unknown-when-a-description-is-missing) |
| How faithfully can TypeScript describe arrays, buffers and objects? | [13–14](#13-distinguish-copies-from-handles) |
| What precision is possible for JSON and class identity? | [15–16](#15-use-the-serialized-representation-for-numbers-and-keys) |
| Which work belongs to the Rust compiler, and which can wait until the file is requested? | [17–18](#17-let-rust-resolve-the-whole-type) |
| How does one `TS` derive cover every use of a JSON type? | [19](#19-describe-a-json-type-once) |
| Why keep the traits for bare conversions internal? | [20](#20-keep-the-bare-traits-internal) |

### 1. Return declaration text first

The build script reads a string from `addon[Symbol.for("neon:types")]`.
Programmatic transforms might benefit from a TSESTree-style syntax tree,
but adding a tree method to each trait would put AST types and a parser
into the smallest shared crate. We would still have to parse providers'
strings, with two ways to build nodes depending on who supplied a type.

We deferred `generate_ast()` until there's a consumer for it. Neon can later parse
the generated text without changing any provider's implementation. That
also postpones a public commitment to a parser and node format.

### 2. Let authors choose when fields may be absent

By default `None` in a serialized struct means a present key with value
`null`. Deserialization can also accept an absent key, including one
whose value was `undefined` before stringification. Making every nullable
field optional would lose information on output. Once a provider has
rendered the type, the adapter can't even tell which nullable fields
came from `Option`.

The choice belongs on the field. For example,
`#[serde(skip_serializing_if = "Option::is_none", default)]` omits
the key for `None` and allows omission on input. With ts-rs 12 this produces
`field?: T | null`. Neon keeps the built-in JSON value type `T | null`.
[Argument omission](01-signatures.md#positional-arguments) is a separate decision at a call site.

### 3. Keep each provider's spelling

`Array<string>` and `string[]` can coexist, as can quoted and unquoted
discriminant keys. Converting one style to another would require a fragile
text rewrite or a parser. Following one provider's conventions everywhere
would couple Neon's built-ins to it and leave other providers out. We
accept cosmetic variation within a file.

### 4. Let an adapter describe foreign types at the export

Consider `Json<IndexMap<String, Field>>` as the only route to `Field`.
Rust's orphan rules prevent the adapter or addon from implementing a
foreign trait for this foreign container. A derive can't change a type in
another crate. If the map falls back to `unknown`, collection stops there.
Even `import type { Field }` can then fail in an unrelated consumer.

The [provider lookup](04-generation.md#how-the-export-selects-a-provider)
takes place at the export. The adapter owns `TsRs`, so it can implement
`JsonProvider<T>` for `TsRs` for every `T` its version of ts-rs supports.
The provider can then describe the whole map, even when the map is
inside `Either`. The same implementation collects the definition of
`Field` in either position.

Two other designs had higher costs.

- A `typescript-indexmap` or `typescript-chrono` feature could add an
  implementation in the crate that owns `TsJson`. Every supported crate
  would bring a version constraint. When the addon upgrades across a major
  version the implementation could silently stop applying.
- A local wrapper such as `TsRs<T>` can work across versions. Authors would
  have to know which positions need it, change each signature and wrap or
  unwrap values in the body. A local newtype is still useful for a type
  the provider cannot describe.

### 5. Import the adapter where it is used

The prelude re-exports `TS` and imports `UseTsRs` anonymously. The
first name is useful where a type is defined. The second selects the
provider where an export is defined. Often that's the same module and
a single `use neon_ts_rs::prelude::*;` does both jobs. For types from a
[shared crate](05-conversion-reference.md#a-shared-types-crate), only
the addon needs the adapter. It can import `neon_ts_rs::UseTsRs as _`
alone.

The import belongs to the module so that every export there uses the
same provider. If two adapters supply `neon_ts_provider` in scope,
the lookup is ambiguous. We want Rust to report that ambiguity when
generation is enabled. Silently choosing one could change the meaning
of every declaration in the module.

We considered ways to hide the import.

- A Neon Cargo feature could select ts-rs and emit the import. Neon would
  then have to depend on a particular adapter and know about every new
  one. Independent proc-macro invocations also have no reliable shared
  crate-wide configuration to set once in Rust.
- An adapter-specific export macro or marker would repeat the choice for
  every export.
- Giving a derive and the adapter selection trait the same name would
  let one import serve both purposes. In a trait bound that name would
  refer to the selection trait, even though the derive implements a
  different trait.

In the tantivy-node integration an early version of the import covered
`Json<T>` but missed `Option<Json<T>>`. Three of eleven data types
needed an extra derive. It was easier to put it on all eleven than
to learn which three. Recognizing `Option` specially covered those
eleven types but left the same problem for other conversions.
[Decision 19](#19-describe-a-json-type-once) generalizes the solution.

### 6. Keep the shared contract independent

The adapter needs a common type on which to implement its selection
trait. Rust allows `neon-ts-rs` to implement `UseTsRs` for
`ProviderProbe` because the adapter owns the trait. Placing
`ProviderProbe` and `JsonProvider` alongside `Builtin` and `TsJson` in
`neon-typescript` lets the adapter depend only on this small shared
crate and its generator. Putting the probe in `neon` would tie the
adapter to a particular version of Neon.

### 7. Describe each conversion separately

The first design gave each Rust type one `TypeScript` implementation.
A bare `Option<u32>` return was declared `number | null`. A caller could
check `x !== null` and then call a number method on `undefined`. A bare
`Vec<f64>` appeared to accept `number[]`. In the other direction, smart
pointers described as opaque boxes kept that description inside JSON,
where their contents are serialized.

One alternative was to put separate argument and return methods on a
single trait in the shared crate. Rust's orphan rules make that hard.
Neon's bare `Vec<T>` conversion depends on Neon's `Binary` trait. The
shared crate can't depend back on Neon, and Neon can't implement a
foreign trait for `Vec<T>`. Restricting bare support to types
that agree with JSON would lose useful information for `Option` and `Vec`
and leave the smart-pointer problem unresolved.

Separate traits let each crate describe the conversions it knows about.
The mapping from `Vec<T>` to a typed array lives in Neon. The built-in
mapping from `Vec<T>` to a JSON array lives in the shared crate.
Each mapping can then use the bounds required by its own conversion.

### 8. Name the traits after those conversions

The internal traits `TsFromJs` and `TsIntoJs` correspond to `TryFromJs`
and `TryIntoJs` respectively. The public trait `TsJson` describes the
payload of `Json<T>`. The old name `TypeScript` suggested a single answer.
`TsSerde` would suggest format independence, yet numbers and object keys
are specific to JSON here. `TypeScriptJson` and its counterparts were
longer, while `Shape` alone didn't identify the target language.

The `Json` in `TsJson` identifies the Neon conversion. Consider
`Option<u32>`. As JSON its type is `number | null`. As a bare
argument it accepts `number | null | undefined`, and as a bare result
it produces `number | undefined`. `TsJson` describes the first case
for the built-in provider. `JsonProvider<T>` lets an adapter supply that
same kind of description using its own generator.

### 9. Start with one JSON shape for both directions

An input can use a field alias or omit a defaulted field. Even a `Date`
can serve as a string through `toJSON`. The export macro knows the direction
of the call, but only the provider understands field attributes, and today's
provider supplies one type. Two required methods would usually return the
same string.

Using the serialized shape can exclude valid inputs. Custom serialization
and conditional omission can also make a shared shape inaccurate in other
ways. See the [field examples](02-json.md#what-if-the-score-is-missing). Neon handles the predictable
top-level `undefined` case for optional arguments itself. If a provider
gains distinct input types, a new input method could default to the existing
output method.

### 10. Use `unknown` when a description is missing

An `any` result disables checking as it flows through a program. An
`unknown` result requires narrowing before use. Both admit arbitrary
arguments, so `unknown` alone doesn't help an author find an accidental
gap in input coverage.

### 11. Keep compilation lenient and put strictness at generation time

Cargo unifies features. One dependency enabling `neon/typescript` could
cause another crate's exports to emit metadata without its author's
knowledge. Failing compilation for a missing description could then break
an unrelated build, sometimes requiring a newtype to fix it. A failed
method lookup in generated code produces an opaque E0599 that
`#[diagnostic::on_unimplemented]` can't improve.

A module import can add a fallback candidate, but can't remove one. Using
imports to choose strictness would therefore require strict compilation
by default. A previous per-item `ts_strict` attribute missed syntactic
fallbacks and relied on the same per-export vigilance that causes gaps.

Lenient compilation is a lasting commitment. The person producing the
file is in a better position to decide whether an accidental `unknown`
should fail CI. Reporting at that point is *planned work*.

### 12. Keep exported names in sync with JavaScript

A declaration-only `ts_name = "publicName"` made `obj.publicName()`
type-check and throw, while calling the real method became a type error.
A rename now changes the runtime name and the generated declaration
together. A JSON data type's
name has no runtime member, so its provider can rename it independently.

Constructors follow the same rule. A class without a public constructor
needs an explicit `private constructor();` in TypeScript. Omitting it
implies a public zero-argument constructor. Earlier designs tried
`#[neon(private)]` on a Rust constructor, even a bodiless
`#[neon(private)] fn new();` for struct literals. That avoided an unused
function but required learning a special convention. Keeping Rust-only
construction in an ordinary `impl` works with normal linting and makes the
export block describe the public API. See the
[class migration notes](03-objects-and-names.md#construction-is-a-separate-question) for the change from `1.2.0-alpha.0`.

### 13. Distinguish copies from handles

A function that copies the elements of an array can accept a readonly
array. A function that receives a `Handle<JsArray>` can mutate it or
return the same object. We considered making the handle accept readonly
arrays as well.

Suppose an addon exports an identity function on array handles. The
caller could pass a frozen array and get the same frozen array back
with a mutable type. Making the result readonly too would prevent that
mistake at the cost of making every fresh array returned through a
handle readonly to its caller.

The declaration therefore uses `unknown[]` in both directions for a
handle and `readonly T[]` for the argument to a copying conversion.
A handle with a read-only Rust API could support a different rule.

### 14. Preserve the existing Node buffer check

Node-API has accepted array-buffer views in its buffer check since Node
8. Its documentation also recognizes `Uint8Array`. Tightening the check
to `Buffer.isBuffer` would reject existing callers. For example, a caller
could no longer pass the output of `TextEncoder` directly. Web streams
and code using `fetch` also commonly work with bytes in this form.

The [buffer conversion](05-conversion-reference.md#node-buffers) uses
`NodeJS.ArrayBufferView` to describe the views that the check accepts.
Two other spellings have observable consequences.

- The global `ArrayBufferView` interface matches a plain object with
  `buffer`, `byteOffset` and `byteLength` properties. Neon rejects such
  an object. The cost of the Node union is that a caller holding only
  the wider global interface type may need a cast or a further check.
- `Buffer | NodeJS.ArrayBufferView` admits the same objects as the Node
  union. But TypeScript can merge the available method signatures in a
  way that allows `value.toString("hex")`. An ordinary `Uint8Array`
  ignores the encoding and produces comma-separated elements. Calling
  that method safely requires first establishing that the result really
  is a `Buffer`.

A related problem arises with `Handle<JsObject>`. The TypeScript type
`object` includes functions, which Neon rejects. We considered
`Record<string, unknown>`, which excludes valid instances of classes,
and `object & { call?: never }`, which excludes ordinary objects with a
`call` property. We kept `object` and recorded the wider Accepts type
in the conformance tests.

### 15. Use the serialized representation for numbers and keys

The difficult case for a JSON float is a non-finite value. Serde writes
`null`, which falls outside the declared Produces type `number`.
Widening every JSON float to `number | null` would oblige callers to
check every finite score as well. It would also disagree with the type
ts-rs supplies for the same field inside a struct. The current choice
preserves `number` and documents the discrepancy. Bare `f64` supports
the non-finite values themselves.

For a JSON map, deriving an index type from an arbitrary Rust key type
could produce invalid TypeScript. Neon's built-in implementation uses
`Record<string, V>`, which follows the representation of keys in JSON
objects. The cost is that a caller can supply strings that don't parse
as the required key type.

In modules that import the ts-rs adapter, a `HashMap<u32, V>` gets a
numeric index signature even as a top-level JSON argument. It rules out
keys like `"abc"` and still supports `m["7"]`. The provider can also
make mistakes. Its spelling for `bool` keys is invalid TypeScript.
We leave the handling of keys to ts-rs, including for fields inside
types it generates. The [map key reference](05-conversion-reference.md#map-keys)
records the consequences for callers.

### 16. Use a symbol for the class brand

A private field with a fixed string name could collide with a method
defined by the addon. A JavaScript `#private` field requires a newer
compilation target than ES5. A private member keyed by an unexported
`unique symbol` works with the default target and keeps method names
available. The [`Point` example](03-objects-and-names.md#why-neon-classes-have-a-private-__neon_tag)
shows why a structural declaration alone accepts an invalid call.

There is a separate trap when the constructor is private. Omitting the
constructor declaration would cause TypeScript to assume an implicit
public zero-argument constructor. Neon emits `private constructor();`
to prevent `new Searcher()` from type-checking.

### 17. Let Rust resolve the whole type

One shortcut for handling a return type is to look for a path ending
in `Result` and take its first generic argument as the success type.
Three valid Rust spellings demonstrate why this is fragile.

- `Lookup<SearchHit>` in [Chapter 4](04-generation.md) has no mention of `Result`.
- With `type Result<T> = std::result::Result<Vec<T>, String>`, the
  success type of `Result<u32>` is `Vec<u32>`.
- With `type Result<const N: usize> = std::result::Result<[u8; N], String>`,
  an argument in `Result<SIZE>` can be a constant. Emitting `SIZE` as
  a type can break compilation of a perfectly valid export.

Generating method calls on the whole type lets Rust handle the alias
and identify the successful value without that guesswork.

Two decisions need the context of the export. First,
`(&ProviderProbe).neon_ts_provider()` needs the adapter trait in scope.
A helper defined inside Neon wouldn't see the addon's import. Second,
the final probe needs a concrete type. For an unconstrained `T`, Rust
would select the fallback when checking a generic helper.

Once the compiler has selected a provider and a conversion, ordinary
generic code can carry that choice through the conversion. For example,
`Json<SearchHit>` asks the selected provider about `SearchHit`. The
adapter never needs a description of Neon's `Json` wrapper.

### 18. Run the declaration generator on demand

Most processes that load a native addon never ask for the declaration
file. Generating it at module initialization also risks making a problem
in the declarations prevent ordinary use of the addon.

On the test addon, with 387 metadata entries and about 34.5 KB of
declarations, eager generation cost about 0.6 ms per process in a
release build and 3.3 ms in a debug build. These are measurements of
that fixture. With the [getter](04-generation.md#the-javascript-entry-point)
the first explicit read of the symbol property incurs that work.

### 19. Describe a JSON type once

Suppose an addon has shipped with `echoHit` and `bestHit`. A month
later its author adds [`display`](02-json.md#a-hit-or-a-message).
Should the author have to go back and edit the definition of
`SearchHit`? The JSON for a hit is exactly the same in all three
functions.

K.J. suggested making the provider a type that the export can pass to
Neon's conversions. The module that defines `display` already knows to
use ts-rs. The code that describes `Either` only needs to pass that
choice along to its two alternatives. When `Json<SearchHit>` asks the
provider about `SearchHit`, the answer comes from the same `TS` derive
as in `echoHit` and `bestHit`.

This works just as well if the hit comes from another crate. It even
works when the JSON payload is a foreign container such as
`IndexMap<String, FieldDescriptor>`. The addon can use any type ts-rs
supports without having to add a Neon-specific implementation to it.

#### Why try the selected provider first?

Consider `Vec<f64>`. Both Neon and ts-rs can describe it. Inside a
struct that derives `TS`, ts-rs describes the vector as `Array<number>`.
Inside `Either<Json<Vec<f64>>, String>`, the generic implementation
passes the module's chosen provider down to `Json`. With the adapter
import, that also gives `Array<number>`. Giving the built-in description
priority at the top level would make the spelling depend on where the
same vector appeared.

We therefore try the selected provider first in every position. If it
can't describe the conversion, the [probe](04-generation.md#what-if-the-selected-provider-cant-describe-the-type)
tries again with `Builtin`. This preserves support for types that only
have a `TsJson` implementation.

| JSON value | Built-in provider | With the ts-rs adapter |
|---|---|---|
| `Vec<f64>` | `number[]` | `Array<number>` |
| `HashMap<String, f64>` | `Record<string, number>` | `{ [key in string]: number }` |
| `HashMap<u32, f64>` | `Record<string, number>` | `{ [key in number]: number }` |
| `Result<i32, String>` as data | `{ Ok: number; Err?: never } \| { Err: string; Ok?: never }` | `{ Ok : number } \| { Err : string }` |

The first two differences are cosmetic, as in [Decision 3](#3-keep-each-providers-spelling).
The last two affect callers. A numeric index signature rejects some
invalid keys but makes `Object.keys` less convenient. The ts-rs
[`Result` union](05-conversion-reference.md#results-stored-as-data)
admits both keys at once and requires narrowing before reading `x.Ok`.
We also inherit the [boolean key limitation](05-conversion-reference.md#map-keys)
for top-level maps. Special cases in Neon would leave the same issues
inside structs whose definitions come entirely from ts-rs.

#### What does it cost?

The provider choice is resolved at compile time. It adds no runtime
work to a JavaScript call. The implementation adds a provider lookup,
a built-in fallback to each bare probe and a type parameter to each
bare implementation. It removes the adapter's derive crate. It also
lets the macro send bare arguments and results directly to their probes
without intermediate types for `Json` and `Option`.

The following median times compare builds before and after introducing
the provider parameter on the N-API test addon. Its 198 exports make
it a particularly concentrated test of the generated code.

| Operation | Before | After |
|---|---|---|
| Incremental `cargo check` | 0.82 s | 0.86 s |
| Incremental build | 1.26 s | 1.32 s |
| Non-incremental `cargo check` | 1.95 s | 2.02 s |
| Non-incremental build | 3.98 s | 4.22 s |

The increase was about 4–6% on this fixture. Removing the intermediate
steps later left those times similar or slightly faster and the test
addon's declarations byte-for-byte unchanged.

#### Alternatives we tried or considered

**Implement `TsJson` for every type that implements `TS`.** Rust's
orphan rules forbid `impl<T: TS> TsJson for T` in the adapter. It owns
neither the trait nor the type. With `JsonProvider<T>`, the adapter
owns the implementing type, `TsRs`.

**Add a second derive.** An earlier design used `#[derive(TS, DTS)]`.
The `DTS` derive implemented `TsJson` in the crate that owned the
struct, forwarding both methods to ts-rs. This worked for local types.
For types in shared crates it meant adding an adapter dependency there.
For a foreign container nested in `Either`, the addon had nowhere to
put the derive.

We tried several names for that second derive. `TsJson` sounded
redundant next to `TS`, which already interprets serde attributes.
`TsDeclare` named the job, and `DTS` named the file the type would
appear in. The provider design removes the need to teach that
distinction at all.

**Combine the derives in `#[typescript]`.** We implemented an attribute
macro that added the `TS` derive and generated the `TsJson` implementation.
An attribute macro sees only the attributes that follow it. Placing
`#[typescript]` after an existing `#[derive(TS)]` made the macro add
`TS` twice. Rust reported conflicting implementations. The same problem
arose when the author imported `TS` under another name. The macro could
inspect a path but couldn't resolve the import. And authors using
`#[ts(...)]` options still needed to know about `TS`.

**Wrap the `TS` derive.** A derive can't add another derive to its
input. A wrapper could emit a private copy of the type, derive `TS` on
the copy and delegate to it. A recursive field like `children: Vec<Tree>`
would still name the original `Tree`. Preserving references, type names,
generic bounds and helper attributes would become the adapter's
responsibility. The prelude now re-exports ts-rs's own derive.

**Teach the export macro about more conversions.** Recognizing `Either`
would fix `display` for simple alternatives. Each alternative can itself
be an `Either`. A fixed sequence of method calls in the exporting module
can't handle arbitrary nesting. Passing the provider through the generic
implementations lets Rust follow the type as far as needed.

### 20. Keep the bare traits internal

An addon can supply a JSON description for its own type. For a bare
conversion, Neon already defines both the conversion and its TypeScript
description. The traits that supply those descriptions are sealed.
The export macros need them, but addon authors have no implementations
to write. The [conversion reference](05-conversion-reference.md#bare-types)
records what each conversion accepts and produces.

When we added the provider parameter, callers had to specify it even
for a bare `f64`. To get the same behavior as an export without an
adapter, they had to name `neon_typescript::Builtin` from another crate.

We could have kept the traits public once we gave `P` a default and
re-exported `Builtin`. That would still commit Neon to supporting
the provider parameter under semver and put dozens of implementations
in the public API docs. Keeping the traits internal lets them evolve
alongside the macros that use them.

## Compatibility and release

**Rust API.** `neon::typescript` exposes `generate()` and `GenerateError`.
It also re-exports two traits, `TsJson` and `JsonProvider`, along with
the `Builtin` provider. The ts-rs adapter supplies `TsRs` and `UseTsRs`.
These public APIs and the macro attributes follow the semver guarantees
of their defining crates.

`TsFromJs`, `TsIntoJs` and the metadata used by the macros are internal.
Their hidden paths under `neon::macro_internal` and their definitions
can change in any release.

**Existing ts-rs users.** Types that already implement `TS` need no
additional derive. Importing the adapter in each exporting module leaves
the JavaScript values accepted and produced by the addon unchanged.
Declarations can become more precise. For `display` the parameter
changes from `unknown` to `SearchHit | string`, so an invalid call can
become a TypeScript error. The import also gives ts-rs priority for
standard library types in that module, as described in
[Decision 19](#why-try-the-selected-provider-first).

**Generated files.** Exact text is still outside the semver guarantee.
A Neon upgrade may require regenerating checked-in files. Box names
depend on Rust's unstable `std::any::type_name` spelling. Two distinct
Rust payload types that derive the same box name cause a generation error.
[Names and collisions](03-objects-and-names.md#two-declarations-claim-one-name) covers the remedies.

**TypeScript.** The supported baseline is 4.5 with `strict`. The full test
addon's declarations were checked with 4.5, 4.7, 4.9, 5.0 and 5.9. Older
versions couldn't be verified cleanly with compatible Node typings. Before
5.9 the compiler can accept a typed array as an `ArrayBuffer` argument
that Neon rejects. Neon's conformance suite requires at least 5.9 and CI
uses the lockfile version (5.9 in this revision). Consumers don't need the
suite's compiler version.

### Delivery sequence

1. Define `JsonProvider`, `ProviderProbe` and the `Builtin` provider
   backed by `TsJson`. Supply an in-tree ts-rs adapter with `TsRs`,
   `UseTsRs` and declaration collection.
2. Describe Neon's bare conversions alongside their implementations, add
   box brands and probes, and expose generation through Rust and JavaScript.
3. Have the function and class macros select conversions, handle results,
   attach metadata and honor overrides.
4. Check the full file with `tsc --noEmit --strict` and compare declarations
   with actual calls in the [conformance suite](04-generation.md#maintainer-checklist-for-a-new-conversion).
5. Validate the integration in [dherman/tantivy#3](https://github.com/dherman/tantivy/pull/3)
   using a git dependency so the addon can test the pieces together.
6. *Before release*, extract and publish `neon-ts-rs` and replace the git
   dependency with a versioned dependency.

`neon-typescript` stays in the Neon repository. The in-tree adapter is
currently `0.1.0`. The release plan is to version adapters independently,
tracking the upstream major (for example `neon-ts-rs` 12.x for ts-rs 12).
A breaking ts-rs 13 would need a new adapter major without forcing a Neon
release. This independence holds regardless of repository layout.

A separate adapter repository, following the example of `tauri-specta`,
keeps upstream churn out of Neon's CI and generators out of Neon's own
dependencies. A specta adapter would start there.

### Follow-up work

- **Generate `.d.ts` files with the Neon CLI.** Add a command that loads
  a compiled addon, reads `addon[Symbol.for("neon:types")]` and writes
  the returned declarations to a `.d.ts` file. Addon authors could then
  run the command as part of their build without writing the
  [Node.js script](00-typescript.md#when-does-the-file-get-generated).
- **Report missing descriptions.** Track the export, position, Rust type
  and source location behind each fallback. Suggest specific fixes such as
  importing the adapter prelude. Let `--strict` fail generation in CI.
  Neon owns the fallback and can extend the internal metadata to do this.
- **Offer a read-only array handle.** An API that prevents mutation through
  the handle could accept and return `readonly unknown[]` while sharing the
  caller's array. Today `Array<T>` copies and a `JsArray` handle can mutate.
- **Capture JSON built-ins at load time** ([#1161](https://github.com/neon-bindings/neon/issues/1161)).
  On Node-API 6 and later, `Json` caches `JSON.stringify` and `JSON.parse` on first use. Capturing
  them alongside the receiver wrappers' `valueOf` functions would isolate
  both conversions from later patches to built-ins.
- **Pick up the ts-rs fix for `bool` keys** ([ts-rs#517](https://github.com/Aleph-Alpha/ts-rs/issues/517)).
  Once a ts-rs release includes it, update the adapter's ts-rs dependency
  and remove the [known limitation](05-conversion-reference.md#map-keys).
- **Resolve local collisions automatically.** A class declared as `Foo`
  and exported as `Bar` can conflict with an exported function `Foo` even
  though their public names differ. Generating a fresh local class name
  would also require updating references embedded in type strings.

[Back to the design overview →](00-typescript.md)
