//! How the export macros turn a Rust type into a TypeScript type.
//!
//! This module is internal mechanism, for maintainers. Users never see it:
//! the module is private to the crate, and the macros reach what they need
//! through re-exports in the hidden `macro_internal` module. To read it as
//! rendered documentation:
//!
//! ```text
//! cargo doc -p neon --features typescript,serde --document-private-items --open
//! ```
//!
//! # The problem
//!
//! A procedural macro runs before type checking, so `#[neon::export]` sees
//! only how each argument and return type is *spelled*, not what it *is*. But
//! the TypeScript type to declare depends on what it is:
//!
//! - A returned `Result<T, E>` is control flow, not data: the `Err` is thrown,
//!   so only `T` reaches JavaScript.
//! - A `Json<T>` crosses as JSON, so it's described by `T`'s JSON shape.
//! - A JSON `Option<T>` argument also accepts `undefined`.
//! - An exported `LazyLock<T>` converts through the `T` it holds.
//!
//! And the spelling can mislead. `type ApiResult<T> = Result<Vec<T>, String>`
//! is a `Result` whose `Ok` type is `Vec<T>`, not `T`. A user's own
//! `type Json<T> = Vec<T>` isn't Neon's `Json` at all. Worse, a type the user
//! wrote can contain pieces that aren't types on their own: in `Result<SIZE>`,
//! for `type Result<const N: usize> = ...`, `SIZE` is a constant, so a macro
//! that pulled it out and wrote `SIZE` where a type goes would break the build.
//!
//! Finally, some types have no TypeScript description at all, and that must
//! not be a compile error: they're declared `unknown`.
//!
//! So the macros don't decide. For each argument and return type, they emit a
//! small expression, a *dispatch chain*: a sequence of method calls, each of
//! which looks at one level of the type and decides what to do with it. It
//! names only the type exactly as the user wrote it, and lets the compiler
//! resolve each call when it type-checks the export, where the type is
//! concrete. The rest of this documentation explains the two techniques the
//! chain is built from, and how it's organized.
//!
//! # Technique 1: autoref specialization
//!
//! Stable Rust has no specialization (no way to write "this impl if `T: Foo`,
//! otherwise that one"). But method-call resolution gives a way to get the
//! same effect at a call site where the type is concrete.
//!
//! When rustc resolves `x.method()` for `x: X`, it tries a sequence of receiver
//! types, and stops at the first one that has a method of that name:
//! first `X` itself, then `&X`, then `&mut X`, then the same again after
//! dereferencing. At each step, inherent methods are considered before trait
//! methods. A method "has" receiver type `&X` if it's declared `fn method(&self)`
//! in an `impl ... for X`, or `fn method(self)` in an `impl ... for &X`.
//!
//! So with the call written `(&probe).method()`, whose receiver is
//! `&Probe<T>`:
//!
//! ```ignore
//! struct Probe<T>(PhantomData<T>);
//!
//! // Receiver `&Probe<T>`: matches at the first step, but only if `T: Trait`.
//! impl<T: Trait> Probe<T> {
//!     fn describe(&self) -> &'static str { "specific" }
//! }
//!
//! // Receiver `&&Probe<T>`: one autoref later, and it always applies.
//! trait Fallback { fn describe(&self) -> &'static str; }
//! impl<T> Fallback for &Probe<T> {
//!     fn describe(&self) -> &'static str { "fallback" }
//! }
//! ```
//!
//! `(&probe).describe()` uses the first impl when `T: Trait` and the second
//! otherwise, with no error either way. (The fallback trait has to be in scope
//! for the second to be found, which is why the generated code `use`s each
//! fallback trait as `_`.)
//!
//! The candidates for one call form a *ladder*: its *rungs* are the impls,
//! ordered by how many autorefs their receiver needs, and the compiler goes
//! down from the most specific rung until one applies. A ladder can have more
//! than two rungs: the JSON probe has three (below). Every step of the
//! dispatch chain, and every probe, is a ladder.
//!
//! An impl can also match a type's *shape* instead of a bound:
//! `impl<T, E> Probe<Result<T, E>> { ... }` applies only when the type is a
//! `Result`, whatever it's called in the source.
//!
//! The catch: this only works where the type is concrete. Inside a generic
//! `fn f<T>()`, rustc doesn't know whether `T: Trait`, and picks the fallback.
//! That's why the dispatch chain is generated at every export, and never
//! wrapped in a generic helper function.
//!
//! # Technique 2: carrying a type through method calls
//!
//! A method can return a value whose *type* carries information forward:
//!
//! ```ignore
//! impl<T, E> Shape<Result<T, E>> {
//!     fn neon_ts_peel_result(&self) -> Shape<T> { Shape::new() }
//! }
//! ```
//!
//! `(&Shape::<ApiResult<f64>>::new()).neon_ts_peel_result()` has type
//! `Shape<Vec<f64>>`: rustc worked out the `Ok` type from the alias, and the
//! macro never had to write it. This is what lets the dispatch chain look
//! through wrappers by type rather than by spelling.
//!
//! # The dispatch chain
//!
//! Each step is a method on a zero-sized type that carries a Rust type as a
//! parameter, and is a ladder: autoref specialization chooses what it does. The last step
//! takes the export's JSON *provider* (see below), and returns a *probe*,
//! which turns a type into TypeScript, and a suffix to append
//! (`" | undefined"`, say). For a bare return of type `R`:
//!
//! ```ignore
//! let provider = (&ProviderProbe).neon_ts_provider();
//! let (probe, suffix) = (&(&Shape::<R>::new()).neon_ts_peel_result()).neon_ts_bare_return(provider);
//! let ts = (&probe).neon_ts_type_of();
//! ```
//!
//! For `R = Result<Json<User>, String>`, with provider `P`:
//!
//! 1. `neon_ts_peel_result`: the impl for `Shape<Result<T, E>>` matches, giving
//!    `Shape<Json<User>>`.
//! 2. `neon_ts_bare_return`: gives `(TsIntoJsProbe<Json<User>, P>, "")`.
//! 3. `neon_ts_type_of`: `Json<User>`'s bare conversion, whose impl describes
//!    `User` with the provider (`P: JsonProvider<User>`), or else with `TsJson`,
//!    or else `unknown`.
//!
//! For `R = f64`, no specific impl matches at `neon_ts_peel_result`, so its
//! fallback passes the type through unchanged (`Shape<f64>`), and
//! `neon_ts_bare_return` gives `(TsIntoJsProbe<f64, P>, "")`: `number`.
//!
//! Each position uses its own sequence of steps:
//!
//! | Position | Steps |
//! |---|---|
//! | bare argument | `neon_ts_bare_param` |
//! | bare return | `neon_ts_peel_result`, `neon_ts_bare_return` |
//! | JSON argument | `neon_ts_json_param` |
//! | JSON return | `neon_ts_peel_result`, `neon_ts_json_return` |
//! | exported `const`/`static` (bare) | `neon_ts_peel_lazy_lock`, `neon_ts_peel_result`, `neon_ts_bare_return` |
//! | exported `const`/`static` (JSON) | `neon_ts_peel_lazy_lock`, `neon_ts_json_return` |
//!
//! (A class's static property is like an exported value without
//! `neon_ts_peel_lazy_lock`. A JSON value isn't `neon_ts_peel_result`ed: serialized as data, a
//! `Result` is `{ "Ok": ... }`. A reference argument, `&Class`, is described
//! by its referent, which the macro peels by spelling before the chain starts;
//! that's safe, because a reference's referent is always a complete type.)
//!
//! ## Overlapping look-throughs
//!
//! Rust doesn't allow two inherent impls to define the same method for types
//! that could overlap: `impl<Q> Shape<Json<Q>>` and `impl<R> Shape<Json<Option<R>>>`
//! both match `Shape<Json<Option<u32>>>`, so they can't both define a step.
//! Each step's inherent impls look through shapes that can't overlap, and
//! everything else goes to its fallback. (A step that needed overlapping
//! look-throughs would have to be split into two steps, one level each,
//! returning a different type for each first-level shape.)
//!
//! ## The JSON provider
//!
//! A JSON payload's TypeScript comes from a *provider* (see
//! [`JsonProvider`](neon_typescript::JsonProvider)): Neon's
//! [`Builtin`], which describes the types that
//! implement `TsJson`, or a type generator's adapter, such as `neon-ts-rs`,
//! whose provider describes every type its generator does. Each export uses
//! the provider of the adapter its module imports, or `Builtin`, chosen by
//! one more ladder, run before the chain:
//! `(&ProviderProbe).neon_ts_provider()` returns a `PhantomData<P>`, with an
//! adapter's trait as its first rung and `Builtin` as its fallback.
//!
//! The chain's last step takes it as an argument, to make a probe for `P`.
//! The bare traits take `P` as a type parameter too (`TsFromJs<P>`), so a
//! `Json<T>` nested inside another conversion (one side of an `Either`, say)
//! is described by the same provider: `impl<P: JsonProvider<T>, T>
//! TsFromJs<P> for Json<T>`. Every other bare impl ignores `P`.
//!
//! ## Probes: the last step
//!
//! A probe is a ladder too, whose rungs choose how to describe the type:
//!
//! - [`TsJsonProbe<T, P>`](neon_typescript::TsJsonProbe), for JSON, has three
//!   rungs: `P: JsonProvider<T>`, then `T: TsJson`, then `unknown`.
//! - [`TsFromJsProbe<T, P>`], for bare arguments, has three: `T: TsFromJs<P>`,
//!   then `T: TsFromJs<Builtin>`, then `unknown`.
//! - [`TsIntoJsProbe<T, P>`], for bare returns, has three: `T: TsIntoJs<P>`,
//!   then `T: TsIntoJs<Builtin>`, then `unknown`.
//!
//! The provider comes first in all three, so a payload is spelled the same
//! whether it's the whole JSON value or nested inside another conversion,
//! where only the provider is consulted. (The `Builtin` rungs mean that
//! importing an adapter never loses a type that Neon could describe without
//! it: one that implements `TsJson` but not the adapter's trait.) All three
//! use the same method names,
//! `neon_ts_type_of` and `neon_ts_collect_of`, so the generated code can call
//! whichever probe the chain chose without knowing which it is.
//!
//! ## Why every method is prefixed `neon_ts_`
//!
//! Every step of the chain, not just the probe, is an unqualified method call,
//! and method resolution has no notion of which trait was *meant*. Any trait in
//! scope at the export with a method of the same name, implemented for every
//! type (a blanket `impl<T: ?Sized> Describe for T`, say), is found before a
//! step's fallback rung, which is one autoref further away. At a probe, its
//! result would end up in the declarations. At an earlier step, the next step
//! would be called on whatever it returned, and the export would fail to
//! compile, but only with the `typescript` feature on. Names like `bare` or
//! `ts_type_of` are too easy for an unrelated trait to share, so every step and
//! probe method is prefixed `neon_ts_`. (`Shape::<T>::new()` is a path call,
//! not a method lookup, so it can't be shadowed this way.)
//!
//! `ProviderProbe` lives in `neon-typescript`, not here, so that an adapter
//! crate can implement its own trait for it (the orphan rule allows
//! implementing your own trait for anyone's type). And the provider call has
//! to be in the generated code, at the export: the adapter's trait is in scope
//! there, because the user imported it, but it wouldn't be inside any function
//! in Neon.
//!
//! # Adding a step
//!
//! 1. Add the method to `Shape`, with an inherent impl for the shape it looks
//!    through, and a fallback trait implemented for `&Shape<T>` that applies
//!    to every other type. Every step must have a fallback: the generated code
//!    has to compile for every type, whatever it turns out to be. Name it with
//!    the `neon_ts_` prefix (see above). If it's the last step, it takes the
//!    provider and returns a probe.
//! 2. Make sure its look-throughs can't overlap (see above).
//! 3. Re-export the fallback trait in [`prelude`], which the generated code
//!    glob-imports.
//! 4. Use it in `neon-macros/src/ts.rs`, which builds each position's steps.
//! 5. Test it with the wrapper spelled out, behind an alias, and with a
//!    same-named type that isn't the wrapper.

use std::{borrow::Cow, collections::BTreeMap, marker::PhantomData};

use neon_typescript::{Builtin, TsJsonProbe};

use super::bare::{TsFromJs, TsIntoJs};

// ——— Bare probes ———
//
// Like `neon_typescript::TsJsonProbe`, but for bare arguments (`TsFromJs`) and
// bare returns (`TsIntoJs`), at an export whose JSON provider is `P` (which
// describes any `Json<T>` nested in the type). Three rungs: the type with the
// export's provider, then with Neon's `Builtin` provider (so a type that's
// declared without an adapter still is with one, even if the adapter can't
// describe a payload nested in it), then `unknown`. Every bare conversion
// should have a shape, so the `unknown` fallback is a safety net.

/// Describes a bare argument of type `T`, at an export whose provider is `P`.
pub struct TsFromJsProbe<T: ?Sized, P>(PhantomData<P>, PhantomData<T>);

impl<T: ?Sized, P> TsFromJsProbe<T, P> {
    pub const fn new() -> Self {
        TsFromJsProbe(PhantomData, PhantomData)
    }
}

impl<T: ?Sized, P> Default for TsFromJsProbe<T, P> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: TsFromJs<P> + ?Sized, P> TsFromJsProbe<T, P> {
    pub fn neon_ts_type_of(&self) -> Cow<'static, str> {
        T::ts_from_js()
    }

    pub fn neon_ts_collect_of(&self, decls: &mut BTreeMap<String, String>) {
        T::ts_from_js_collect(decls);
    }
}

pub trait TsFromJsBuiltin {
    fn neon_ts_type_of(&self) -> Cow<'static, str>;
    fn neon_ts_collect_of(&self, decls: &mut BTreeMap<String, String>);
}

impl<T: TsFromJs<Builtin> + ?Sized, P> TsFromJsBuiltin for TsFromJsProbe<T, P> {
    fn neon_ts_type_of(&self) -> Cow<'static, str> {
        <T as TsFromJs<Builtin>>::ts_from_js()
    }

    fn neon_ts_collect_of(&self, decls: &mut BTreeMap<String, String>) {
        <T as TsFromJs<Builtin>>::ts_from_js_collect(decls);
    }
}

pub trait TsFromJsFallback {
    fn neon_ts_type_of(&self) -> Cow<'static, str>;
    fn neon_ts_collect_of(&self, decls: &mut BTreeMap<String, String>);
}

impl<T: ?Sized, P> TsFromJsFallback for &TsFromJsProbe<T, P> {
    fn neon_ts_type_of(&self) -> Cow<'static, str> {
        "unknown".into()
    }

    fn neon_ts_collect_of(&self, _: &mut BTreeMap<String, String>) {}
}

/// Describes a bare return of type `T`, at an export whose provider is `P`.
pub struct TsIntoJsProbe<T: ?Sized, P>(PhantomData<P>, PhantomData<T>);

impl<T: ?Sized, P> TsIntoJsProbe<T, P> {
    pub const fn new() -> Self {
        TsIntoJsProbe(PhantomData, PhantomData)
    }
}

impl<T: ?Sized, P> Default for TsIntoJsProbe<T, P> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: TsIntoJs<P> + ?Sized, P> TsIntoJsProbe<T, P> {
    pub fn neon_ts_type_of(&self) -> Cow<'static, str> {
        T::ts_into_js()
    }

    pub fn neon_ts_collect_of(&self, decls: &mut BTreeMap<String, String>) {
        T::ts_into_js_collect(decls);
    }
}

pub trait TsIntoJsBuiltin {
    fn neon_ts_type_of(&self) -> Cow<'static, str>;
    fn neon_ts_collect_of(&self, decls: &mut BTreeMap<String, String>);
}

impl<T: TsIntoJs<Builtin> + ?Sized, P> TsIntoJsBuiltin for TsIntoJsProbe<T, P> {
    fn neon_ts_type_of(&self) -> Cow<'static, str> {
        <T as TsIntoJs<Builtin>>::ts_into_js()
    }

    fn neon_ts_collect_of(&self, decls: &mut BTreeMap<String, String>) {
        <T as TsIntoJs<Builtin>>::ts_into_js_collect(decls);
    }
}

pub trait TsIntoJsFallback {
    fn neon_ts_type_of(&self) -> Cow<'static, str>;
    fn neon_ts_collect_of(&self, decls: &mut BTreeMap<String, String>);
}

impl<T: ?Sized, P> TsIntoJsFallback for &TsIntoJsProbe<T, P> {
    fn neon_ts_type_of(&self) -> Cow<'static, str> {
        "unknown".into()
    }

    fn neon_ts_collect_of(&self, _: &mut BTreeMap<String, String>) {}
}

/// A probe and the suffix to append to its type (`" | undefined"`, say): what
/// the dispatch chain's last step returns.
type Described<Probe> = (Probe, &'static str);

/// The JSON provider an export selected (see
/// [`ProviderProbe`](neon_typescript::ProviderProbe)), which the dispatch
/// chain's last step takes as an argument, to make a probe for that provider.
type Provider<P> = PhantomData<P>;

/// The suffix of a JSON `Option` argument, which also accepts `undefined`
/// (`Json` deserializes it as `None`), after its payload's type.
const OPTION_ARGUMENT: &str = " | null | undefined";

// ——— Shape: the start of every dispatch chain ———

/// The type a dispatch chain starts from, exactly as the user wrote it, carried as a
/// type parameter.
pub struct Shape<T: ?Sized>(PhantomData<T>);

impl<T: ?Sized> Shape<T> {
    pub const fn new() -> Self {
        Shape(PhantomData)
    }
}

impl<T: ?Sized> Default for Shape<T> {
    fn default() -> Self {
        Self::new()
    }
}

// `neon_ts_peel_result`: a returned `Result` is control flow, so only its `Ok` type is
// described. Anything else passes through.

impl<T, E> Shape<Result<T, E>> {
    pub fn neon_ts_peel_result(&self) -> Shape<T> {
        Shape::new()
    }
}

pub trait PeelResultFallback {
    type Unchanged: ?Sized;
    fn neon_ts_peel_result(&self) -> Shape<Self::Unchanged>;
}

impl<T: ?Sized> PeelResultFallback for &Shape<T> {
    type Unchanged = T;
    fn neon_ts_peel_result(&self) -> Shape<T> {
        Shape::new()
    }
}

// `neon_ts_peel_lazy_lock`: an exported `LazyLock<T>` converts through the `T` it
// holds. Anything else passes through.

impl<T, F> Shape<std::sync::LazyLock<T, F>> {
    pub fn neon_ts_peel_lazy_lock(&self) -> Shape<T> {
        Shape::new()
    }
}

pub trait PeelLazyLockFallback {
    type Unchanged: ?Sized;
    fn neon_ts_peel_lazy_lock(&self) -> Shape<Self::Unchanged>;
}

impl<T: ?Sized> PeelLazyLockFallback for &Shape<T> {
    type Unchanged = T;
    fn neon_ts_peel_lazy_lock(&self) -> Shape<T> {
        Shape::new()
    }
}

// `neon_ts_json_param`: a JSON argument is described by its JSON shape, and a JSON
// `Option<T>` argument also accepts `undefined`, so it's `T`'s shape with
// `| null | undefined` (which renders as an optional parameter, `x?: T | null`,
// when it's trailing).

impl<T> Shape<Option<T>> {
    pub fn neon_ts_json_param<P>(&self, _: Provider<P>) -> Described<TsJsonProbe<T, P>> {
        (TsJsonProbe::new(), OPTION_ARGUMENT)
    }
}

pub trait JsonParamFallback {
    type Whole: ?Sized;
    fn neon_ts_json_param<P>(&self, _: Provider<P>) -> Described<TsJsonProbe<Self::Whole, P>>;
}

impl<T: ?Sized> JsonParamFallback for &Shape<T> {
    type Whole = T;
    fn neon_ts_json_param<P>(&self, _: Provider<P>) -> Described<TsJsonProbe<T, P>> {
        (TsJsonProbe::new(), "")
    }
}

// `neon_ts_json_return`: a JSON return is described by its JSON shape. No look-through,
// so no fallback: it applies to every type.

impl<T: ?Sized> Shape<T> {
    pub fn neon_ts_json_return<P>(&self, _: Provider<P>) -> Described<TsJsonProbe<T, P>> {
        (TsJsonProbe::new(), "")
    }
}

// `neon_ts_bare_param`: a bare argument is described by its bare conversion,
// whose impls describe any `Json<Q>` in it with the export's provider. One
// look-through: a `Json<Option<R>>` argument also accepts `undefined` (it
// deserializes as `None`), like a JSON `Option` argument, which its bare
// conversion (`R | null`, the payload's JSON type) doesn't say.

#[cfg(feature = "serde")]
impl<R> Shape<crate::types::extract::Json<Option<R>>> {
    pub fn neon_ts_bare_param<P>(&self, _: Provider<P>) -> Described<TsJsonProbe<R, P>> {
        (TsJsonProbe::new(), OPTION_ARGUMENT)
    }
}

pub trait BareParamFallback {
    type Whole: ?Sized;
    fn neon_ts_bare_param<P>(&self, _: Provider<P>) -> Described<TsFromJsProbe<Self::Whole, P>>;
}

impl<T: ?Sized> BareParamFallback for &Shape<T> {
    type Whole = T;
    fn neon_ts_bare_param<P>(&self, _: Provider<P>) -> Described<TsFromJsProbe<T, P>> {
        (TsFromJsProbe::new(), "")
    }
}

// `neon_ts_bare_return`: a bare return is described by its bare conversion. No
// look-through, so no fallback: it applies to every type.

impl<T: ?Sized> Shape<T> {
    pub fn neon_ts_bare_return<P>(&self, _: Provider<P>) -> Described<TsIntoJsProbe<T, P>> {
        (TsIntoJsProbe::new(), "")
    }
}

/// The fallback traits, which have to be in scope for autoref specialization
/// to find them. The generated code glob-imports this.
pub mod prelude {
    pub use super::{
        BareParamFallback as _, JsonParamFallback as _, PeelLazyLockFallback as _,
        PeelResultFallback as _, TsFromJsBuiltin as _, TsFromJsFallback as _, TsIntoJsBuiltin as _,
        TsIntoJsFallback as _,
    };
    pub use neon_typescript::{BuiltinJson as _, BuiltinProvider as _, TsJsonFallback as _};
}

// The `(&shape)` borrows mirror the generated code, where autoref
// specialization depends on them.
#[cfg(test)]
#[allow(clippy::needless_borrow)]
mod tests {
    use super::prelude::*;
    use super::*;

    /// Run the steps for a bare return, as the generated code does.
    macro_rules! bare_return {
        ($ty:ty) => {{
            let (probe, suffix) =
                (&(&Shape::<$ty>::new()).neon_ts_peel_result()).neon_ts_bare_return(BUILTIN);
            format!("{}{}", (&probe).neon_ts_type_of(), suffix)
        }};
    }

    const BUILTIN: Provider<Builtin> = PhantomData;

    type Aliased = Result<Vec<f64>, String>;

    #[test]
    fn peels_by_type() {
        assert_eq!(bare_return!(f64), "number");
        assert_eq!(bare_return!(Result<f64, String>), "number");
        // The `Ok` type is resolved from the alias, not read from its spelling.
        assert_eq!(bare_return!(Aliased), "globalThis.Float64Array");
    }

    #[test]
    fn const_generic_aliases() {
        type Bytes<const N: usize> = Result<[u8; N], String>;
        const SIZE: usize = 3;
        assert_eq!(bare_return!(Bytes<SIZE>), "globalThis.Uint8Array");
    }

    #[test]
    fn options() {
        let (probe, suffix) = (&Shape::<Option<f64>>::new()).neon_ts_json_param(BUILTIN);
        assert_eq!(
            format!("{}{}", (&probe).neon_ts_type_of(), suffix),
            "number | null | undefined"
        );
        let (probe, suffix) = (&Shape::<Vec<f64>>::new()).neon_ts_json_param(BUILTIN);
        assert_eq!(
            format!("{}{}", (&probe).neon_ts_type_of(), suffix),
            "number[]"
        );
        assert_eq!(bare_return!(Option<f64>), "number | undefined");
    }
}
