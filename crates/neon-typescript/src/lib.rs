//! Neon's minimal, stable contract for describing the TypeScript type of a
//! Rust value **as serialized to JSON** by serde_json. Deliberately tiny and
//! dependency-free.
//!
//! [`TsJson`] describes the standard library's types. A third-party type
//! generator's adapter (e.g. `neon-ts-rs`) defines a [`JsonProvider`]
//! instead, which describes every type its generator does. Both describe only
//! the JSON boundary (`Json<T>` and `#[neon::export(json)]`); the TypeScript
//! types of Neon's own bare conversions (`TryFromJs` / `TryIntoJs`) are
//! described by separate traits in `neon` itself.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::Hash;
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::Arc;

/// A Rust type whose serde_json serialization has a known TypeScript type.
pub trait TsJson {
    /// The TypeScript type *expression* for this type's JSON representation
    /// (e.g. `"number"`, `"string[]"`, `"SearchResult"`).
    fn ts_json() -> Cow<'static, str>;

    /// An optional top-level declaration this type needs (an interface or type
    /// alias). `None` for primitives.
    fn ts_json_decl() -> Option<Cow<'static, str>> {
        None
    }

    /// Add this type's own declaration plus its transitive declarations to
    /// `decls`, keyed by name. Composite types override this to also collect
    /// from their component types. Add each declaration with [`insert_decl`],
    /// so two different types with the same name are reported rather than
    /// silently merged.
    fn ts_json_collect(decls: &mut BTreeMap<String, String>) {
        if let Some(d) = Self::ts_json_decl() {
            insert_decl(decls, Self::ts_json().into_owned(), d.into_owned());
        }
    }
}

/// Add the declaration `decl`, named `name`, to `decls`.
///
/// The same declaration added twice (the same type reached from two places)
/// is kept once. A *different* declaration under a name that's already taken
/// means two different types have the same TypeScript name; keeping either
/// would silently mistype every use of the other, so the conflict is recorded
/// and Neon reports it when it generates the declarations.
pub fn insert_decl(decls: &mut BTreeMap<String, String>, name: String, decl: String) {
    match decls.get(&name) {
        None => {
            decls.insert(name, decl);
        }
        Some(existing) if *existing == decl => {}
        Some(existing) => {
            let existing = existing.clone();
            let conflict = decls
                .entry(format!("{CONFLICT_PREFIX}{name}"))
                .or_insert(existing);
            if !conflict.split(CONFLICT_SEPARATOR).any(|d| d == decl) {
                conflict.push(CONFLICT_SEPARATOR);
                conflict.push_str(&decl);
            }
        }
    }
}

/// Implementation detail of [`insert_decl`]: conflicting declarations of
/// `name` are recorded under `CONFLICT_PREFIX` + `name` (which can't be a
/// TypeScript name), separated by `CONFLICT_SEPARATOR`.
#[doc(hidden)]
pub const CONFLICT_PREFIX: &str = "!conflict:";

#[doc(hidden)]
pub const CONFLICT_SEPARATOR: char = '\0';

/// The array type of `inner`, parenthesizing a compound element type:
/// `(Foo | Bar)[]`, not `Foo | Bar[]`, which means something else.
pub fn array_of(inner: &str) -> String {
    if is_compound(inner) {
        format!("({inner})[]")
    } else {
        format!("{inner}[]")
    }
}

/// Whether a type expression has an operator at its top level (a union,
/// intersection, function type, `keyof`, …), so it needs parentheses before
/// a postfix `[]`. Brackets and string literals are skipped over, and the `>`
/// of a function type's `=>` doesn't close a bracket.
fn is_compound(ty: &str) -> bool {
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    let mut prev = '\0';
    for c in ty.trim().chars() {
        match quote {
            Some(q) => {
                if c == q && prev != '\\' {
                    quote = None;
                }
            }
            None => match c {
                '"' | '\'' | '`' => quote = Some(c),
                '(' | '[' | '{' | '<' => depth += 1,
                '>' if prev == '=' => {}
                ')' | ']' | '}' | '>' => depth = depth.saturating_sub(1),
                '|' | '&' if depth == 0 => return true,
                c if c.is_whitespace() && depth == 0 => return true,
                _ => {}
            },
        }
        prev = c;
    }
    false
}

// ——— JSON providers ———

/// A source of TypeScript types for JSON payloads: `P: JsonProvider<T>` means
/// provider `P` can describe `T` as serialized by serde_json.
///
/// Neon's own provider is [`Builtin`], which describes the types that
/// implement [`TsJson`] (the standard library's). A type-generator adapter
/// (e.g. `neon-ts-rs`) defines a provider of its own, implemented for every
/// type its generator describes. Because the provider is a type the adapter
/// owns, the orphan rule lets it write the blanket impl
/// (`impl<T: ts_rs::TS> JsonProvider<T> for TsRs`) that it couldn't write for
/// `TsJson` itself.
///
/// The provider is a type parameter of Neon's bare-conversion traits
/// (`TsFromJs<P>`, `TsIntoJs<P>`), so that a `Json<T>` nested inside another
/// conversion (one side of an `Either`, say) is described by the provider the
/// export selected (see [`ProviderProbe`]).
pub trait JsonProvider<T: ?Sized> {
    /// The TypeScript type expression for `T`'s JSON representation.
    fn ts_json() -> Cow<'static, str>;

    /// Add the declarations `T`'s type expression refers to.
    fn ts_json_collect(_decls: &mut BTreeMap<String, String>) {}
}

/// Neon's built-in JSON provider: describes the types that implement
/// [`TsJson`].
pub enum Builtin {}

impl<T: TsJson + ?Sized> JsonProvider<T> for Builtin {
    fn ts_json() -> Cow<'static, str> {
        T::ts_json()
    }

    fn ts_json_collect(decls: &mut BTreeMap<String, String>) {
        T::ts_json_collect(decls)
    }
}

// ——— Choosing the provider ———
//
// An export uses the provider of the adapter its module imports, or `Builtin`
// if it imports none. The macro can't name the adapter's provider (it doesn't
// know there is one), so it asks, with autoref specialization:
//
//   let __provider = (&ProviderProbe).neon_ts_provider();
//
//   Rung 1: an adapter's trait `impl … for ProviderProbe` (e.g. `neon-ts-rs`'s
//           `SelectTsRs`), only visible when that trait is `use`d in scope.
//   Rung 2: the `BuiltinProvider` trait impl for `&ProviderProbe`, reached via
//           autoref, yielding `Builtin`.
//
// The result is a `PhantomData<P>`, which the dispatch chain's last step takes
// as an argument, so its probe is a probe for provider `P`. (Two adapters'
// traits in scope at once make the call ambiguous, a compile error, rather
// than silently picking one.)

/// Asks which JSON provider is in scope at an export (see [`JsonProvider`]).
pub struct ProviderProbe;

/// The provider when no adapter's is in scope: [`Builtin`].
pub trait BuiltinProvider {
    fn neon_ts_provider(&self) -> PhantomData<Builtin>;
}

impl BuiltinProvider for &ProviderProbe {
    fn neon_ts_provider(&self) -> PhantomData<Builtin> {
        PhantomData
    }
}

// ——— JSON autoref specialization probe ———
//
// This lets macro-generated metadata gracefully handle JSON payload types that
// no provider describes. Method resolution is a three-rung ladder tried
// most-specific first (see `doc/typescript/04-generation.md`):
//
//   Rung 1: inherent method on `TsJsonProbe<T, P>` (requires
//           `P: JsonProvider<T>`), where `P` is the export's provider.
//   Rung 2: the `BuiltinJson` trait impl for `TsJsonProbe<T, P>` (requires
//           `T: TsJson`), so importing an adapter never loses a type Neon
//           could describe without it.
//   Rung 3: the `TsJsonFallback` trait impl for `&TsJsonProbe<T, P>`, reached
//           via autoref for all `T`, yielding `"unknown"`.
//
// The provider comes first, so a type is spelled the same way whether it's the
// whole JSON value or nested inside another conversion, where only the
// provider is consulted (see `JsonProvider`).
//
// Usage in macro-generated code:
//   let __probe = TsJsonProbe::<SomeType, Provider>::new();
//   (&__probe).neon_ts_type_of()

/// Compile-time probe for how to describe the JSON payload type `T`, at an
/// export whose provider is `P`.
pub struct TsJsonProbe<T: ?Sized, P = Builtin>(PhantomData<P>, PhantomData<T>);

impl<T: ?Sized, P> TsJsonProbe<T, P> {
    pub const fn new() -> Self {
        TsJsonProbe(PhantomData, PhantomData)
    }
}

impl<T: ?Sized, P> Default for TsJsonProbe<T, P> {
    fn default() -> Self {
        Self::new()
    }
}

// Highest priority: inherent method, available only when P: JsonProvider<T>
impl<T: ?Sized, P: JsonProvider<T>> TsJsonProbe<T, P> {
    pub fn neon_ts_type_of(&self) -> Cow<'static, str> {
        P::ts_json()
    }

    pub fn neon_ts_collect_of(&self, decls: &mut BTreeMap<String, String>) {
        P::ts_json_collect(decls);
    }
}

/// The JSON probe's second rung: Neon's built-in [`TsJson`] describes `T`.
pub trait BuiltinJson {
    fn neon_ts_type_of(&self) -> Cow<'static, str>;
    fn neon_ts_collect_of(&self, decls: &mut BTreeMap<String, String>);
}

impl<T: TsJson + ?Sized, P> BuiltinJson for TsJsonProbe<T, P> {
    fn neon_ts_type_of(&self) -> Cow<'static, str> {
        T::ts_json()
    }

    fn neon_ts_collect_of(&self, decls: &mut BTreeMap<String, String>) {
        T::ts_json_collect(decls);
    }
}

/// Lower-priority fallback for JSON payload types with no known TypeScript
/// type. Reached via autoref (`(&probe).method()` resolves to `&TsJsonProbe<T>`
/// first, then falls through to `&&TsJsonProbe<T>`, which matches this impl).
pub trait TsJsonFallback {
    fn neon_ts_type_of(&self) -> Cow<'static, str>;
    fn neon_ts_collect_of(&self, decls: &mut BTreeMap<String, String>);
}

impl<T: ?Sized, P> TsJsonFallback for &TsJsonProbe<T, P> {
    fn neon_ts_type_of(&self) -> Cow<'static, str> {
        "unknown".into()
    }

    fn neon_ts_collect_of(&self, _: &mut BTreeMap<String, String>) {}
}

// ——— Primitive impls ———

macro_rules! ts_primitive {
    ($ty:ty, $ts:literal) => {
        impl TsJson for $ty {
            fn ts_json() -> Cow<'static, str> {
                $ts.into()
            }
        }
    };
}

// serde_json emits every Rust number type (including 64-bit integers) as a
// JSON number.
ts_primitive!(f64, "number");
ts_primitive!(f32, "number");
ts_primitive!(i64, "number");
ts_primitive!(i32, "number");
ts_primitive!(i16, "number");
ts_primitive!(i8, "number");
ts_primitive!(isize, "number");
ts_primitive!(u64, "number");
ts_primitive!(u32, "number");
ts_primitive!(u16, "number");
ts_primitive!(u8, "number");
ts_primitive!(usize, "number");
ts_primitive!(String, "string");
ts_primitive!(str, "string");
ts_primitive!(bool, "boolean");
// serde_json serializes `()` as `null`.
ts_primitive!((), "null");

// ——— Wrapper impls ———

// serde_json serializes `None` as a present `null`.
impl<T: TsJson> TsJson for Option<T> {
    fn ts_json() -> Cow<'static, str> {
        format!("{} | null", T::ts_json()).into()
    }

    fn ts_json_collect(decls: &mut BTreeMap<String, String>) {
        T::ts_json_collect(decls);
    }
}

impl<T: TsJson> TsJson for Vec<T> {
    fn ts_json() -> Cow<'static, str> {
        array_of(&T::ts_json()).into()
    }

    fn ts_json_collect(decls: &mut BTreeMap<String, String>) {
        T::ts_json_collect(decls);
    }
}

// serde serializes a slice (e.g. a `&[T]` static) as an array.
impl<T: TsJson> TsJson for [T] {
    fn ts_json() -> Cow<'static, str> {
        array_of(&T::ts_json()).into()
    }

    fn ts_json_collect(decls: &mut BTreeMap<String, String>) {
        T::ts_json_collect(decls);
    }
}

impl<T: TsJson + Eq + Hash> TsJson for HashSet<T> {
    fn ts_json() -> Cow<'static, str> {
        Vec::<T>::ts_json()
    }

    fn ts_json_collect(decls: &mut BTreeMap<String, String>) {
        T::ts_json_collect(decls);
    }
}

impl<T: TsJson + Ord> TsJson for BTreeSet<T> {
    fn ts_json() -> Cow<'static, str> {
        Vec::<T>::ts_json()
    }

    fn ts_json_collect(decls: &mut BTreeMap<String, String>) {
        T::ts_json_collect(decls);
    }
}

// (`globalThis.Record`, so a declaration named `Record` can't capture it; Neon's
// generator writes it as plain `Record` when nothing shadows it.)
//
// Maps serialize to JSON objects whose keys are *always* strings, regardless of
// the Rust key type `K` (serde stringifies keys, and JSON has no other kind of
// object key). So the observable TypeScript shape is always `Record<string, V>`.
// We deliberately ignore `K` here: describing a `HashMap<u32, V>` as
// `Record<number, V>` would be misleading (the runtime keys are strings), and
// non-primitive `K` would produce invalid TypeScript (`Record` keys must be
// `string | number | symbol`).
impl<K: TsJson, V: TsJson> TsJson for HashMap<K, V> {
    fn ts_json() -> Cow<'static, str> {
        format!("globalThis.Record<string, {}>", V::ts_json()).into()
    }

    fn ts_json_collect(decls: &mut BTreeMap<String, String>) {
        V::ts_json_collect(decls);
    }
}

impl<K: TsJson + Ord, V: TsJson> TsJson for BTreeMap<K, V> {
    fn ts_json() -> Cow<'static, str> {
        format!("globalThis.Record<string, {}>", V::ts_json()).into()
    }

    fn ts_json_collect(decls: &mut BTreeMap<String, String>) {
        V::ts_json_collect(decls);
    }
}

// As *data* inside a JSON payload, serde serializes `Result` as an externally
// tagged enum. (A `Result` *returned* from an export is control flow, not data:
// the macro peels it before consulting this trait, because the `Err` is thrown.)
impl<T: TsJson, E: TsJson> TsJson for Result<T, E> {
    fn ts_json() -> Cow<'static, str> {
        // Each variant excludes the other's key: TypeScript's excess-property
        // check allows a property that's in any member of a union, so
        // `{ Ok: 1, Err: "x" }` would otherwise match, though serde rejects it.
        format!(
            "{{ Ok: {}; Err?: never }} | {{ Err: {}; Ok?: never }}",
            T::ts_json(),
            E::ts_json()
        )
        .into()
    }

    fn ts_json_collect(decls: &mut BTreeMap<String, String>) {
        T::ts_json_collect(decls);
        E::ts_json_collect(decls);
    }
}

// serde serializes these wrappers transparently, as their inner value. (`Arc`
// and `Rc` require serde's `rc` feature.)
macro_rules! ts_transparent {
    ($($ty:ty),* $(,)?) => {$(
        impl<T: TsJson + ?Sized> TsJson for $ty {
            fn ts_json() -> Cow<'static, str> {
                T::ts_json()
            }

            fn ts_json_collect(decls: &mut BTreeMap<String, String>) {
                T::ts_json_collect(decls);
            }
        }
    )*};
}

// `?Sized`, so unsized payloads like `Box<str>` and `Arc<[T]>` are covered.
ts_transparent!(Box<T>, Arc<T>, Rc<T>, RefCell<T>);

// ——— References ———

impl<T: TsJson + ?Sized> TsJson for &T {
    fn ts_json() -> Cow<'static, str> {
        T::ts_json()
    }

    fn ts_json_collect(decls: &mut BTreeMap<String, String>) {
        T::ts_json_collect(decls);
    }
}

impl<T: TsJson + ?Sized> TsJson for &mut T {
    fn ts_json() -> Cow<'static, str> {
        T::ts_json()
    }

    fn ts_json_collect(decls: &mut BTreeMap<String, String>) {
        T::ts_json_collect(decls);
    }
}

// ——— Tuples ———

impl<A: TsJson, B: TsJson> TsJson for (A, B) {
    fn ts_json() -> Cow<'static, str> {
        format!("[{}, {}]", A::ts_json(), B::ts_json()).into()
    }

    fn ts_json_collect(decls: &mut BTreeMap<String, String>) {
        A::ts_json_collect(decls);
        B::ts_json_collect(decls);
    }
}

impl<A: TsJson, B: TsJson, C: TsJson> TsJson for (A, B, C) {
    fn ts_json() -> Cow<'static, str> {
        format!("[{}, {}, {}]", A::ts_json(), B::ts_json(), C::ts_json()).into()
    }

    fn ts_json_collect(decls: &mut BTreeMap<String, String>) {
        A::ts_json_collect(decls);
        B::ts_json_collect(decls);
        C::ts_json_collect(decls);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn array_of_parenthesizes_compound_types() {
        assert_eq!(array_of("number"), "number[]");
        assert_eq!(array_of("Array<A | B>"), "Array<A | B>[]");
        assert_eq!(array_of("{ a: number }"), "{ a: number }[]");
        assert_eq!(array_of("\"a | b\""), "\"a | b\"[]");
        assert_eq!(array_of("A | B"), "(A | B)[]");
        assert_eq!(array_of("A|B"), "(A|B)[]");
        assert_eq!(array_of("A & B"), "(A & B)[]");
        assert_eq!(array_of("(a: number) => void"), "((a: number) => void)[]");
        assert_eq!(array_of("keyof T"), "(keyof T)[]");
    }

    #[test]
    fn insert_decl_records_conflicts() {
        let mut decls = BTreeMap::new();
        insert_decl(&mut decls, "A".into(), "type A = 1;".into());
        // The same declaration again is kept once.
        insert_decl(&mut decls, "A".into(), "type A = 1;".into());
        assert_eq!(decls.len(), 1);

        // A different one is recorded as a conflict, each version once.
        insert_decl(&mut decls, "A".into(), "type A = 2;".into());
        insert_decl(&mut decls, "A".into(), "type A = 2;".into());
        assert_eq!(decls["A"], "type A = 1;");
        assert_eq!(
            decls[&format!("{CONFLICT_PREFIX}A")],
            format!("type A = 1;{CONFLICT_SEPARATOR}type A = 2;")
        );
    }

    #[test]
    fn primitives() {
        assert_eq!(f64::ts_json(), "number");
        assert_eq!(u8::ts_json(), "number");
        assert_eq!(i64::ts_json(), "number");
        assert_eq!(String::ts_json(), "string");
        assert_eq!(<&str>::ts_json(), "string");
        assert_eq!(<&[&str]>::ts_json(), "string[]");
        assert_eq!(bool::ts_json(), "boolean");
    }

    #[test]
    fn unit_is_null() {
        assert_eq!(<()>::ts_json(), "null");
    }

    #[test]
    fn option_maps_to_null_union() {
        assert_eq!(<Option<f64>>::ts_json(), "number | null");
    }

    #[test]
    fn vec_and_sets() {
        assert_eq!(<Vec<String>>::ts_json(), "string[]");
        assert_eq!(<HashSet<u32>>::ts_json(), "number[]");
        assert_eq!(<BTreeSet<bool>>::ts_json(), "boolean[]");
        // Union inner types get wrapped in parens.
        assert_eq!(<Vec<Option<f64>>>::ts_json(), "(number | null)[]");
    }

    #[test]
    fn maps_ignore_key_type() {
        assert_eq!(
            <HashMap<String, f64>>::ts_json(),
            "globalThis.Record<string, number>"
        );
        assert_eq!(
            <HashMap<u32, f64>>::ts_json(),
            "globalThis.Record<string, number>"
        );
        assert_eq!(
            <BTreeMap<String, String>>::ts_json(),
            "globalThis.Record<string, string>"
        );
    }

    #[test]
    fn tuples() {
        assert_eq!(<(f64, String)>::ts_json(), "[number, string]");
        assert_eq!(
            <(f64, String, bool)>::ts_json(),
            "[number, string, boolean]"
        );
    }

    #[test]
    fn result_as_data_is_externally_tagged() {
        assert_eq!(
            <Result<String, u32>>::ts_json(),
            "{ Ok: string; Err?: never } | { Err: number; Ok?: never }"
        );
    }

    #[test]
    fn transparent_wrappers_delegate() {
        assert_eq!(<Box<f64>>::ts_json(), "number");
        assert_eq!(<Arc<String>>::ts_json(), "string");
        assert_eq!(<Rc<Vec<u32>>>::ts_json(), "number[]");
        assert_eq!(<RefCell<bool>>::ts_json(), "boolean");
        assert_eq!(<&f64>::ts_json(), "number");
        assert_eq!(<&mut String>::ts_json(), "string");
    }

    // The `(&probe)` borrow mirrors the macro-emitted call shape.
    #[allow(clippy::needless_borrow)]
    #[test]
    fn probe_falls_back_to_unknown() {
        struct NoImpl;
        let probe = TsJsonProbe::<NoImpl>::new();
        assert_eq!((&probe).neon_ts_type_of(), "unknown");
        let probe = TsJsonProbe::<f64>::new();
        assert_eq!((&probe).neon_ts_type_of(), "number");
    }
}
