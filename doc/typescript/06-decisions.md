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
| `neon-typescript` | The `TsJson` trait, built-in descriptions, declaration collection and the shared type used to look up a provider | Neither Neon nor serde nor a generator |
| `neon` and its export macros | Describe Neon's conversions, decide how each position crosses the boundary and assemble the file | `neon-typescript` when generation is enabled |
| `neon-ts-rs` and its macros | Provide `DTS`, connect ts-rs types to `TsJson` and collect the declarations they use | `neon-typescript` and ts-rs |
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
derive `specta::Type` and a corresponding bridge to share types with Tauri.
That adapter is future work. A [bridge derive](04-generation.md#the-bridge-derive)
supplies a `TsJson` implementation that delegates to an external library.
Different types in a single signature can use different bridges because
Neon knows how to ask each one for its description. Applying two bridge
derives to *one* type would create conflicting implementations. A manual
implementation is also a full participant in this design.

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

For a type from another crate, the declaration can depend on an import
whose use is visible only in generated code. Removing the adapter
prelude from a module that relies on it can turn a parameter into
`unknown` without affecting the Rust signature or JavaScript behavior.
Types referenced only through that parameter can disappear from the
declaration file. Rust counts the generated use of the import, so
an unused import warning is reliable.

For a type the addon owns, deriving `DTS` makes the description
available wherever the type is used. The cost is an adapter dependency
in the crate that defines it. [Shared types crates](05-conversion-reference.md#a-shared-types-crate)
can keep that dependency optional.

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
| Why does Neon use two traits for bare conversions and one for JSON? | [7–9](#7-describe-each-conversion-separately) |
| What happens when information is missing or a declaration gets out of sync with JavaScript? | [10–12](#10-use-unknown-when-a-description-is-missing) |
| How faithfully can TypeScript describe arrays, buffers and objects? | [13–14](#13-distinguish-copies-from-handles) |
| What precision is possible for JSON and class identity? | [15–16](#15-use-the-serialized-representation-for-numbers-and-keys) |
| Which work belongs to the Rust compiler, and which can wait until the file is requested? | [17–18](#17-let-rust-resolve-the-whole-type) |
| Why derive both `TS` and `DTS` on JSON data types? | [19](#19-describe-a-json-type-once) |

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

The [lookup mechanism](04-generation.md#how-the-last-call-finds-a-provider) gives the adapter a place to
participate. The shared crate supplies a type called `TsJsonProbe<T>`.
The adapter defines its own extension trait and can legally implement
that trait for the probe. It can now ask the addon's version of the
generator about the entire map.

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

The prelude groups `TS` and `DTS` with the anonymous import
`pub use crate::TsJsonExt as _;`. The module that defines a data type
can bring both derives into scope with `use neon_ts_rs::prelude::*;`.
If the type moves to another module, the derives and the import go
with it.

There is a second use for that import. When an export uses a type
that implements only `TS`, Rust looks for extension methods in scope
where the export macro expands. The prelude in that module makes the
adapter available to all its exports. Importing just `TsJsonExt as _`
works, too. In the tantivy-node integration that more specific import
needed a comment to explain its purpose.

Three ways to hide the import had drawbacks.

- A Neon Cargo feature could select ts-rs and emit the import. Neon would
  then have to depend on a particular adapter and know about every new
  one. Independent proc-macro invocations also have no reliable shared
  crate-wide configuration to set once in Rust.
- An adapter-specific export macro or marker would repeat the choice for
  every export.
- A single `use neon_ts_rs::DTS;` could import a derive and an
  extension trait in different namespaces. A bound of `T: DTS`
  would then refer to the extension trait, even though the derive
  implements `TsJson`. Naming the extension trait `TsJsonExt` keeps
  that distinction visible.

Initially this import helped with `Json<T>` but missed `Option<Json<T>>`.
Only three of the eleven data types in the tantivy-node integration
needed the bridge derive. It was easier to put it on all eleven than
to learn which three. Looking through the outer `Option` let the
prelude cover all eleven. That matters for types defined in other
crates. For types the addon owns, [Decision 19](#19-describe-a-json-type-once)
takes a different lesson from the same experience.

### 6. Keep the shared contract independent

Moving `TsJson` into `neon` wouldn't relax Rust's orphan rules. The adapter
would still need a shared probe on which to implement its own trait and
would now depend on a particular version of Neon. Keeping `TsJsonProbe`
beside `TsJson` in a small, stable crate lets adapters follow the generators
they serve.

### 7. Describe each conversion separately

The first design gave each Rust type one `TypeScript` implementation.
A bare `Option<u32>` return was declared `number | null`. A caller could
check `x !== null` and then call a number method on `undefined`. A bare
`Vec<f64>` appeared to accept `number[]`. In the other direction, smart
pointers described as opaque boxes kept that description inside JSON,
where their contents are serialized.

One alternative was to put separate argument and return methods on a
single trait in the shared crate. Rust's orphan rules make that hard. Neon's bare `Vec<T>` conversion depends on Neon's
`Binary` trait. The shared crate can't depend back on Neon, and Neon can't
implement a foreign trait for `Vec<T>`. Restricting bare support to types
that agree with JSON would lose useful information for `Option` and `Vec`
and leave the smart-pointer problem unresolved.

The division into three traits lets each crate describe the conversions
it knows about. The mapping from `Vec<T>` to a typed array lives in Neon.
The mapping from `Vec<T>` to a JSON array lives in the shared crate.
Each mapping can then use the bounds required by its own conversion.

### 8. Name the traits after those conversions

`TsFromJs` goes with `TryFromJs`, `TsIntoJs` with `TryIntoJs`, and `TsJson`
with `Json<T>`. The old name `TypeScript` suggested a single answer.
`TsSerde` would suggest format independence, yet numbers and object keys
are specific to JSON here. `TypeScriptJson` and its counterparts were
longer, while `Shape` alone didn't identify the target language.

The `Json` in `TsJson` identifies the Neon conversion. Consider
`Option<u32>`. As JSON its type is `number | null`. As a bare
argument it accepts `number | null | undefined`, and as a bare result
it produces `number | undefined`. Calling just the first trait
`DTS` would suggest that it gave the declaration for all three
uses.

The derive has a different audience. An addon author sees `DTS`
next to `TS`. Its name says what it adds to the existing ts-rs
description of the type. It makes that description available to Neon's
declaration generator. [Decision 19](#19-describe-a-json-type-once)
explains the choice.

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
as the required key type. An external provider with more information
about the key can be more specific.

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

The final provider lookup must also occur where the export is defined.
Moving it into a generic helper changes what the compiler can prove.
For an unconstrained `T`, Rust would select the fallback when checking
the helper. Adding a `T: TsJson` bound would exclude
[types from other crates](05-conversion-reference.md#types-defined-in-other-crates)
that implement only `TS`. And asking ts-rs about `Json<SearchHit>`
would ask about Neon's wrapper. The adapter needs to see the enclosed
`SearchHit`.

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

Deriving `TS` and `DTS` together lets the author decide how to
describe a hit before knowing all the places the addon will use one.
The two derives share a single description. ts-rs can use it to write
its own files. Neon can use it alongside the other types that appear
in the addon's exports.

#### Why two derives?

**Derive only what each signature needs.** The adapter import was
designed to support types from other crates. It also lets a local
type get by with `TS` alone in `echoHit` and `bestHit`. That saves
one derive until the author adds `display`. Then the Rust build still
succeeds, but the new parameter silently becomes `unknown`. Explaining
the failure requires explaining where Rust looks up an adapter. The
[coverage table](05-conversion-reference.md#what-the-adapter-can-describe-at-an-export)
is useful for maintainers, but it makes a poor rule for choosing an
annotation on a struct.

**Combine the derives in `#[typescript]`.** We implemented an
attribute macro that added the `TS` derive and generated the `TsJson`
implementation. It saved one name in the derive list, but introduced
rules of its own.

An attribute macro sees only the attributes that follow it. Placing
`#[typescript]` after an existing `#[derive(TS)]` made the macro add
`TS` a second time. Rust reported conflicting implementations. The
same failure occurred when the author imported `TS` under another
name. The macro could inspect a path but couldn't resolve the import.

Authors using `#[ts(...)]` options still needed to know about `TS`.
And recommending the prelude in every exporting module led to unused
import warnings when the types were already annotated elsewhere.
Using the two derives directly avoids the ordering and name resolution
problems. [Decision 5](#5-import-the-adapter-where-it-is-used)
explains where the import belongs.

**Hide a second copy of the struct inside a derive.** A derive can't
add another derive to its input. It could emit a private copy of the
type, derive `TS` on the copy and delegate to it. A recursive field
like `children: Vec<Tree>` would still name the original `Tree`.
Preserving references, type names, generic bounds and helper attributes
would become the adapter's responsibility. With the two derives,
ts-rs works on the original type.

**Teach the export macro to look inside more conversions.** Recognizing
`Either` would fix `display` as long as each alternative was simple
enough. An alternative could itself be an `Either`. Each additional
layer would need another lookup in the module that defines the export,
where the adapter is in scope and Rust knows the concrete types.
A fixed sequence of such lookups can't cover arbitrary nesting. A
`TsJson` implementation on the data type works with the ordinary
generic implementations at every level.

**Implement `TsJson` for every type that implements `TS`.** Rust's
orphan rules prevent the adapter from providing that blanket
implementation. The [bridge derive](04-generation.md#the-bridge-derive)
can implement `TsJson` in the crate that owns the data type.

#### Why call the derive `DTS`?

We first named the derive `TsJson` after the trait it implements.
Alongside `TS` that name made the two sound redundant. With its
default `serde-compat` feature, ts-rs already describes the JSON
representation of a hit. It even has a `TS::decl` method and can
write declarations to `.ts` files.

The contribution specific to Neon is the type's part of the addon's
declaration file. `DTS` names that file, which authors already know by
its extension, and pairs with `TS`:

- `TS` defines the type in TypeScript.
- `DTS` lets Neon generate a `.d.ts` file with the type.

Like ts-rs's `TS`, the name is an initialism written in capitals. There
is precedent for a derive having a different name from the trait it
implements. In strum, `EnumIter` implements `IntoEnumIterator`.

We also considered four other names.

- `TsDeclare` named the job, the “d” in `.d.ts`, and read as a verb
  alongside `Serialize` and `Deserialize`. In review it proved less
  intuitive than naming the file itself.
- `NeonTs` identifies the library but leaves it unclear why the type
  also needs ts-rs.
- `TsDisplay` suggests formatting a value, like `std::fmt::Display`.
  ts-rs can already render TypeScript text.
- `TsDescribe` says little about what the derive adds. `TS` already
  describes the type.

## Compatibility and release

**Rust API.** The three traits, `generate()` and macro attributes follow
the semver guarantees of their defining crates. The adapter versions
the `DTS` derive and `TsJsonExt` together. Metadata
under `macro_internal` can change in any release.

**Existing ts-rs users.** Adding `DTS` to a type that already
derives `TS` leaves the JavaScript values accepted and produced by
the addon unchanged. Declarations can become more precise. For
`display` the parameter changes from `unknown` to `SearchHit | string`,
so an invalid call can become a TypeScript error. Built-in container
descriptions also take precedence where they now apply. In `bestHit`,
`Array<SearchHit>` becomes the equivalent `SearchHit[]`.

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

1. Define `TsJson` and its built-in implementations, then supply an
   in-tree ts-rs adapter with collection, the `DTS` bridge
   derive and the extension trait.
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
- **Resolve local collisions automatically.** A class declared as `Foo`
  and exported as `Bar` can conflict with an exported function `Foo` even
  though their public names differ. Generating a fresh local class name
  would also require updating references embedded in type strings.

[Back to the design overview →](00-typescript.md)
