//! ts-rs adapter for Neon: lets Neon declare the data types an addon
//! exchanges as JSON, using the TypeScript that ts-rs generates for them.
//!
//! ts-rs describes your type in TypeScript, using its `TS` trait. Neon
//! generates one declaration file (`.d.ts`) for all your exports, and
//! [`TsDeclare`](macro@TsDeclare) is how it asks each type for its part of
//! that file. Derive both on every type you exchange as JSON, and import the
//! [`prelude`] in each module that uses them:
//!
//! ```ignore
//! use neon_ts_rs::prelude::*;
//!
//! #[derive(serde::Serialize, serde::Deserialize, TS, TsDeclare)]
//! struct Options { limit: u32 }
//!
//! #[neon::export]
//! fn search(query: String, options: Option<Json<Options>>) -> Json<Vec<String>> { /* … */ }
//! ```
//!
//! With both derives, Neon can declare the type wherever it appears, including
//! nested inside another Neon conversion, such as one side of an `Either`.
//!
//! A type you can't derive on, such as one from another crate, is still
//! declared through ts-rs if it implements `TS`, whenever the whole value is
//! JSON (`Json<T>`, `Option<Json<T>>`, or `#[neon::export(json)]`), as long as
//! the exporting module imports the prelude (see [`TsJsonExt`]). Nested inside
//! another Neon conversion, it's `unknown`.
//!
//! # Pitfall: `skip_serializing_if` without `default`
//!
//! ts-rs leaves a field with only `#[serde(skip_serializing_if = "...")]`
//! *required* in its output, but serde_json omits the key, so a returned
//! object can lack a field its declaration says is present. Add
//! `#[serde(default)]` (declared `field?: T | null`) or `#[ts(optional)]`
//! (declared `field?: T`) alongside it:
//!
//! ```ignore
//! #[derive(serde::Serialize, ts_rs::TS, neon_ts_rs::TsDeclare)]
//! struct Hit {
//!     #[serde(skip_serializing_if = "Option::is_none", default)]
//!     score: Option<f64>,
//! }
//! ```

use std::any::TypeId;
use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};

use ts_rs::{Config, TypeVisitor, TS};

pub use neon_ts_rs_macros::TsDeclare;

/// Everything a module needs to give its exports TypeScript types through
/// ts-rs, in one import:
///
/// ```ignore
/// use neon_ts_rs::prelude::*;
///
/// #[derive(serde::Serialize, TS, TsDeclare)]
/// struct SearchHit {
///     id: u32,
///     score: f64,
/// }
///
/// #[neon::export(json)]
/// fn search(query: String) -> Vec<SearchHit> { /* … */ }
/// ```
///
/// It brings in:
///
/// - ts-rs's `TS` derive, which describes your types in TypeScript.
/// - The [`TsDeclare`](macro@TsDeclare) derive, which lets Neon include them
///   in the declaration file it generates.
/// - [`TsJsonExt`], anonymously, which lets Neon declare a type that only
///   implements `TS` (such as one from another crate) when the whole value is
///   JSON (`Json<T>`, `Option<Json<T>>`, or `#[neon::export(json)]`).
pub mod prelude {
    pub use crate::TsDeclare;
    pub use crate::TsJsonExt as _;
    pub use ts_rs::TS;
}

/// Implementation detail for the `TsDeclare` derive. Re-exports the paths
/// the generated impl references, so a consumer only needs `neon-ts-rs` (and
/// `ts-rs`) in scope — never a direct dependency on `neon-typescript`.
/// Not public API; do not use directly.
#[doc(hidden)]
pub mod __private {
    pub use neon_typescript::TsJson;
}

fn cfg() -> Config {
    // ts-rs defaults u64/i64 to `bigint`, but serde_json emits JSON numbers,
    // so map large ints to `number` to match the JSON boundary.
    Config::default().with_large_int("number")
}

/// Lets Neon describe **any ts-rs type in a JSON position**: the payload of a
/// `Json<T>` or `Option<Json<T>>` argument or return value, or of a
/// `#[neon::export(json)]` function. That includes your own types (with just
/// `#[derive(TS)]`) and types from other crates (e.g.
/// [`IndexMap`](https://docs.rs/indexmap)), which can't carry a derive you
/// didn't write.
///
/// It's included in the [`prelude`], which is the usual way to bring it in. On
/// its own:
///
/// ```ignore
/// use neon_ts_rs::TsJsonExt as _;   // once per module with exports
/// ```
///
/// You never call its methods: the import alone turns the coverage on. Without
/// it, a type that only implements `ts_rs::TS` is declared `unknown`. Its reach
/// is exactly what ts-rs supports: a foreign type ts-rs doesn't implement is
/// still `unknown`.
pub trait TsJsonExt {
    fn neon_ts_type_of(&self) -> Cow<'static, str>;
    fn neon_ts_collect_of(&self, decls: &mut BTreeMap<String, String>);
}

// Mechanism (maintainers): this is the ts-rs tier of the JSON type probe in
// `neon_typescript::TsJsonProbe`. Implemented for the *bare* probe (`Self =
// TsJsonProbe<T>`), it shares the same method-resolution candidate as the
// probe's inherent `TsJson` method, so a native `TsJson` impl still wins and
// this only catches genuinely-foreign payloads. Invisible unless imported.
impl<T: TS + 'static + ?Sized> TsJsonExt for neon_typescript::TsJsonProbe<T> {
    fn neon_ts_type_of(&self) -> Cow<'static, str> {
        ts_json::<T>()
    }

    fn neon_ts_collect_of(&self, decls: &mut BTreeMap<String, String>) {
        ts_json_collect::<T>(decls)
    }
}

/// The TypeScript type expression for `T` (e.g. `SearchResult`, `Array<string>`).
pub fn ts_json<T: TS + 'static + ?Sized>() -> Cow<'static, str> {
    Cow::Owned(<T as TS>::name(&cfg()))
}

/// Collect `T`'s declaration plus its transitive declarations into `decls`,
/// keyed by name, as a FLAT set (Neon's model), using ts-rs's TypeVisitor.
pub fn ts_json_collect<T: TS + 'static + ?Sized>(decls: &mut BTreeMap<String, String>) {
    struct Collector<'a> {
        cfg: Config,
        decls: &'a mut BTreeMap<String, String>,
        // Every type already walked, by `TypeId`. This must cover inline types
        // (`Vec<T>`, `Option<T>`, …) too, not just declared ones: ts-rs's
        // wrapper impls forward `visit_dependencies` straight to the inner type
        // without going through `visit`, so a recursive type like
        // `struct Tree { children: Vec<Tree> }` only passes back through
        // `visit` at the `Vec<Tree>` field. Keying on `TypeId` (rather than the
        // declaration name) also walks each generic instantiation separately,
        // so `Pair<A, B>` and `Pair<C, D>` both contribute their arguments.
        seen: HashSet<TypeId>,
    }
    impl TypeVisitor for Collector<'_> {
        fn visit<U: TS + 'static + ?Sized>(&mut self) {
            if !self.seen.insert(TypeId::of::<U>()) {
                return;
            }
            // Inline types (primitives, Vec, Option, maps, …) have no
            // output_path; don't declare them, but recurse to reach named types
            // inside. For maps and similar containers, the value/key types are
            // reached only through `visit_generics` (ts-rs's `visit_dependencies`
            // for e.g. `HashMap<K, V>` recurses into `V`'s *dependencies* but
            // never visits `V` itself), so we traverse both. This matters when
            // such a container is the *outermost* type of a JSON payload: there
            // is no enclosing derived type to register the value type for us.
            if <U as TS>::output_path().is_some() {
                neon_typescript::insert_decl(
                    self.decls,
                    <U as TS>::ident(&self.cfg),
                    <U as TS>::decl(&self.cfg),
                );
            }
            <U as TS>::visit_dependencies(self);
            <U as TS>::visit_generics(self);
        }
    }
    let mut c = Collector {
        cfg: cfg(),
        decls,
        seen: HashSet::new(),
    };
    TypeVisitor::visit::<T>(&mut c);
}
