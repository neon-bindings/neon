//! ts-rs adapter for Neon: lets Neon declare the data types an addon
//! exchanges as JSON, using the TypeScript that ts-rs generates for them.
//!
//! ts-rs describes your type in TypeScript, using its `TS` trait. Neon
//! generates one declaration file (`.d.ts`) for all your exports, and
//! [`DTS`](macro@DTS) is how it asks each type for its part of
//! that file. Derive both on every type you exchange as JSON, and import the
//! [`prelude`] in each module that uses them:
//!
//! ```ignore
//! use neon_ts_rs::prelude::*;
//!
//! #[derive(serde::Serialize, serde::Deserialize, TS, DTS)]
//! struct Options { limit: u32 }
//!
//! #[neon::export]
//! fn search(query: String, options: Option<Json<Options>>) -> Json<Vec<String>> { /* … */ }
//! ```
//!
//! Neon can declare the type wherever it appears, including nested inside
//! another Neon conversion, such as one side of an `Either`, as long as the
//! exporting module imports the prelude (see [`UseTsRs`]). So can a type you
//! can't derive on, such as one from another crate, if it implements `TS`.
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
//! #[derive(serde::Serialize, ts_rs::TS, neon_ts_rs::DTS)]
//! struct Hit {
//!     #[serde(skip_serializing_if = "Option::is_none", default)]
//!     score: Option<f64>,
//! }
//! ```

use std::any::TypeId;
use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};
use std::marker::PhantomData;

use neon_typescript::JsonProvider;

use ts_rs::{Config, TypeVisitor, TS};

pub use neon_ts_rs_macros::DTS;

/// Everything a module needs to give its exports TypeScript types through
/// ts-rs, in one import:
///
/// ```ignore
/// use neon_ts_rs::prelude::*;
///
/// #[derive(serde::Serialize, TS, DTS)]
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
/// - The [`DTS`](macro@DTS) derive, which lets Neon include them
///   in the declaration file it generates.
/// - [`UseTsRs`], anonymously, which lets Neon declare any type that
///   implements `TS` (such as one from another crate), wherever it's
///   exchanged as JSON.
pub mod prelude {
    pub use crate::UseTsRs as _;
    pub use crate::DTS;
    pub use ts_rs::TS;
}

/// Implementation detail for the `DTS` derive. Re-exports the paths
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

/// The ts-rs JSON provider: describes any type that implements `ts_rs::TS`,
/// wherever it's exchanged as JSON, including in a `Json<T>` nested inside
/// another Neon conversion (one side of an `Either`, say).
///
/// You never name it: importing [`UseTsRs`] (which the [`prelude`] does)
/// selects it for the module's exports.
pub enum TsRs {}

impl<T: TS + 'static + ?Sized> JsonProvider<T> for TsRs {
    fn ts_json() -> Cow<'static, str> {
        ts_json::<T>()
    }

    fn ts_json_collect(decls: &mut BTreeMap<String, String>) {
        ts_json_collect::<T>(decls)
    }
}

/// Lets Neon describe **any ts-rs type exchanged as JSON**, through ts-rs.
/// That includes your own types (with just `#[derive(TS)]`) and types from
/// other crates (e.g. [`IndexMap`](https://docs.rs/indexmap)), which can't
/// carry a derive you didn't write.
///
/// It's included in the [`prelude`], which is the usual way to bring it in. On
/// its own:
///
/// ```ignore
/// use neon_ts_rs::UseTsRs as _;   // once per module with exports
/// ```
///
/// You never call its methods: the import alone selects the [`TsRs`]
/// provider for the module's exports. Without it, a type that only implements
/// `ts_rs::TS` is declared `unknown`. Its reach is exactly what ts-rs
/// supports: a foreign type ts-rs doesn't implement is still `unknown`.
pub trait UseTsRs {
    fn neon_ts_provider(&self) -> PhantomData<TsRs>;
}

// Mechanism (maintainers): this is the adapter's rung of the provider probe,
// `neon_typescript::ProviderProbe`. Implemented for the bare probe, it's one
// autoref closer than Neon's `Builtin` fallback, so it wins wherever it's in
// scope. Invisible unless imported.
impl UseTsRs for neon_typescript::ProviderProbe {
    fn neon_ts_provider(&self) -> PhantomData<TsRs> {
        PhantomData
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
