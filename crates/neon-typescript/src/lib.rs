//! The `TsJson` trait: Neon's minimal, stable contract for describing the
//! TypeScript type of a Rust value **as serialized to JSON** by serde_json.
//! Deliberately tiny and dependency-free.
//!
//! This is the trait third-party generator adapters (e.g. `neon-ts-rs`)
//! implement. It describes only the JSON boundary (`Json<T>` and
//! `#[neon::export(json)]`); the TypeScript types of Neon's own bare
//! conversions (`TryFromJs` / `TryIntoJs`) are described by separate traits in
//! `neon` itself.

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

// ——— JSON autoref specialization probe ———
//
// This lets macro-generated metadata gracefully handle JSON payload types that
// don't implement `TsJson`. Method resolution is a three-rung ladder tried
// most-specific first (see `doc/typescript.md`):
//
//   Rung 1: inherent method on `TsJsonProbe<T>` (requires `T: TsJson`).
//   Rung 2: an adapter's trait `impl … for TsJsonProbe<T>` (e.g. `neon-ts-rs`'s
//           `TsJsonExt`), only visible when that trait is `use`d in scope.
//   Rung 3: the `TsJsonFallback` trait impl for `&TsJsonProbe<T>`, reached via
//           autoref for all `T`, yielding `"unknown"`.
//
// The probe lives here (not in `neon`) so an adapter crate can hang rung 2 on it.
//
// Usage in macro-generated code:
//   let __probe = TsJsonProbe::<SomeType>(PhantomData);
//   (&__probe).ts_json_of()

/// Compile-time probe for whether a JSON payload type implements `TsJson`.
pub struct TsJsonProbe<T: ?Sized>(pub PhantomData<T>);

// Higher priority: inherent method, available only when T: TsJson
impl<T: TsJson + ?Sized> TsJsonProbe<T> {
    pub fn ts_json_of(&self) -> Cow<'static, str> {
        T::ts_json()
    }

    pub fn ts_json_collect_of(&self, decls: &mut BTreeMap<String, String>) {
        T::ts_json_collect(decls);
    }
}

/// Lower-priority fallback for JSON payload types with no known TypeScript
/// type. Reached via autoref (`(&probe).method()` resolves to `&TsJsonProbe<T>`
/// first, then falls through to `&&TsJsonProbe<T>`, which matches this impl).
pub trait TsJsonFallback {
    fn ts_json_of(&self) -> Cow<'static, str>;
    fn ts_json_collect_of(&self, decls: &mut BTreeMap<String, String>);
}

impl<T: ?Sized> TsJsonFallback for &TsJsonProbe<T> {
    fn ts_json_of(&self) -> Cow<'static, str> {
        "unknown".into()
    }

    fn ts_json_collect_of(&self, _: &mut BTreeMap<String, String>) {}
}

// ——— Result probes ———
//
// A `Result` returned from an export is control flow: the `Err` is thrown and
// only the `Ok` value reaches JavaScript. The runtime recognizes it by type, so
// a `Result` behind an alias (`type ApiResult<T> = Result<T, String>`) is
// peeled too. The macros can only see the spelling, so they ask these probes.

/// Compile-time probe for whether `T` is a `Result`.
pub struct IsResultProbe<T: ?Sized>(pub PhantomData<T>);

impl<T, E> IsResultProbe<Result<T, E>> {
    pub fn is_result(&self) -> bool {
        true
    }
}

/// Fallback for [`IsResultProbe`]: anything else isn't a `Result`.
pub trait IsResultFallback {
    fn is_result(&self) -> bool;
}

impl<T: ?Sized> IsResultFallback for &IsResultProbe<T> {
    fn is_result(&self) -> bool {
        false
    }
}

/// Compile-time probe for whether `R` is `Result<T, _>`, for exactly the given
/// `T`. The macros use it to confirm that a type spelled like `Result<T, E>`
/// really is one with that `Ok` type, not an alias that changes it (`type
/// Result<T> = std::result::Result<Vec<T>, String>`).
pub struct IsResultOkProbe<R: ?Sized, T: ?Sized>(pub PhantomData<R>, pub PhantomData<T>);

impl<T, E> IsResultOkProbe<Result<T, E>, T> {
    pub fn is_result_ok(&self) -> bool {
        true
    }
}

/// Fallback for [`IsResultOkProbe`].
pub trait IsResultOkFallback {
    fn is_result_ok(&self) -> bool;
}

impl<R: ?Sized, T: ?Sized> IsResultOkFallback for &IsResultOkProbe<R, T> {
    fn is_result_ok(&self) -> bool {
        false
    }
}

/// Compile-time probe for whether `O` is `Option<T>`, for exactly the given `T`
/// (see [`IsResultOkProbe`]).
pub struct IsOptionOfProbe<O: ?Sized, T: ?Sized>(pub PhantomData<O>, pub PhantomData<T>);

impl<T> IsOptionOfProbe<Option<T>, T> {
    pub fn is_option_of(&self) -> bool {
        true
    }
}

/// Fallback for [`IsOptionOfProbe`].
pub trait IsOptionOfFallback {
    fn is_option_of(&self) -> bool;
}

impl<O: ?Sized, T: ?Sized> IsOptionOfFallback for &IsOptionOfProbe<O, T> {
    fn is_option_of(&self) -> bool {
        false
    }
}

/// Compile-time probe for whether `T` is an `Option`. A JSON `Option` argument
/// also accepts `undefined` (see `neon`'s `Json` extractor), which the macros
/// declare; this finds an `Option` behind an alias.
pub struct IsOptionProbe<T: ?Sized>(pub PhantomData<T>);

impl<T> IsOptionProbe<Option<T>> {
    pub fn is_option(&self) -> bool {
        true
    }
}

/// Fallback for [`IsOptionProbe`]: anything else isn't an `Option`.
pub trait IsOptionFallback {
    fn is_option(&self) -> bool;
}

impl<T: ?Sized> IsOptionFallback for &IsOptionProbe<T> {
    fn is_option(&self) -> bool {
        false
    }
}

/// The JSON type of a `Result`'s `Ok` type: the same three rungs as
/// [`TsJsonProbe`] (`TsJson`, then an adapter, then `unknown`), applied to `T`
/// in `Result<T, E>`. Used for a returned `Result` the macros can't peel by
/// name; for anything other than a `Result`, it's `unknown`.
pub struct TsJsonOkProbe<R: ?Sized>(pub PhantomData<R>);

impl<T: TsJson, E> TsJsonOkProbe<Result<T, E>> {
    pub fn ts_json_of(&self) -> Cow<'static, str> {
        T::ts_json()
    }

    pub fn ts_json_collect_of(&self, decls: &mut BTreeMap<String, String>) {
        T::ts_json_collect(decls);
    }
}

impl<R: ?Sized> TsJsonFallback for &TsJsonOkProbe<R> {
    fn ts_json_of(&self) -> Cow<'static, str> {
        "unknown".into()
    }

    fn ts_json_collect_of(&self, _: &mut BTreeMap<String, String>) {}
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
        let probe = TsJsonProbe::<NoImpl>(PhantomData);
        assert_eq!((&probe).ts_json_of(), "unknown");
        let probe = TsJsonProbe::<f64>(PhantomData);
        assert_eq!((&probe).ts_json_of(), "number");
    }
}
