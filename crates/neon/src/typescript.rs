//! TypeScript type declaration generation for Neon modules.
//!
//! This module provides automatic generation of `.d.ts` type declaration files
//! for Neon module exports. It works by collecting type metadata from
//! `#[neon::export]` items at compile time and resolving TypeScript types at
//! runtime.
//!
//! A value crosses an export boundary through one of two conversions, and the
//! same Rust type can have a different TypeScript type in each:
//!
//! | Conversion | TypeScript trait | Example: `Option<u32>` |
//! |---|---|---|
//! | serde_json, via [`Json<T>`](crate::types::extract::Json) or `export(json)` | [`TsJson`] | `number \| null` |
//! | [`TryFromJs`](crate::types::extract::TryFromJs) (bare arguments) | [`TsFromJs`] | `number \| null \| undefined` |
//! | [`TryIntoJs`](crate::types::extract::TryIntoJs) (bare returns) | [`TsIntoJs`] | `number \| undefined` |
//!
//! The export macros pick the trait that matches the conversion actually used at
//! each position, so every declaration describes what happens at runtime. A type
//! with no known TypeScript type is declared `unknown`.
//!
//! # Usage
//!
//! Enable the `typescript` feature in your `Cargo.toml`:
//!
//! ```toml
//! [dependencies]
//! neon = { version = "...", features = ["typescript"] }
//! ```
//!
//! The generated declarations are attached to the addon's exports under
//! `Symbol.for("neon:types")`. They can also be produced with [`generate`]:
//!
//! ```ignore
//! let dts = neon::typescript::generate()?;
//! std::fs::write("index.d.ts", dts)?;
//! ```
//!
//! Generation fails if two different items would be declared under the same
//! name (see [`generate`]). Reading `Symbol.for("neon:types")` then throws the
//! error instead; loading the addon never fails.

use std::borrow::Cow;
use std::cell::{Ref, RefCell, RefMut};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use either::Either;
use neon_typescript::array_of;

use crate::handle::{Handle, Root};
use crate::macro_internal::ExportMeta;
use crate::object::Object;
use crate::types::buffer::Binary;
use crate::types::extract::{Array, ArrayBuffer, Boxed, Buffer};
use crate::types::{JsBox, JsTypedArray, Value};
use crate::types_impl::extract::private::Sealed;

#[cfg(feature = "serde")]
use crate::types::extract::Json;

/// The TypeScript type of a value as serialized to JSON by serde_json (used
/// for [`Json<T>`](crate::types::extract::Json) and `#[neon::export(json)]`).
///
/// The trait and its implementations for standard-library types live in the
/// [`neon-typescript`](neon_typescript) crate, along with
/// [`JsonProvider`](neon_typescript::JsonProvider), which type-generator
/// adapters (e.g. `neon-ts-rs`) implement without depending on `neon`.
pub use neon_typescript::TsJson;

// ——— Bare conversion traits ———

/// The TypeScript type of the JavaScript values accepted by a type's
/// [`TryFromJs`](crate::types::extract::TryFromJs) conversion (a bare argument).
///
/// Sealed: every bare conversion is defined by Neon, so Neon provides the
/// TypeScript type for each of them.
///
/// `P` is the export's JSON provider (see
/// [`JsonProvider`](neon_typescript::JsonProvider)), which describes a
/// `Json<T>` nested inside the type. Every other impl ignores it.
pub trait TsFromJs<P>: Sealed {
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
/// `P` is the export's JSON provider, as for [`TsFromJs`].
pub trait TsIntoJs<P>: Sealed {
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
#[doc(hidden)]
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
fn short_type_name<T: ?Sized>() -> String {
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
fn sanitize_identifier(s: &str) -> String {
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

/// `s` as a TypeScript string literal in `quote`s. A name can contain a quote
/// (`Fn(&'_ str)`) or a control character, which would otherwise end the
/// literal early or form an escape sequence (`"\0"` followed by a digit is an
/// octal escape, which strict mode forbids). Control characters and the two
/// line terminators are written as `\uXXXX`.
fn quoted(s: &str, quote: char) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push(quote);
    for c in s.chars() {
        match c {
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            '\\' => out.push_str("\\\\"),
            c if c.is_control() || c == '\u{2028}' || c == '\u{2029}' => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// `s` as a single-quoted TypeScript string literal (see `quoted`).
fn single_quoted(s: &str) -> String {
    quoted(s, '\'')
}

/// Separates a brand owner's displayed type name from its `TypeId`.
const BRAND_OWNER_ID_SEPARATOR: char = '\u{1}';

/// Records which boxed payload type a brand belongs to (see `boxed_collect`).
/// Like every key starting with `!`, it's bookkeeping, not a declaration.
const BRAND_OWNER_PREFIX: &str = "!brand:";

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
#[doc(hidden)]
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

// ——— Probes and dispatch ———
//
// How the macros turn each argument and return type into a TypeScript type,
// at the export, is in `dispatch`.

// Private to the crate, so it's left out of the public docs but rendered with
// `--document-private-items`. The macros reach its items through
// `macro_internal`.
pub(crate) mod dispatch;

// ——— Generation ———

/// Generate TypeScript declarations for all `#[neon::export]`-ed items.
///
/// Returns a complete `.d.ts` file as a string. The output is CommonJS-style
/// type declarations suitable for placing beside a `.node` binary module.
///
/// # Errors
///
/// Fails if two different items would be declared under the same name, such
/// as two data types both named `Config`, a data type and a class with the
/// same name, or two exports with the same name. Any one declaration would be
/// wrong (or the file invalid), so the error lists every collision instead.
///
/// # Example
///
/// ```ignore
/// fn main() {
///     let dts = neon::typescript::generate().unwrap();
///     std::fs::write("index.d.ts", dts).unwrap();
/// }
/// ```
pub fn generate() -> Result<String, GenerateError> {
    render(crate::macro_internal::TYPE_METADATA.iter())
}

/// Two or more items that would be declared under the same name; see
/// [`generate`].
#[derive(Debug, Clone)]
pub struct GenerateError {
    collisions: Vec<String>,
}

impl std::fmt::Display for GenerateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(
            f,
            "Neon can't generate TypeScript declarations, because some names are declared more than once:"
        )?;
        for collision in &self.collisions {
            writeln!(f, "  - {collision}")?;
        }
        write!(
            f,
            "Rename one item in each collision: a function, method, or export with \
             `name = \"...\"`, a class with `class(name = \"...\")`, or a JSON data type in \
             its generator (for ts-rs, `#[ts(rename = \"...\")]`)."
        )
    }
}

impl std::error::Error for GenerateError {}

fn render<'a>(metas: impl IntoIterator<Item = &'a ExportMeta>) -> Result<String, GenerateError> {
    let metas: Vec<&ExportMeta> = metas.into_iter().collect();

    // Classes with a `then` method: a returned instance is a thenable, which a
    // promise adopts (see `promise_of`).
    let thenable_classes: Vec<&str> = metas
        .iter()
        .filter_map(|meta| match meta {
            ExportMeta::Class(class) if class.thenable => Some(class.decl_name),
            _ => None,
        })
        .collect();

    let mut decls: BTreeMap<String, String> = BTreeMap::new();
    let mut functions: Vec<String> = Vec::new();
    let mut classes: Vec<String> = Vec::new();
    let mut globals: Vec<String> = Vec::new();

    // The names each item declares, inside the file (`locals`) and as module
    // exports (`exports`), to detect collisions.
    let mut locals = Scope::default();
    let mut exports = Scope::default();

    for meta in metas {
        match meta {
            ExportMeta::Function(func) => {
                // Collect type declarations from params and return type
                for param in func.this.iter().chain(func.params) {
                    (param.ts_collect)(&mut decls);
                }
                (func.ret_collect)(&mut decls);

                // Build function signature. A function that extracts a
                // receiver declares it as TypeScript's `this` parameter, so
                // calling it without one (`addon.f()`) doesn't type-check.
                let this = func
                    .this
                    .as_ref()
                    .map(|this| receiver_type(&(this.ts_type)()));
                let params = render_params(this.as_deref(), func.params);

                // (A unit return is already `void`, so an async one is
                // `Promise<void>`; see the macro's `inferred_return`.)
                let ret = (func.ret_type)();
                let ret = if func.is_async {
                    promise_of(&ret, &thenable_classes)
                } else {
                    ret.to_string()
                };

                let signature = format!("({params}): {ret};");
                functions.push(export_function(func.name, &signature));
                declare_export(
                    &mut locals,
                    &mut exports,
                    func.name,
                    format!("function `{}`", func.name),
                );
            }
            ExportMeta::Global(global) => {
                (global.ts_collect)(&mut decls);
                let ts = (global.ts_type)();
                globals.push(export_declaration(
                    "const",
                    global.name,
                    &format!(": {ts};"),
                ));
                declare_export(
                    &mut locals,
                    &mut exports,
                    global.name,
                    format!("const `{}`", global.name),
                );
            }
            ExportMeta::Class(class) => {
                // Collect type declarations from all parts of the class
                if let Some(ctor) = &class.constructor {
                    for param in ctor.params.iter() {
                        (param.ts_collect)(&mut decls);
                    }
                }
                for method in class.methods.iter() {
                    for param in method.params.iter() {
                        (param.ts_collect)(&mut decls);
                    }
                    (method.ret_collect)(&mut decls);
                }
                for prop in class.static_properties.iter() {
                    (prop.ts_collect)(&mut decls);
                }

                // Declare the class under its class name, and export it under
                // its actual module binding, which can differ (e.g.
                // `#[neon::export(class(name = "X"), name = "Y")]`). A bare
                // `#[neon::class]` isn't exported by Neon (if user code exports
                // it, Neon can't see under what name), so it's declared but not
                // exported: other declarations can still refer to it.
                let what = match class.export_name {
                    Some(binding) if binding != class.name => {
                        format!("class `{}` (exported as `{binding}`)", class.name)
                    }
                    _ => format!("class `{}`", class.name),
                };
                locals.declare(class.decl_name, Space::Both, what.clone());
                if let Some(binding) = class.export_name {
                    if is_identifier_name(binding) {
                        exports.declare(binding, Space::Both, what);
                    }
                }

                // A class whose name TypeScript can't use as-is (`number`, or
                // `Date`, which would shadow the global) is declared under an
                // internal `decl_name` and re-exported under its binding.
                let mut s = if class.export_name == Some(class.decl_name) {
                    format!("export declare class {} {{\n", class.decl_name)
                } else {
                    format!("declare class {} {{\n", class.decl_name)
                };

                // Make the class nominal. TypeScript classes are compared
                // structurally, so without this a plain object with the same
                // methods would type-check as an instance, though Neon rejects
                // it at runtime. Private members make classes compatible only
                // with themselves (each declaration's is distinct), and a
                // symbol key can't collide with a method name.
                s.push_str("  private readonly [__neon_tag]: unknown;\n");

                // Constructor. A class with no declared constructor gets an
                // implicit public `constructor()` in TypeScript, so a hidden
                // constructor must be declared private.
                if class.private_constructor {
                    s.push_str("  private constructor();\n");
                } else if let Some(ctor) = &class.constructor {
                    let params = render_params(None, ctor.params);
                    s.push_str(&format!("  constructor({params});\n"));
                }

                // Static properties
                for prop in class.static_properties.iter() {
                    let ts = (prop.ts_type)();
                    s.push_str(&format!(
                        "  static readonly {}: {};\n",
                        property_name(prop.name),
                        ts
                    ));
                }

                // Methods
                for method in class.methods.iter() {
                    // A method unwraps its instance from `this`, so it always
                    // fails when called without one (`const f = point.x; f()`).
                    let params = render_params(Some(class.decl_name), method.params);
                    let ret = (method.ret_type)();
                    let ret_str = if method.is_async {
                        promise_of(&ret, &thenable_classes)
                    } else {
                        ret.to_string()
                    };
                    s.push_str(&format!(
                        "  {}({params}): {ret_str};\n",
                        property_name(method.name)
                    ));
                }

                s.push('}');
                if let Some(binding) = class.export_name.filter(|b| *b != class.decl_name) {
                    if is_identifier_name(binding) {
                        s.push_str(&format!("\nexport {{ {} as {binding} }};", class.decl_name));
                    } else {
                        s.push_str(&format!(
                            "\n// neon: omitted export {}, which is not a valid TypeScript identifier",
                            quoted(binding, '"')
                        ));
                    }
                }
                classes.push(s);
            }
        }
    }

    // Keys starting with `!` are bookkeeping from `insert_decl` and
    // `boxed_collect`, not declarations. Conflicting declarations under one
    // name were recorded there.
    let mut collisions: Vec<String> = Vec::new();
    for (key, value) in &decls {
        let Some(name) = key.strip_prefix(neon_typescript::CONFLICT_PREFIX) else {
            continue;
        };
        let mut versions: Vec<&str> = value.split(neon_typescript::CONFLICT_SEPARATOR).collect();
        versions.sort_unstable();
        collisions.push(match name.strip_prefix(BRAND_OWNER_PREFIX) {
            Some(brand) => format!(
                "`{brand}` is the boxed type of more than one Rust type: {}",
                list(versions.iter().map(|owner| {
                    // Show the type name, not the `TypeId` recorded with it.
                    let name = owner
                        .split(BRAND_OWNER_ID_SEPARATOR)
                        .next()
                        .unwrap_or(owner);
                    format!("`{name}`")
                }))
            ),
            None => format!(
                "two different types are both declared as `{name}`: {}",
                list(
                    versions
                        .iter()
                        .map(|decl| format!("`{}`", abbreviate(decl)))
                )
            ),
        });
    }
    decls.retain(|key, _| !key.starts_with('!'));

    // Box brands and class declarations both use the `__neon_tag` symbol.
    let has_opaque = decls.keys().any(|k| k.starts_with("Boxed"));
    let needs_tag = has_opaque || !classes.is_empty();
    for (name, decl) in &decls {
        let what = format!("type `{name}`");
        let space = decl_space(decl);
        locals.declare(name, space, what.clone());
        exports.declare(name, space, what);
    }
    if needs_tag {
        // Declared only within the file: the addon has no such export.
        let what = "Neon's `__neon_tag` brand symbol".to_string();
        locals.declare("__neon_tag", Space::Value, what);
    }

    // Report each set of colliding items once, under its export name if it
    // has one (an exported function shows up in both scopes).
    let mut reported = std::collections::BTreeSet::new();
    for (name, mut items) in exports.collisions().chain(locals.collisions()) {
        items.sort();
        if reported.insert(items.clone()) {
            collisions.push(format!("`{name}` is declared by {}", list(items)));
        }
    }

    if !collisions.is_empty() {
        collisions.sort();
        return Err(GenerateError { collisions });
    }

    // The type names the file declares, which would capture a reference to a
    // global type of the same name.
    let shadowed: std::collections::BTreeSet<String> = locals.types.keys().cloned().collect();

    // `TYPE_METADATA` is in link order, which can vary between builds; sort so
    // the output is deterministic. (Declarations are already ordered by name.)
    functions.sort();
    classes.sort();
    globals.sort();

    let mut output = String::new();
    output.push_str("// Auto-generated by Neon. Do not edit.\n");

    // `Buffer` and the `NodeJS` namespace are declared by Node's types, which a
    // project may not load by default; reference them so the file stands on
    // its own.
    let uses_buffer = decls
        .values()
        .chain(&classes)
        .chain(&functions)
        .chain(&globals)
        .any(|s| contains_word(s, "Buffer") || contains_word(s, "NodeJS"));
    if uses_buffer {
        output.push_str("/// <reference types=\"node\" />\n");
    }

    // The brand symbol for box brands and classes. It isn't exported (the
    // addon has no such export), but declarations in the file can use it.
    if needs_tag {
        output.push('\n');
        output.push_str("declare const __neon_tag: unique symbol;\n");
    }

    // Emit type declarations
    if !decls.is_empty() {
        output.push('\n');
        for decl in decls.values() {
            if !decl.starts_with("export ") {
                output.push_str("export ");
            }
            output.push_str(decl);
            output.push('\n');
        }
    }

    // Emit class declarations
    if !classes.is_empty() {
        output.push('\n');
        for class in &classes {
            output.push_str(class);
            output.push('\n');
        }
    }

    // Emit global declarations
    if !globals.is_empty() {
        output.push('\n');
        for global in &globals {
            output.push_str(global);
            output.push('\n');
        }
    }

    // Emit function declarations
    if !functions.is_empty() {
        output.push('\n');
        for func in &functions {
            output.push_str(func);
            output.push('\n');
        }
    }

    // In a `.d.ts` module, every top-level declaration is implicitly exported
    // unless the file has an export statement like this one. Without it, a
    // class that Neon doesn't export (and the internal names behind aliased
    // exports) would still be importable.
    output.push_str("\nexport {};\n");

    Ok(unqualify_globals(&output, &shadowed))
}

/// Write each `globalThis.X` in `ts` as plain `X`, unless `X` is in
/// `shadowed` (declared by the file, where a plain `X` would mean that
/// declaration instead of the global). String literals and comments are left
/// alone.
fn unqualify_globals(ts: &str, shadowed: &std::collections::BTreeSet<String>) -> String {
    const PREFIX: &str = "globalThis.";
    let is_ident = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    let mut out = String::with_capacity(ts.len());
    let mut rest = ts;
    let mut prev: Option<char> = None;
    while let Some(c) = rest.chars().next() {
        // Copy a string literal or comment verbatim.
        let skip = match c {
            '\'' | '"' | '`' => {
                let mut escaped = false;
                rest[1..]
                    .char_indices()
                    .find(|&(_, d)| {
                        let end = !escaped && d == c;
                        escaped = !escaped && d == '\\';
                        end
                    })
                    .map_or(rest.len(), |(i, d)| 1 + i + d.len_utf8())
            }
            '/' if rest.starts_with("//") => rest.find('\n').unwrap_or(rest.len()),
            '/' if rest.starts_with("/*") => rest.find("*/").map_or(rest.len(), |i| i + 2),
            _ => 0,
        };
        if skip > 0 {
            out.push_str(&rest[..skip]);
            prev = rest[..skip].chars().next_back();
            rest = &rest[skip..];
            continue;
        }
        // (Not a property named `globalThis`, as in `x.globalThis.Error`.)
        if rest.starts_with(PREFIX) && !prev.is_some_and(|p| is_ident(p) || p == '.') {
            let after = &rest[PREFIX.len()..];
            let len = after.find(|c: char| !is_ident(c)).unwrap_or(after.len());
            if len > 0 && !shadowed.contains(&after[..len]) {
                rest = after;
                continue;
            }
        }
        out.push(c);
        prev = Some(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

// ——— Collisions ———
//
// TypeScript has two declaration spaces: a type alias or interface declares a
// type, a function or `const` declares a value, and a class declares both. A
// type and a value can share a name (`type Config` and `function Config` are
// both fine); two types or two values can't.

#[derive(Clone, Copy)]
enum Space {
    Type,
    Value,
    Both,
}

/// The items declaring each name in one scope, by declaration space.
#[derive(Default)]
struct Scope {
    types: BTreeMap<String, Vec<String>>,
    values: BTreeMap<String, Vec<String>>,
}

impl Scope {
    fn declare(&mut self, name: &str, space: Space, what: String) {
        if matches!(space, Space::Type | Space::Both) {
            self.types
                .entry(name.into())
                .or_default()
                .push(what.clone());
        }
        if matches!(space, Space::Value | Space::Both) {
            self.values.entry(name.into()).or_default().push(what);
        }
    }

    /// Each name declared by more than one item in the same space.
    fn collisions(&self) -> impl Iterator<Item = (String, Vec<String>)> + '_ {
        self.types
            .iter()
            .chain(&self.values)
            .filter(|(_, items)| items.len() > 1)
            .map(|(name, items)| (name.clone(), items.clone()))
    }
}

/// Declare an exported function or `const`: its export name, and its name in
/// the file (an internal name for a reserved word; see `export_declaration`).
fn declare_export(locals: &mut Scope, exports: &mut Scope, name: &str, what: String) {
    if is_binding_name(name) {
        locals.declare(name, Space::Value, what.clone());
    } else if is_identifier_name(name) {
        locals.declare(&format!("__neon_export_{name}"), Space::Value, what.clone());
    } else {
        // Omitted from the output, so it can't collide there.
        return;
    }
    exports.declare(name, Space::Value, what);
}

/// The declaration space of a collected declaration. Anything other than a
/// type alias or interface (e.g. an `enum`) is assumed to declare both.
fn decl_space(decl: &str) -> Space {
    let decl = decl.trim_start();
    let decl = decl.strip_prefix("export ").unwrap_or(decl);
    let decl = decl.strip_prefix("declare ").unwrap_or(decl);
    if decl.starts_with("type ") || decl.starts_with("interface ") {
        Space::Type
    } else {
        Space::Both
    }
}

/// `a and b`, or `a, b, and c`.
fn list(items: impl IntoIterator<Item = String>) -> String {
    let items: Vec<String> = items.into_iter().collect();
    match items.as_slice() {
        [] => String::new(),
        [one] => one.clone(),
        [a, b] => format!("{a} and {b}"),
        [rest @ .., last] => format!("{}, and {last}", rest.join(", ")),
    }
}

/// The first line of a declaration, shortened, for an error message.
fn abbreviate(decl: &str) -> String {
    const MAX: usize = 80;
    let line = decl.lines().next().unwrap_or_default().trim();
    if line.chars().count() > MAX || decl.lines().nth(1).is_some() {
        let short: String = line.chars().take(MAX).collect();
        format!("{short} …")
    } else {
        line.to_string()
    }
}

// ——— Names ———
//
// Export, parameter, and member names come from Rust identifiers or from
// user-supplied strings (`name = "..."`), and one invalid name would make the
// whole file unparseable. These helpers make every emitted name valid.

/// Words that can't be used as a binding name (a function or parameter name)
/// in a TypeScript module, which is always strict mode.
const RESERVED_WORDS: &[&str] = &[
    // Not keywords, but strict mode (which a module always is) forbids them as
    // bindings: `export declare function eval()` is TS1215.
    "arguments",
    "eval",
    "await",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "debugger",
    "default",
    "delete",
    "do",
    "else",
    "enum",
    "export",
    "extends",
    "false",
    "finally",
    "for",
    "function",
    "if",
    "implements",
    "import",
    "in",
    "instanceof",
    "interface",
    "let",
    "new",
    "null",
    "package",
    "private",
    "protected",
    "public",
    "return",
    "static",
    "super",
    "switch",
    "this",
    "throw",
    "true",
    "try",
    "typeof",
    "var",
    "void",
    "while",
    "with",
    "yield",
];

/// Whether `name` is an *IdentifierName*: usable as a property name or in an
/// export specifier, though possibly a reserved word. ECMAScript identifiers
/// follow Unicode's identifier rules (UAX #31) plus `$`, `_`, and the
/// zero-width (non-)joiner; `char::is_alphanumeric` would also accept
/// characters like `²`.
fn is_identifier_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c == '$' || c == '_' || unicode_ident::is_xid_start(c))
        && chars.all(|c| {
            c == '$' || c == '\u{200C}' || c == '\u{200D}' || unicode_ident::is_xid_continue(c)
        })
}

/// Whether `name` can be used as a binding name (an identifier that isn't a
/// reserved word).
fn is_binding_name(name: &str) -> bool {
    is_identifier_name(name) && !RESERVED_WORDS.contains(&name)
}

/// A valid parameter name: a raw identifier's `r#` prefix is dropped, and a
/// reserved word gets a trailing `_` (parameter names have no runtime meaning).
fn param_name(name: &str, index: usize) -> String {
    let name = name.strip_prefix("r#").unwrap_or(name);
    if is_binding_name(name) {
        name.to_string()
    } else if is_identifier_name(name) {
        format!("{name}_")
    } else {
        format!("arg{index}")
    }
}

/// The type of a promise that an async function's result `ret` resolves.
///
/// Resolving a promise with a promise, or any thenable, adopts its eventual
/// value. For a promise, that's TypeScript's `Awaited<T>` (as for its own
/// `Promise.resolve`), written only where it can matter. A class with a
/// `then` method is a thenable too, but its method's declared parameters
/// (`resolve: Function`, say) don't tell `Awaited` what it fulfills with, so,
/// like an opaque `object`, which could be any thenable, it's `unknown`. Only a
/// top-level union member is adopted: an array of thenables isn't one.
fn promise_of(ret: &str, thenable_classes: &[&str]) -> String {
    let members = union_members(ret);
    let opaque = members
        .iter()
        .any(|m| *m == "object" || *m == "unknown" || thenable_classes.contains(m));
    if opaque {
        "globalThis.Promise<unknown>".to_string()
    } else if contains_word(ret, "Promise") {
        format!("globalThis.Promise<globalThis.Awaited<{ret}>>")
    } else {
        format!("globalThis.Promise<{ret}>")
    }
}

/// The declared type of a receiver `ty`, without `null` and `undefined`: a
/// native function gets its receiver as a sloppy-mode function does, so a
/// nullish receiver arrives as the global object, and never matches them.
/// (Nothing left means no receiver can match: `never`.)
fn receiver_type(ty: &str) -> String {
    let members: Vec<&str> = union_members(ty)
        .into_iter()
        .filter(|m| *m != "null" && *m != "undefined")
        .collect();
    if members.is_empty() {
        "never".to_string()
    } else {
        members.join(" | ")
    }
}

/// A parameter list: the `this` parameter, if any, then the positional ones.
/// A trailing run of parameters whose types accept `undefined` is declared
/// optional (`options?: T`), since an omitted argument reaches Neon as
/// `undefined`: N-API fills missing arguments with it. Only a trailing run,
/// because TypeScript doesn't allow a required parameter after an optional
/// one.
fn render_params(this: Option<&str>, params: &[crate::macro_internal::ParamMeta]) -> String {
    let types: Vec<Cow<'static, str>> = params.iter().map(|p| (p.ts_type)()).collect();
    let optional_from = types
        .iter()
        .rposition(|ty| without_undefined(ty).is_none())
        .map_or(0, |last_required| last_required + 1);

    // Repaired names can collide (`r#in` and `in_` both become `in_`), and a
    // duplicate parameter name makes the whole file invalid.
    let mut used = std::collections::HashSet::new();

    this.map(|ty| format!("this: {ty}"))
        .into_iter()
        .chain(params.iter().zip(&types).enumerate().map(|(i, (p, ty))| {
            let base = param_name(p.name, i);
            let mut name = base.clone();
            let mut n = 2;
            while !used.insert(name.clone()) {
                name = format!("{base}{n}");
                n += 1;
            }
            match without_undefined(ty).filter(|_| i >= optional_from) {
                Some(rest) => format!("{name}?: {rest}"),
                None => format!("{name}: {ty}"),
            }
        }))
        .collect::<Vec<_>>()
        .join(", ")
}

/// If the type `ty` is a union with an `undefined` member, the union without
/// it (`undefined` alone stays `undefined`). `None` otherwise, including for
/// `unknown` and `any`: those admit `undefined` only implicitly, which doesn't
/// mean the runtime accepts it.
fn without_undefined(ty: &str) -> Option<String> {
    let members = union_members(ty);
    if !members.contains(&"undefined") {
        return None;
    }
    let rest: Vec<&str> = members.into_iter().filter(|m| *m != "undefined").collect();
    Some(if rest.is_empty() {
        "undefined".to_string()
    } else {
        rest.join(" | ")
    })
}

/// The top-level members of a union type, so `Array<A | B> | undefined` is
/// `["Array<A | B>", "undefined"]`. Brackets and string literals are skipped
/// over, and the `>` of a function type's `=>` doesn't close a bracket.
///
/// A top-level `=>` or `?` means the whole type is a single function type
/// (`() => A | B` returns `A | B`) or conditional type (`T extends U ? A : B |
/// C`): TypeScript requires a function type in a union to be parenthesized, and
/// `?` appears outside brackets only in a conditional type.
fn union_members(ty: &str) -> Vec<&str> {
    let mut members = Vec::new();
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    let mut start = 0;
    let mut prev = '\0';
    for (i, c) in ty.char_indices() {
        match quote {
            Some(q) => {
                if c == q && prev != '\\' {
                    quote = None;
                }
            }
            None => match c {
                '"' | '\'' | '`' => quote = Some(c),
                '(' | '[' | '{' | '<' => depth += 1,
                '>' if prev == '=' && depth == 0 => return vec![ty.trim()],
                '>' if prev == '=' => {}
                '?' if depth == 0 => return vec![ty.trim()],
                ')' | ']' | '}' | '>' => depth = depth.saturating_sub(1),
                '|' if depth == 0 => {
                    members.push(ty[start..i].trim());
                    start = i + 1;
                }
                _ => {}
            },
        }
        prev = c;
    }
    members.push(ty[start..].trim());
    members
}

/// A method or property name, quoted if it isn't an identifier name.
fn property_name(name: &str) -> String {
    if is_identifier_name(name) {
        name.to_string()
    } else {
        quoted(name, '"')
    }
}

/// Declare an exported function.
fn export_function(name: &str, signature: &str) -> String {
    export_declaration("function", name, signature)
}

/// Declare an exported `function` or `const`. A reserved word can't be the
/// declaration's own name, but can be an export name, so declare it under an
/// internal name and re-export it. A name that isn't an identifier at all can't
/// be exported without string export names (TypeScript 5.6+), so it's left out.
fn export_declaration(kind: &str, name: &str, rest: &str) -> String {
    if is_binding_name(name) {
        format!("export declare {kind} {name}{rest}")
    } else if is_identifier_name(name) {
        let local = format!("__neon_export_{name}");
        format!("declare {kind} {local}{rest}\nexport {{ {local} as {name} }};")
    } else {
        format!(
            "// neon: omitted export {}, which is not a valid TypeScript identifier",
            quoted(name, '"')
        )
    }
}

/// Whether `haystack` contains `word` as a whole identifier (so `ArrayBuffer`
/// doesn't count as `Buffer`).
fn contains_word(haystack: &str, word: &str) -> bool {
    let is_ident = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    haystack.match_indices(word).any(|(i, _)| {
        let before = haystack[..i].chars().next_back();
        let after = haystack[i + word.len()..].chars().next();
        !before.is_some_and(is_ident) && !after.is_some_and(is_ident)
    })
}

/// The generated declarations, or the collision report if generation failed.
/// The output depends only on the binary, so it's generated once per process,
/// even when the addon is loaded repeatedly (e.g. by worker threads).
#[cfg(feature = "typescript")]
static DTS: std::sync::OnceLock<Result<String, String>> = std::sync::OnceLock::new();

/// Make the generated TypeScript declarations available on the module exports
/// under `Symbol.for("neon:types")`. Called automatically during module init
/// when the `typescript` feature is enabled.
///
/// This lets tools (e.g. a `neon types` CLI, or a small Node script) extract
/// the `.d.ts` text by loading the addon and reading the well-known symbol.
///
/// Only the property is defined here, as a getter. The declarations are a
/// diagnostic, which nothing at runtime depends on, so they're generated when
/// the symbol is first read, not during `require()`: loading costs nothing
/// more, and any failure surfaces where the declarations are extracted, never
/// at `require()`. A collision makes reading the symbol throw the report, and
/// so does a panic during generation (as with any Neon function).
#[cfg(feature = "typescript")]
pub(crate) fn attach_to_module<'cx>(
    cx: &mut crate::context::ModuleContext<'cx>,
) -> crate::result::NeonResult<()> {
    use crate::context::Context;
    use crate::types::{JsFunction, JsValue};

    let symbol_fn: Handle<JsFunction> = cx.global("Symbol")?;
    let symbol_for: Handle<JsFunction> = symbol_fn.get(cx, "for")?;

    let exports = cx.exports_object()?;

    let types_key = cx.string("neon:types");
    let types_key_arg = Handle::upcast::<JsValue>(&types_key);
    let types_symbol: Handle<JsValue> =
        symbol_for.call(cx, Handle::upcast::<JsValue>(&symbol_fn), [types_key_arg])?;

    // Object.defineProperty(exports, symbol, {
    //     get: readDeclarations, configurable: true,
    // })
    //
    // Not enumerable: copying the exports (`{ ...addon }`, `Object.assign`)
    // reads enumerable symbol properties, so an ordinary wrapper module would
    // otherwise generate the declarations, and fail to load on a collision.
    // (`Object` is a function, so it doesn't downcast to `JsObject`.)
    let object: Handle<JsFunction> = cx.global("Object")?;
    let define_property: Handle<JsFunction> = object.get(cx, "defineProperty")?;
    let getter = JsFunction::new(cx, read_declarations)?;
    let descriptor = cx.empty_object();
    descriptor.set(cx, "get", getter)?;
    let configurable = cx.boolean(true);
    descriptor.set(cx, "configurable", configurable)?;
    define_property.call(
        cx,
        object,
        [exports.upcast(), types_symbol, descriptor.upcast()],
    )?;

    Ok(())
}

/// The getter for `Symbol.for("neon:types")`: generates the declarations on
/// first use, and returns them, or throws the collision report.
#[cfg(feature = "typescript")]
fn read_declarations(
    mut cx: crate::context::FunctionContext,
) -> crate::result::JsResult<crate::types::JsValue> {
    use crate::context::Context;

    match DTS.get_or_init(|| generate().map_err(|err| err.to_string())) {
        Ok(dts) => Ok(cx.string(dts).upcast()),
        Err(message) => cx.throw_error(message),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::macro_internal::{ClassMeta, FunctionMeta, ParamMeta};
    use neon_typescript::Builtin;

    struct Database;

    mod a {
        pub struct Database;
    }

    mod b {
        pub struct Database;
    }

    // ——— Collision fixtures ———

    fn number() -> Cow<'static, str> {
        "number".into()
    }

    fn nothing(_: &mut BTreeMap<String, String>) {}

    fn config_a(decls: &mut BTreeMap<String, String>) {
        neon_typescript::insert_decl(
            decls,
            "Config".into(),
            "type Config = { a: number };".into(),
        );
    }

    fn config_b(decls: &mut BTreeMap<String, String>) {
        neon_typescript::insert_decl(
            decls,
            "Config".into(),
            "type Config = { b: string };".into(),
        );
    }

    fn boxed_a(decls: &mut BTreeMap<String, String>) {
        <Boxed<a::Database> as TsIntoJs<Builtin>>::ts_into_js_collect(decls);
    }

    fn boxed_b(decls: &mut BTreeMap<String, String>) {
        <Boxed<b::Database> as TsIntoJs<Builtin>>::ts_into_js_collect(decls);
    }

    const fn function(
        name: &'static str,
        ret_collect: fn(&mut BTreeMap<String, String>),
    ) -> ExportMeta {
        ExportMeta::Function(FunctionMeta {
            name,
            this: None,
            params: &[],
            ret_type: number,
            ret_collect,
            is_async: false,
        })
    }

    const fn class(name: &'static str, export_name: Option<&'static str>) -> ExportMeta {
        ExportMeta::Class(ClassMeta {
            name,
            decl_name: name,
            export_name,
            constructor: None,
            private_constructor: false,
            thenable: false,
            methods: &[],
            static_properties: &[],
        })
    }

    fn collisions(metas: &[ExportMeta]) -> Vec<String> {
        match render(metas) {
            Ok(_) => Vec::new(),
            Err(err) => err.collisions,
        }
    }

    #[test]
    fn distinct_names_dont_collide() {
        let metas = [
            function("open", config_a),
            function("close", config_a),
            class("Point", Some("Point")),
        ];
        assert_eq!(collisions(&metas), Vec::<String>::new());
    }

    #[test]
    fn a_type_and_a_value_can_share_a_name() {
        // `type Config` and `function Config` are both valid TypeScript.
        let metas = [function("Config", config_a)];
        assert_eq!(collisions(&metas), Vec::<String>::new());
    }

    #[test]
    fn different_types_with_one_name_collide() {
        let metas = [function("first", config_a), function("second", config_b)];
        assert_eq!(
            collisions(&metas),
            ["two different types are both declared as `Config`: \
              `type Config = { a: number };` and `type Config = { b: string };`"]
        );
    }

    #[test]
    fn a_type_and_a_class_with_one_name_collide() {
        let metas = [function("load", config_a), class("Config", Some("Config"))];
        assert_eq!(
            collisions(&metas),
            ["`Config` is declared by class `Config` and type `Config`"]
        );
    }

    #[test]
    fn duplicate_exports_collide() {
        let metas = [function("parse", nothing), function("parse", nothing)];
        assert_eq!(
            collisions(&metas),
            ["`parse` is declared by function `parse` and function `parse`"]
        );
        // A reserved word is declared under an internal name; it's reported
        // once, under its export name.
        let metas = [function("delete", nothing), function("delete", nothing)];
        assert_eq!(
            collisions(&metas),
            ["`delete` is declared by function `delete` and function `delete`"]
        );
    }

    #[test]
    fn a_class_name_collides_with_an_export_of_that_name() {
        // `declare class Foo` + `export { Foo as Bar }` + `function Foo`: the
        // runtime exports (`Bar`, `Foo`) are distinct, but the file isn't valid.
        let metas = [class("Foo", Some("Bar")), function("Foo", nothing)];
        assert_eq!(
            collisions(&metas),
            ["`Foo` is declared by class `Foo` (exported as `Bar`) and function `Foo`"]
        );
        // So does a bare class, which is declared but not exported.
        let metas = [class("Foo", None), function("Foo", nothing)];
        assert_eq!(
            collisions(&metas),
            ["`Foo` is declared by class `Foo` and function `Foo`"]
        );
    }

    #[test]
    fn same_named_boxed_types_collide() {
        let metas = [function("openA", boxed_a), function("openB", boxed_b)];
        let a = std::any::type_name::<a::Database>();
        let b = std::any::type_name::<b::Database>();
        let (first, second) = if a < b { (a, b) } else { (b, a) };
        assert_eq!(
            collisions(&metas),
            [format!(
                "`BoxedDatabase` is the boxed type of more than one Rust type: \
                 `{first}` and `{second}`"
            )]
        );
    }

    fn boxed_any_str_fn(decls: &mut BTreeMap<String, String>) {
        <Arc<fn(&str) -> u32> as TsIntoJs<Builtin>>::ts_into_js_collect(decls);
    }

    fn boxed_static_str_fn(decls: &mut BTreeMap<String, String>) {
        <Arc<fn(&'static str) -> u32> as TsIntoJs<Builtin>>::ts_into_js_collect(decls);
    }

    #[test]
    fn boxed_types_differing_in_lifetimes_get_distinct_brands() {
        // `fn(&str)` is higher-ranked (`for<'a> fn(&'a str)`), a different
        // type, and a different box at runtime, from `fn(&'static str)`.
        assert_ne!(
            <Arc<fn(&str) -> u32> as TsIntoJs<Builtin>>::ts_into_js(),
            <Arc<fn(&'static str) -> u32> as TsIntoJs<Builtin>>::ts_into_js()
        );
        let metas = [
            function("first", boxed_any_str_fn),
            function("second", boxed_static_str_fn),
            // The same type reached twice is fine.
            function("third", boxed_any_str_fn),
        ];
        assert_eq!(collisions(&metas), Vec::<String>::new());
    }

    #[test]
    fn the_error_lists_every_collision() {
        let metas = [
            function("parse", config_a),
            function("parse", config_b),
            class("Config", Some("Config")),
        ];
        let message = render(&metas).unwrap_err().to_string();
        assert!(message.starts_with("Neon can't generate TypeScript declarations"));
        assert_eq!(message.matches("\n  - ").count(), 3, "{message}");
        assert!(message.contains("#[ts(rename"), "{message}");
    }

    #[test]
    fn union_members_keep_function_and_conditional_types_whole() {
        assert_eq!(
            union_members("() => number | undefined"),
            ["() => number | undefined"]
        );
        assert_eq!(
            union_members("new (x: A | B) => C | undefined"),
            ["new (x: A | B) => C | undefined"]
        );
        assert_eq!(
            union_members("T extends string ? A : B | undefined"),
            ["T extends string ? A : B | undefined"]
        );
        assert_eq!(without_undefined("() => number | undefined"), None);
        assert_eq!(
            without_undefined("(() => number) | undefined").as_deref(),
            Some("(() => number)")
        );
        // Optional members inside brackets don't count.
        assert_eq!(
            union_members("{ a?: number } | undefined"),
            ["{ a?: number }", "undefined"]
        );
    }

    #[test]
    fn union_members_split_only_at_the_top_level() {
        assert_eq!(union_members("number"), ["number"]);
        assert_eq!(
            union_members("Array<A | B> | null | undefined"),
            ["Array<A | B>", "null", "undefined"]
        );
        assert_eq!(
            union_members("{ a: \"x | y\" } | undefined"),
            ["{ a: \"x | y\" }", "undefined"]
        );
        assert_eq!(
            union_members("((a: number) => A | B) | undefined"),
            ["((a: number) => A | B)", "undefined"]
        );
    }

    #[test]
    fn without_undefined_needs_an_explicit_member() {
        assert_eq!(
            without_undefined("T | null | undefined").as_deref(),
            Some("T | null")
        );
        assert_eq!(without_undefined("undefined").as_deref(), Some("undefined"));
        assert_eq!(without_undefined("T | null"), None);
        assert_eq!(without_undefined("unknown"), None);
        assert_eq!(without_undefined("Array<T | undefined>"), None);
    }

    fn optional_number() -> Cow<'static, str> {
        "number | null | undefined".into()
    }

    fn string() -> Cow<'static, str> {
        "string".into()
    }

    const fn param(name: &'static str, ts_type: fn() -> Cow<'static, str>) -> ParamMeta {
        ParamMeta {
            name,
            ts_type,
            ts_collect: nothing,
        }
    }

    #[test]
    fn trailing_undefined_params_are_optional() {
        let params = [
            param("a", optional_number),
            param("b", string),
            param("c", optional_number),
            param("d", optional_number),
        ];
        // `a` is followed by a required parameter, so it can't be optional.
        assert_eq!(
            render_params(None, &params),
            "a: number | null | undefined, b: string, c?: number | null, d?: number | null"
        );
        assert_eq!(render_params(None, &params[..1]), "a?: number | null");
        assert_eq!(
            render_params(None, &params[..2]),
            "a: number | null | undefined, b: string"
        );
        assert_eq!(render_params(None, &[]), "");
        // A receiver comes first, and isn't positional.
        assert_eq!(
            render_params(Some("Point"), &params[..1]),
            "this: Point, a?: number | null"
        );
        assert_eq!(render_params(Some("Point"), &[]), "this: Point");
    }

    #[test]
    fn repaired_param_names_stay_distinct() {
        let params = [
            param("r#in", string),
            param("in_", string),
            param("in_2", string),
        ];
        assert_eq!(
            render_params(None, &params),
            "in_: string, in_2: string, in_22: string"
        );
    }

    #[test]
    fn output_ends_with_an_export_statement() {
        let output = render(&[class("Point", None)]).unwrap();
        assert!(output.contains("\ndeclare class Point {\n"), "{output}");
        assert!(output.ends_with("\nexport {};\n"), "{output}");
    }

    #[test]
    fn names_are_made_valid() {
        assert_eq!(param_name("query", 0), "query");
        assert_eq!(param_name("r#type", 0), "type");
        assert_eq!(param_name("r#in", 0), "in_");
        assert_eq!(property_name("delete"), "delete");
        assert_eq!(property_name("two words"), "\"two words\"");
        // A control character is written as `\uXXXX`: Rust's `\0` followed by
        // a digit would be an octal escape, which strict mode forbids.
        assert_eq!(property_name("\u{0}1"), "\"\\u00001\"");
        assert_eq!(property_name("say \"hi\""), "\"say \\\"hi\\\"\"");
        assert_eq!(
            export_function("tsAdd", "(): void;"),
            "export declare function tsAdd(): void;"
        );
        assert_eq!(
            export_function("delete", "(): void;"),
            "declare function __neon_export_delete(): void;\nexport { __neon_export_delete as delete };"
        );
        assert!(export_function("my-func", "(): void;").starts_with("// neon: omitted"));
    }

    #[test]
    fn unqualify_globals_keeps_shadowed_names_qualified() {
        let shadowed = ["Date".to_string()].into_iter().collect();
        assert_eq!(
            unqualify_globals(
                "f(d: globalThis.Date, m: globalThis.Record<string, Date>): globalThis.Promise<void>;",
                &shadowed
            ),
            "f(d: globalThis.Date, m: Record<string, Date>): Promise<void>;"
        );
        // String literals, comments, and longer identifiers are left alone.
        assert_eq!(
            unqualify_globals(
                "type T = 'globalThis.Uint8Array' | \"it's globalThis.Error\" | x.globalThis.Error; // globalThis.Error\n/* globalThis.Error */ globalThis.Error",
                &shadowed
            ),
            "type T = 'globalThis.Uint8Array' | \"it's globalThis.Error\" | x.globalThis.Error; // globalThis.Error\n/* globalThis.Error */ Error"
        );
        assert_eq!(
            unqualify_globals("'a\\'b' globalThis.Error", &shadowed),
            "'a\\'b' Error"
        );
    }

    #[test]
    fn promise_of_adopts_thenables() {
        assert_eq!(promise_of("number", &[]), "globalThis.Promise<number>");
        assert_eq!(
            promise_of("globalThis.Promise<unknown>", &[]),
            "globalThis.Promise<globalThis.Awaited<globalThis.Promise<unknown>>>"
        );
        assert_eq!(
            promise_of("Lazy | undefined", &["Lazy"]),
            "globalThis.Promise<unknown>"
        );
        assert_eq!(promise_of("object", &[]), "globalThis.Promise<unknown>");
        assert_eq!(
            promise_of("object | undefined", &[]),
            "globalThis.Promise<unknown>"
        );
        // A class that isn't a thenable, or only shares a prefix with one.
        assert_eq!(
            promise_of("LazyBox", &["Lazy"]),
            "globalThis.Promise<LazyBox>"
        );
        // An array of thenables isn't adopted, so it keeps its element type.
        assert_eq!(
            promise_of("Lazy[]", &["Lazy"]),
            "globalThis.Promise<Lazy[]>"
        );
    }

    #[test]
    fn receivers_are_never_nullish() {
        assert_eq!(receiver_type("number | null | undefined"), "number");
        assert_eq!(receiver_type("unknown | undefined"), "unknown");
        assert_eq!(receiver_type("BoxedString"), "BoxedString");
        assert_eq!(receiver_type("undefined"), "never");
        // Only top-level members.
        assert_eq!(
            receiver_type("() => number | undefined"),
            "() => number | undefined"
        );
    }

    #[test]
    fn contains_word_matches_whole_identifiers() {
        assert!(contains_word("x: Buffer", "Buffer"));
        assert!(contains_word("Buffer[]", "Buffer"));
        assert!(!contains_word("x: ArrayBuffer", "Buffer"));
        assert!(!contains_word("BufferLike", "Buffer"));
    }

    #[test]
    fn short_type_name_strips_paths() {
        assert_eq!(short_type_name::<Option<String>>(), "Option<String>");
        assert_eq!(short_type_name::<Arc<Database>>(), "Arc<Database>");
        assert_eq!(short_type_name::<(i32, f64)>(), "(i32, f64)");
    }

    #[test]
    fn sanitize_identifier_strips_invalid_chars() {
        assert_eq!(sanitize_identifier("Database"), "Database");
        assert_eq!(sanitize_identifier("Arc<Database>"), "ArcDatabase");
        assert_eq!(sanitize_identifier("3d"), "_3d");
    }

    #[test]
    fn brands_key_on_the_boxed_payload() {
        // `Boxed<T>` boxes `T`; a bare `Arc<T>` boxes `Arc<T>` itself.
        assert_eq!(
            <Boxed<Database> as TsIntoJs<Builtin>>::ts_into_js(),
            "BoxedDatabase"
        );
        assert_eq!(
            <Arc<Database> as TsIntoJs<Builtin>>::ts_into_js(),
            "BoxedArcDatabase"
        );
        // `Boxed<Arc<T>>` and `Arc<T>` produce the same `JsBox<Arc<T>>`.
        assert_eq!(
            <Boxed<Arc<Database>> as TsIntoJs<Builtin>>::ts_into_js(),
            <Arc<Database> as TsIntoJs<Builtin>>::ts_into_js()
        );
        // `Ref<T>` arguments borrow from the box a returned `RefCell<T>` makes.
        assert_eq!(
            <Ref<'static, Database> as TsFromJs<Builtin>>::ts_from_js(),
            <RefCell<Database> as TsIntoJs<Builtin>>::ts_into_js()
        );

        let mut decls = BTreeMap::new();
        <Arc<Database> as TsIntoJs<Builtin>>::ts_into_js_collect(&mut decls);
        assert_eq!(
            decls.get("BoxedArcDatabase").map(String::as_str),
            Some("interface BoxedArcDatabase { readonly [__neon_tag]: 'Arc<Database>' }")
        );
    }

    #[test]
    fn strict_mode_names_arent_bindings() {
        // `export declare function eval()` is TS1215 in a module.
        assert_eq!(
            export_function("eval", "(): void;"),
            "declare function __neon_export_eval(): void;\nexport { __neon_export_eval as eval };"
        );
        assert_eq!(param_name("arguments", 0), "arguments_");
        // As a member name, `eval` is fine.
        assert_eq!(property_name("eval"), "eval");
    }

    #[test]
    fn identifier_names_follow_unicode_rules() {
        assert!(is_identifier_name("Café"));
        assert!(is_identifier_name("$_x1"));
        assert!(
            is_identifier_name("delete"),
            "reserved words are identifier names"
        );
        assert!(!is_identifier_name("Foo²"));
        assert_eq!(property_name("Foo²"), "\"Foo²\"");
        assert!(export_function("Foo²", "(): void;").starts_with("// neon: omitted"));
    }

    #[test]
    fn brands_escape_quotes() {
        assert_eq!(single_quoted("Arc<Database>"), "'Arc<Database>'");
        assert_eq!(single_quoted("Fn(&'_ str)"), r"'Fn(&\'_ str)'");
        assert_eq!(single_quoted(r"a\b"), r"'a\\b'");
    }

    #[test]
    fn option_differs_by_direction() {
        assert_eq!(
            <Option<f64> as TsFromJs<Builtin>>::ts_from_js(),
            "number | null | undefined"
        );
        assert_eq!(
            <Option<f64> as TsIntoJs<Builtin>>::ts_into_js(),
            "number | undefined"
        );
    }

    #[test]
    fn bare_vec_is_a_typed_array() {
        assert_eq!(
            <Vec<f64> as TsFromJs<Builtin>>::ts_from_js(),
            "globalThis.Float64Array"
        );
        assert_eq!(
            <Vec<u8> as TsIntoJs<Builtin>>::ts_into_js(),
            "globalThis.Uint8Array"
        );
        assert_eq!(
            <Vec<i64> as TsIntoJs<Builtin>>::ts_into_js(),
            "globalThis.BigInt64Array"
        );
        assert_eq!(
            <[u8; 4] as TsIntoJs<Builtin>>::ts_into_js(),
            "globalThis.Uint8Array"
        );
    }

    #[test]
    fn array_extractor_is_a_js_array() {
        assert_eq!(
            <Array<Vec<String>> as TsFromJs<Builtin>>::ts_from_js(),
            "readonly string[]"
        );
        assert_eq!(
            <Array<Vec<Array<Vec<f64>>>> as TsFromJs<Builtin>>::ts_from_js(),
            "readonly (readonly number[])[]"
        );
        assert_eq!(
            <Array<Vec<String>> as TsIntoJs<Builtin>>::ts_into_js(),
            "string[]"
        );
        assert_eq!(
            <Array<Vec<Option<f64>>> as TsIntoJs<Builtin>>::ts_into_js(),
            "(number | undefined)[]"
        );
    }

    #[test]
    fn result_return_is_its_ok_type() {
        assert_eq!(
            <Result<String, String> as TsIntoJs<Builtin>>::ts_into_js(),
            "string"
        );
    }

    #[test]
    fn uint8_arguments_accept_clamped_arrays() {
        use crate::types::extract::Uint8Array;
        assert_eq!(
            <Vec<u8> as TsFromJs<Builtin>>::ts_from_js(),
            "globalThis.Uint8Array | globalThis.Uint8ClampedArray"
        );
        assert_eq!(
            <Uint8Array<Vec<u8>> as TsFromJs<Builtin>>::ts_from_js(),
            "globalThis.Uint8Array | globalThis.Uint8ClampedArray"
        );
        assert_eq!(
            <Uint8Array<Vec<u8>> as TsIntoJs<Builtin>>::ts_into_js(),
            "globalThis.Uint8Array"
        );
        // A handle can be returned as it came in.
        assert_eq!(
            <Handle<'static, JsTypedArray<u8>> as TsIntoJs<Builtin>>::ts_into_js(),
            "globalThis.Uint8Array | globalThis.Uint8ClampedArray"
        );
        assert_eq!(
            <Vec<i8> as TsFromJs<Builtin>>::ts_from_js(),
            "globalThis.Int8Array"
        );
    }

    #[test]
    fn buffer_arguments_accept_any_view() {
        use crate::types::extract::Buffer;
        assert_eq!(
            <Buffer<Vec<u8>> as TsFromJs<Builtin>>::ts_from_js(),
            "globalThis.NodeJS.ArrayBufferView"
        );
        assert_eq!(
            <Buffer<Vec<u8>> as TsIntoJs<Builtin>>::ts_into_js(),
            "globalThis.Buffer"
        );
        assert_eq!(
            <Handle<'static, crate::types::JsBuffer> as TsFromJs<Builtin>>::ts_from_js(),
            "globalThis.NodeJS.ArrayBufferView"
        );
        // A handle can be returned as it came in.
        assert_eq!(
            <Handle<'static, crate::types::JsBuffer> as TsIntoJs<Builtin>>::ts_into_js(),
            "globalThis.NodeJS.ArrayBufferView"
        );
    }

    #[test]
    fn unit() {
        assert_eq!(<() as TsIntoJs<Builtin>>::ts_into_js(), "undefined");
        // Any argument is ignored, including an omitted one.
        assert_eq!(
            <() as TsFromJs<Builtin>>::ts_from_js(),
            "unknown | undefined"
        );
        assert_eq!(
            <Handle<'static, crate::types::JsValue> as TsFromJs<Builtin>>::ts_from_js(),
            "unknown | undefined"
        );
        assert_eq!(
            <Handle<'static, crate::types::JsValue> as TsIntoJs<Builtin>>::ts_into_js(),
            "unknown"
        );
    }

    #[test]
    fn handles() {
        assert_eq!(
            <Handle<'static, crate::types::JsString> as TsFromJs<Builtin>>::ts_from_js(),
            "string"
        );
        assert_eq!(
            <Handle<'static, crate::types::JsValue> as TsIntoJs<Builtin>>::ts_into_js(),
            "unknown"
        );
    }

    #[cfg(feature = "serde")]
    #[test]
    fn json_uses_the_json_type() {
        assert_eq!(
            <Json<Option<f64>> as TsIntoJs<Builtin>>::ts_into_js(),
            "number | null"
        );
    }

    // The `(&probe)` borrow mirrors the macro-emitted call shape.
    #[allow(clippy::needless_borrow)]
    #[test]
    fn bare_probe_falls_back_to_unknown() {
        use super::dispatch::{TsIntoJsFallback, TsIntoJsProbe};
        struct NoImpl;
        let probe = TsIntoJsProbe::<NoImpl, Builtin>::new();
        assert_eq!((&probe).neon_ts_type_of(), "unknown");
        let probe = TsIntoJsProbe::<Option<f64>, Builtin>::new();
        assert_eq!((&probe).neon_ts_type_of(), "number | undefined");
    }
}
