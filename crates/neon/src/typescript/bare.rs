//! Neon's TypeScript descriptions of its bare conversions: the traits
//! [`TsFromJs`] and [`TsIntoJs`], and their implementations for every type
//! `TryFromJs` and `TryIntoJs` support.
//!
//! Internal mechanism: the module is private to the crate, and the macros
//! reach the traits through re-exports in the hidden `macro_internal` module.
//! (The per-type descriptions are listed for users in
//! `doc/typescript/05-conversion-reference.md`.)

use std::borrow::Cow;
use std::cell::{Ref, RefCell, RefMut};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use either::Either;
use neon_typescript::{array_of, Builtin};

use super::{single_quoted, BRAND_OWNER_ID_SEPARATOR, BRAND_OWNER_PREFIX};
use crate::handle::{Handle, Root};
use crate::object::Object;
use crate::types::buffer::Binary;
use crate::types::extract::{Array, ArrayBuffer, Boxed, Buffer};
use crate::types::{JsBox, JsTypedArray, Value};
use crate::types_impl::extract::private::Sealed;

#[cfg(feature = "serde")]
use crate::types::extract::Json;

// ——— Bare conversion traits ———

/// The TypeScript type of the JavaScript values accepted by a type's
/// [`TryFromJs`](crate::types::extract::TryFromJs) conversion (a bare argument).
///
/// Sealed: every bare conversion is defined by Neon, so Neon provides the
/// TypeScript type for each of them.
///
/// `P` is the export's JSON provider (see
/// [`JsonProvider`](neon_typescript::JsonProvider)), which describes a
/// `Json<T>` nested inside the type. Every other impl ignores it. It defaults
/// to Neon's [`Builtin`] provider, so `<T as TsFromJs>` describes `T` the way
/// an export without a type generator's adapter does.
pub trait TsFromJs<P = Builtin>: Sealed {
    /// The TypeScript type expression for the accepted values.
    fn ts_from_js() -> Cow<'static, str>;

    /// Collect any declarations the type expression refers to.
    fn ts_from_js_collect(_decls: &mut BTreeMap<String, String>) {}
}

/// The TypeScript type of the JavaScript value produced by a type's
/// [`TryIntoJs`](crate::types::extract::TryIntoJs) conversion (a bare return).
///
/// Sealed: every bare conversion is defined by Neon, so Neon provides the
/// TypeScript type for each of them.
///
/// `P` is the export's JSON provider, as for [`TsFromJs`], and also defaults
/// to [`Builtin`].
pub trait TsIntoJs<P = Builtin>: Sealed {
    /// The TypeScript type expression for the produced value.
    fn ts_into_js() -> Cow<'static, str>;

    /// Collect any declarations the type expression refers to.
    fn ts_into_js_collect(_decls: &mut BTreeMap<String, String>) {}
}

/// Implement both bare traits with the same TypeScript type.
macro_rules! ts_bare {
    ($([$($gen:tt)*] $ty:ty => $ts:expr),* $(,)?) => {$(
        impl<$($gen)* P> TsFromJs<P> for $ty {
            fn ts_from_js() -> Cow<'static, str> { $ts.into() }
        }
        impl<$($gen)* P> TsIntoJs<P> for $ty {
            fn ts_into_js() -> Cow<'static, str> { $ts.into() }
        }
    )*};
}

// ——— Global types ———
//
// Every reference to a global type (`Date`, `Promise`, `Uint8Array`, ...) is
// written `globalThis.Date`, so that a declaration in the file with the same
// name (a ts-rs type named `Date`, say) can't capture it. The generator then
// writes each one as plain `Date` unless the file declares a type by that name
// (see `unqualify_globals`).

// ——— Primitives ———

impl<P> TsFromJs<P> for f64 {
    fn ts_from_js() -> Cow<'static, str> {
        "number".into()
    }
}

impl<P> TsFromJs<P> for i32 {
    fn ts_from_js() -> Cow<'static, str> {
        "number".into()
    }
}

impl<P> TsFromJs<P> for u32 {
    fn ts_from_js() -> Cow<'static, str> {
        "number".into()
    }
}

macro_rules! ts_into_number {
    ($($ty:ty),* $(,)?) => {$(
        impl<P> TsIntoJs<P> for $ty {
            fn ts_into_js() -> Cow<'static, str> { "number".into() }
        }
    )*};
}

ts_into_number!(u8, u16, u32, i8, i16, i32, f32, f64);

ts_bare! {
    [] bool => "boolean",
    [] String => "string",
}

impl<P> TsIntoJs<P> for &str {
    fn ts_into_js() -> Cow<'static, str> {
        "string".into()
    }
}

impl<P> TsIntoJs<P> for &String {
    fn ts_into_js() -> Cow<'static, str> {
        "string".into()
    }
}

// Extracting `()` is infallible and ignores its argument.
// A `()` argument is ignored, so any value is accepted, including an omitted
// argument. `unknown | undefined` (rather than `unknown`, which a fallback
// also produces) lets the generator declare it optional when it can.
impl<P> TsFromJs<P> for () {
    fn ts_from_js() -> Cow<'static, str> {
        "unknown | undefined".into()
    }
}

impl<P> TsIntoJs<P> for () {
    fn ts_into_js() -> Cow<'static, str> {
        "undefined".into()
    }
}

#[cfg(feature = "napi-5")]
ts_bare! {
    [] crate::types::extract::Date => "globalThis.Date",
}

// ——— Option and Result ———

// `TryFromJs` maps both `null` and `undefined` to `None`.
impl<P, T: TsFromJs<P>> TsFromJs<P> for Option<T> {
    fn ts_from_js() -> Cow<'static, str> {
        format!("{} | null | undefined", T::ts_from_js()).into()
    }

    fn ts_from_js_collect(decls: &mut BTreeMap<String, String>) {
        T::ts_from_js_collect(decls);
    }
}

// `TryIntoJs` produces `undefined` for `None` (never `null`).
impl<P, T: TsIntoJs<P>> TsIntoJs<P> for Option<T> {
    fn ts_into_js() -> Cow<'static, str> {
        format!("{} | undefined", T::ts_into_js()).into()
    }

    fn ts_into_js_collect(decls: &mut BTreeMap<String, String>) {
        T::ts_into_js_collect(decls);
    }
}

// The `Err` is thrown, so only the `Ok` value is observable.
impl<P, T: TsIntoJs<P>, E> TsIntoJs<P> for Result<T, E> {
    fn ts_into_js() -> Cow<'static, str> {
        T::ts_into_js()
    }

    fn ts_into_js_collect(decls: &mut BTreeMap<String, String>) {
        T::ts_into_js_collect(decls);
    }
}

impl<P, T: TsIntoJs<P> + crate::types::extract::TryIntoJs<'static>> TsIntoJs<P> for Box<T> {
    fn ts_into_js() -> Cow<'static, str> {
        T::ts_into_js()
    }

    fn ts_into_js_collect(decls: &mut BTreeMap<String, String>) {
        T::ts_into_js_collect(decls);
    }
}

impl<P, L: TsFromJs<P>, R: TsFromJs<P>> TsFromJs<P> for Either<L, R> {
    fn ts_from_js() -> Cow<'static, str> {
        format!("{} | {}", L::ts_from_js(), R::ts_from_js()).into()
    }

    fn ts_from_js_collect(decls: &mut BTreeMap<String, String>) {
        L::ts_from_js_collect(decls);
        R::ts_from_js_collect(decls);
    }
}

impl<P, L: TsIntoJs<P>, R: TsIntoJs<P>> TsIntoJs<P> for Either<L, R> {
    fn ts_into_js() -> Cow<'static, str> {
        format!("{} | {}", L::ts_into_js(), R::ts_into_js()).into()
    }

    fn ts_into_js_collect(decls: &mut BTreeMap<String, String>) {
        L::ts_into_js_collect(decls);
        R::ts_into_js_collect(decls);
    }
}

// ——— Arrays and binary data ———

// A native JS array, converted element by element.
impl<P, T> TsFromJs<P> for Array<T>
where
    T: IntoIterator,
    T::Item: TsFromJs<P>,
{
    // The extractor only reads the array (it copies the elements), so it
    // promises not to mutate it, and a readonly array type-checks too. A
    // `Handle<JsArray>` stays `unknown[]`: Rust can mutate it.
    fn ts_from_js() -> Cow<'static, str> {
        format!("readonly {}", array_of(&T::Item::ts_from_js())).into()
    }

    fn ts_from_js_collect(decls: &mut BTreeMap<String, String>) {
        T::Item::ts_from_js_collect(decls);
    }
}

impl<P, T> TsIntoJs<P> for Array<T>
where
    T: IntoIterator,
    T::Item: TsIntoJs<P>,
{
    fn ts_into_js() -> Cow<'static, str> {
        array_of(&T::Item::ts_into_js()).into()
    }

    fn ts_into_js_collect(decls: &mut BTreeMap<String, String>) {
        T::Item::ts_into_js_collect(decls);
    }
}

/// The JavaScript typed array that holds elements of a [`Binary`] type.
pub trait TsTypedArrayElem: Binary {
    /// The typed array Neon creates.
    const TYPED_ARRAY: &'static str;

    /// Every typed array Neon's downcast accepts: for `u8`, a
    /// `Uint8ClampedArray` as well. It's the type of an argument, and of a
    /// `Handle` or `Root`, which can be returned as it came in.
    const TYPED_ARRAY_FROM_JS: &'static str = Self::TYPED_ARRAY;
}

macro_rules! ts_typed_array_elem {
    ($($ty:ty => $name:literal),* $(,)?) => {$(
        impl TsTypedArrayElem for $ty {
            const TYPED_ARRAY: &'static str = $name;
        }
    )*};
}

/// The typed arrays a `u8` downcast accepts (`TypedArrayType::U8 |
/// TypedArrayType::U8Clamped`).
const UINT8_FROM_JS: &str = "globalThis.Uint8Array | globalThis.Uint8ClampedArray";

impl TsTypedArrayElem for u8 {
    const TYPED_ARRAY: &'static str = "globalThis.Uint8Array";
    const TYPED_ARRAY_FROM_JS: &'static str = UINT8_FROM_JS;
}

ts_typed_array_elem! {
    i8 => "globalThis.Int8Array",
    i16 => "globalThis.Int16Array",
    u16 => "globalThis.Uint16Array",
    i32 => "globalThis.Int32Array",
    u32 => "globalThis.Uint32Array",
    f32 => "globalThis.Float32Array",
    f64 => "globalThis.Float64Array",
    i64 => "globalThis.BigInt64Array",
    u64 => "globalThis.BigUint64Array",
}

// A bare `Vec<T>` (and `[T; N]` / `&[T]`) of binary elements is a typed array,
// not a JS array.
impl<P, T> TsFromJs<P> for Vec<T>
where
    JsTypedArray<T>: Value,
    T: TsTypedArrayElem,
{
    fn ts_from_js() -> Cow<'static, str> {
        T::TYPED_ARRAY_FROM_JS.into()
    }
}

impl<P, T> TsIntoJs<P> for Vec<T>
where
    JsTypedArray<T>: Value,
    T: TsTypedArrayElem,
{
    fn ts_into_js() -> Cow<'static, str> {
        T::TYPED_ARRAY.into()
    }
}

impl<P, T, const N: usize> TsIntoJs<P> for [T; N]
where
    JsTypedArray<T>: Value,
    T: TsTypedArrayElem,
{
    fn ts_into_js() -> Cow<'static, str> {
        T::TYPED_ARRAY.into()
    }
}

impl<P, T> TsIntoJs<P> for &[T]
where
    JsTypedArray<T>: Value,
    T: TsTypedArrayElem,
{
    fn ts_into_js() -> Cow<'static, str> {
        T::TYPED_ARRAY.into()
    }
}

ts_bare! {
    [B,] ArrayBuffer<B> => "globalThis.ArrayBuffer",
    [T,] crate::types::extract::Int8Array<T> => "globalThis.Int8Array",
    [T,] crate::types::extract::Int16Array<T> => "globalThis.Int16Array",
    [T,] crate::types::extract::Uint16Array<T> => "globalThis.Uint16Array",
    [T,] crate::types::extract::Int32Array<T> => "globalThis.Int32Array",
    [T,] crate::types::extract::Uint32Array<T> => "globalThis.Uint32Array",
    [T,] crate::types::extract::Float32Array<T> => "globalThis.Float32Array",
    [T,] crate::types::extract::Float64Array<T> => "globalThis.Float64Array",
    [T,] crate::types::extract::BigInt64Array<T> => "globalThis.BigInt64Array",
    [T,] crate::types::extract::BigUint64Array<T> => "globalThis.BigUint64Array",
}

// A `Uint8Array<T>` argument also accepts a `Uint8ClampedArray`; a returned one
// is created as a `Uint8Array`.
impl<P, T> TsFromJs<P> for crate::types::extract::Uint8Array<T> {
    fn ts_from_js() -> Cow<'static, str> {
        UINT8_FROM_JS.into()
    }
}

impl<P, T> TsIntoJs<P> for crate::types::extract::Uint8Array<T> {
    fn ts_into_js() -> Cow<'static, str> {
        "globalThis.Uint8Array".into()
    }
}

// ——— Opaque boxed values ———
//
// Several conversions store a Rust value in a `JsBox<P>`. Two boxes are only
// interchangeable at runtime if they hold the same `P` (the downcast is by
// type), so the TypeScript is a *branded interface* keyed on `P`:
//
//   export interface BoxedArcDatabase { readonly [__neon_tag]: 'Arc<Database>' }
//
// The payload `P` differs by conversion: `Boxed<T>` boxes `T`, while a bare
// `Arc<T>` boxes `Arc<T>` itself. So `Boxed<Arc<T>>` and `Arc<T>` share a brand,
// but `Boxed<T>` and `Arc<T>` do not. The name comes from
// `std::any::type_name` with module paths stripped.

/// `std::any::type_name::<T>()` with module paths stripped from every path
/// segment, e.g. `alloc::sync::Arc<my_crate::Db>` becomes `Arc<Db>`.
pub(super) fn short_type_name<T: ?Sized>() -> String {
    let full = std::any::type_name::<T>();
    let mut out = String::with_capacity(full.len());
    let mut segment = String::new();

    fn flush(segment: &mut String, out: &mut String) {
        let last = segment.rsplit("::").next().unwrap_or("");
        out.push_str(last);
        segment.clear();
    }

    for c in full.chars() {
        if c.is_alphanumeric() || c == '_' || c == ':' {
            segment.push(c);
        } else {
            flush(&mut segment, &mut out);
            out.push(c);
        }
    }
    flush(&mut segment, &mut out);
    out
}

/// Reduce a type name to an identifier-safe string (ASCII alphanumerics and
/// `_`), used to synthesize the `Boxed{...}` interface name.
pub(super) fn sanitize_identifier(s: &str) -> String {
    let mut out: String = s
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    if out.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        out.insert(0, '_');
    }
    out
}

/// The branded-interface name for a `JsBox<P>`.
fn boxed_name<P: ?Sized>() -> Cow<'static, str> {
    format!("Boxed{}", sanitize_identifier(&short_type_name::<P>())).into()
}

/// Collect the branded-interface declaration for a `JsBox<P>`.
fn boxed_collect<P: ?Sized + 'static>(decls: &mut BTreeMap<String, String>) {
    let short = short_type_name::<P>();
    let name = format!("Boxed{}", sanitize_identifier(&short));
    let decl = format!(
        "interface {name} {{ readonly [__neon_tag]: {} }}",
        single_quoted(&short)
    );
    neon_typescript::insert_decl(decls, name.clone(), decl);
    // The brand drops module paths, so `a::Database` and `b::Database` would
    // get identical declarations and silently become interchangeable. Record
    // which payload type owns the brand, so that's reported as a conflict. The
    // owner is identified by `TypeId`, which is what the box's runtime check
    // compares; `type_name` isn't guaranteed to be unique.
    neon_typescript::insert_decl(
        decls,
        format!("{BRAND_OWNER_PREFIX}{name}"),
        format!(
            "{}{BRAND_OWNER_ID_SEPARATOR}{:?}",
            std::any::type_name::<P>(),
            std::any::TypeId::of::<P>()
        ),
    );
}

/// Implement both bare traits as the brand for a `JsBox<$payload>`.
macro_rules! ts_boxed {
    ($([$($gen:tt)*] $ty:ty => $payload:ty),* $(,)?) => {$(
        impl<$($gen)* P> TsFromJs<P> for $ty {
            fn ts_from_js() -> Cow<'static, str> { boxed_name::<$payload>() }
            fn ts_from_js_collect(decls: &mut BTreeMap<String, String>) {
                boxed_collect::<$payload>(decls)
            }
        }
        impl<$($gen)* P> TsIntoJs<P> for $ty {
            fn ts_into_js() -> Cow<'static, str> { boxed_name::<$payload>() }
            fn ts_into_js_collect(decls: &mut BTreeMap<String, String>) {
                boxed_collect::<$payload>(decls)
            }
        }
    )*};
}

// A `JsBox<P>` requires `P: 'static`, and so do these (the brand's owner is
// recorded by `TypeId`).
ts_boxed! {
    [T: 'static,] Boxed<T> => T,
    [T: 'static,] Arc<T> => Arc<T>,
    [T: 'static,] Rc<T> => Rc<T>,
    // `&RefCell<T>`, `Ref<T>`, and `RefMut<T>` arguments all borrow from a
    // `JsBox<RefCell<T>>`, which is what returning a `RefCell<T>` produces.
    [T: 'static,] RefCell<T> => RefCell<T>,
    [T: 'static,] &RefCell<T> => RefCell<T>,
    ['a, T: 'static,] Ref<'a, T> => RefCell<T>,
    ['a, T: 'static,] RefMut<'a, T> => RefCell<T>,
}

// ——— Handles ———

/// The TypeScript type of a JavaScript value type, for `Handle<V>` and
/// `Root<V>`.
pub trait TsValue: Value {
    fn ts_value() -> Cow<'static, str>;

    /// The type as an argument, if it differs: `JsValue` accepts anything,
    /// including an omitted argument, so it's `unknown | undefined` (which the
    /// generator declares as an optional parameter when it can).
    fn ts_value_from_js() -> Cow<'static, str> {
        Self::ts_value()
    }

    fn ts_value_collect(_decls: &mut BTreeMap<String, String>) {}
}

// N-API's buffer check (`napi_is_buffer`) accepts any array-buffer view,
// including typed arrays and `DataView` (it has since Node-API's first
// release), so a buffer argument is declared as one: Node's own
// `NodeJS.ArrayBufferView`, the union of the typed arrays and `DataView`. (Not
// the global `ArrayBufferView`, an interface, which any object with `buffer`,
// `byteOffset`, and `byteLength` properties matches. And not `Buffer |
// ArrayBufferView`: on a union, TypeScript merges method signatures, so it would
// allow `x.toString("hex")`, which ignores the encoding unless `x` is a
// `Buffer`.) A `Buffer<B>` return creates a `Buffer`.
const BUFFER_FROM_JS: &str = "globalThis.NodeJS.ArrayBufferView";

impl<P, B> TsFromJs<P> for Buffer<B> {
    fn ts_from_js() -> Cow<'static, str> {
        BUFFER_FROM_JS.into()
    }
}

impl<P, B> TsIntoJs<P> for Buffer<B> {
    fn ts_into_js() -> Cow<'static, str> {
        "globalThis.Buffer".into()
    }
}

// A `JsBuffer` handle holds whatever the buffer check accepted, and can be
// returned as it came in, so both directions use the accepted set.
impl TsValue for crate::types::JsBuffer {
    fn ts_value() -> Cow<'static, str> {
        BUFFER_FROM_JS.into()
    }
}

impl TsValue for crate::types::JsValue {
    fn ts_value() -> Cow<'static, str> {
        "unknown".into()
    }

    fn ts_value_from_js() -> Cow<'static, str> {
        "unknown | undefined".into()
    }
}

macro_rules! ts_value {
    ($($(#[$attr:meta])* $ty:ty => $ts:literal),* $(,)?) => {$(
        $(#[$attr])*
        impl TsValue for $ty {
            fn ts_value() -> Cow<'static, str> { $ts.into() }
        }
    )*};
}

ts_value! {
    crate::types::JsString => "string",
    crate::types::JsNumber => "number",
    crate::types::JsBoolean => "boolean",
    crate::types::JsNull => "null",
    crate::types::JsUndefined => "undefined",
    crate::types::JsArray => "unknown[]",
    crate::types::JsObject => "object",
    crate::types::JsFunction => "globalThis.Function",
    crate::types::JsPromise => "globalThis.Promise<unknown>",
    crate::types::JsArrayBuffer => "globalThis.ArrayBuffer",
    crate::types::JsError => "globalThis.Error",
    #[cfg(feature = "napi-5")]
    crate::types::JsDate => "globalThis.Date",
    #[cfg(feature = "napi-6")]
    crate::types::JsBigInt => "bigint",
}

// A handle holds whatever the downcast accepted, and can be returned as it
// came in, so both directions use the accepted set.
impl<T> TsValue for JsTypedArray<T>
where
    JsTypedArray<T>: Value,
    T: TsTypedArrayElem,
{
    fn ts_value() -> Cow<'static, str> {
        T::TYPED_ARRAY_FROM_JS.into()
    }
}

impl<T: 'static> TsValue for JsBox<T> {
    fn ts_value() -> Cow<'static, str> {
        boxed_name::<T>()
    }

    fn ts_value_collect(decls: &mut BTreeMap<String, String>) {
        boxed_collect::<T>(decls);
    }
}

impl<'cx, P, V: TsValue> TsFromJs<P> for Handle<'cx, V> {
    fn ts_from_js() -> Cow<'static, str> {
        V::ts_value_from_js()
    }

    fn ts_from_js_collect(decls: &mut BTreeMap<String, String>) {
        V::ts_value_collect(decls);
    }
}

impl<'cx, P, V: TsValue> TsIntoJs<P> for Handle<'cx, V> {
    fn ts_into_js() -> Cow<'static, str> {
        V::ts_value()
    }

    fn ts_into_js_collect(decls: &mut BTreeMap<String, String>) {
        V::ts_value_collect(decls);
    }
}

impl<P, O: Object + TsValue> TsFromJs<P> for Root<O> {
    fn ts_from_js() -> Cow<'static, str> {
        O::ts_value_from_js()
    }

    fn ts_from_js_collect(decls: &mut BTreeMap<String, String>) {
        O::ts_value_collect(decls);
    }
}

impl<P, O: Object + TsValue> TsIntoJs<P> for Root<O> {
    fn ts_into_js() -> Cow<'static, str> {
        O::ts_value()
    }

    fn ts_into_js_collect(decls: &mut BTreeMap<String, String>) {
        O::ts_value_collect(decls);
    }
}

// ——— JSON ———
//
// A `Json<T>` crosses the boundary through serde_json, so its TypeScript type
// is the payload's JSON type, as described by the export's JSON provider `P`
// (see `neon_typescript::JsonProvider`): Neon's `Builtin`, or an adapter's,
// such as `neon-ts-rs`'s, if the exporting module imports it. (The macros look
// through a top-level `Json<T>` themselves, and describe its payload with the
// JSON probe, which also tries `TsJson`; these impls cover a `Json<T>` nested
// inside another bare type.)

#[cfg(feature = "serde")]
impl<P: neon_typescript::JsonProvider<T>, T> TsFromJs<P> for Json<T> {
    fn ts_from_js() -> Cow<'static, str> {
        P::ts_json()
    }

    fn ts_from_js_collect(decls: &mut BTreeMap<String, String>) {
        P::ts_json_collect(decls);
    }
}

#[cfg(feature = "serde")]
impl<P: neon_typescript::JsonProvider<T>, T> TsIntoJs<P> for Json<T> {
    fn ts_into_js() -> Cow<'static, str> {
        P::ts_json()
    }

    fn ts_into_js_collect(decls: &mut BTreeMap<String, String>) {
        P::ts_json_collect(decls);
    }
}

#[cfg(feature = "serde")]
impl<P: neon_typescript::JsonProvider<T>, T> TsIntoJs<P> for &Json<T> {
    fn ts_into_js() -> Cow<'static, str> {
        P::ts_json()
    }

    fn ts_into_js_collect(decls: &mut BTreeMap<String, String>) {
        P::ts_json_collect(decls);
    }
}
