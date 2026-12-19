//! Fixtures for the TypeScript conformance test (`lib/conformance.js`).
//!
//! The test checks that the generated declarations match runtime behavior for
//! every TypeScript shape Neon itself owns: each bare conversion and each
//! built-in JSON shape. For each row there is:
//!
//! - an *argument* export, `conform_arg_*`, which accepts the type and returns
//!   `true`, so the test can see which JavaScript values the runtime accepts;
//! - a *return* export, `conform_ret_*`, which returns the `i`th of a few
//!   representative values, so the test can check each against its
//!   declaration;
//! - for a `Handle` or `Root`, which can be returned as it came in, an *echo*
//!   export, `conform_echo_*`, which returns its argument, so the test can
//!   check every value it accepts against its return type too.
//!
//! Adding a conversion to Neon means adding rows here.

use either::Either;
use neon::prelude::*;
use neon::types::extract::{
    Array, ArrayBuffer, BigInt64Array, BigUint64Array, Buffer, Date, Float32Array, Float64Array,
    Int16Array, Int32Array, Int8Array, Json, Uint16Array, Uint32Array, Uint8Array,
};
use neon::types::{JsBigInt, JsDate, JsTypedArray};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

/// `conform_arg!(name: Type, ...)`: an export accepting `Type`.
macro_rules! conform_arg {
    ($($name:ident: $ty:ty),* $(,)?) => {$(
        #[neon::export]
        fn $name(_x: $ty) -> bool {
            true
        }
    )*};
}

/// `conform_echo_handle!(name: JsType, ...)`: an export returning its
/// `Handle<JsType>` argument.
macro_rules! conform_echo_handle {
    ($($name:ident: $ty:ty),* $(,)?) => {$(
        #[neon::export]
        fn $name<'cx>(_cx: &mut Cx<'cx>, x: Handle<'cx, $ty>) -> Handle<'cx, $ty> {
            x
        }
    )*};
}

/// `conform_echo!(name: Type, ...)`: an export returning its `Type` argument.
macro_rules! conform_echo {
    ($($name:ident: $ty:ty),* $(,)?) => {$(
        #[neon::export]
        fn $name(x: $ty) -> $ty {
            x
        }
    )*};
}

/// `conform_ret! { name: Type = [value, ...], ...; handle rows; root rows; json rows }`:
/// an export returning the `i`th value, plus `conform_ret_variants()`, listing
/// each export's number of values (so the test calls every one). Handle rows
/// return `Handle<Type>` and root rows `Root<Type>`, from closures taking a
/// context. JSON rows are `#[neon::export(json)]` functions.
macro_rules! conform_ret {
    (
        $($name:ident: $ty:ty = [$($value:expr),+ $(,)?]),* $(,)?
        ;
        $($cx_name:ident: $cx_ty:ty = [$($cx_value:expr),+ $(,)?]),* $(,)?
        ;
        $($root_name:ident: $root_ty:ty = [$($root_value:expr),+ $(,)?]),* $(,)?
        ;
        $($json_name:ident: $json_ty:ty = [$($json_value:expr),+ $(,)?]),* $(,)?
    ) => {
        $(
            #[neon::export]
            fn $name(i: u32) -> $ty {
                let values: &[fn() -> $ty] = &[$(|| $value),+];
                (values[i as usize])()
            }
        )*

        // Handle-returning rows need a context to create their values.
        $(
            #[neon::export]
            fn $cx_name<'cx>(cx: &mut Cx<'cx>, i: u32) -> JsResult<'cx, $cx_ty> {
                let values: &[fn(&mut Cx<'cx>) -> JsResult<'cx, $cx_ty>] = &[$($cx_value),+];
                (values[i as usize])(cx)
            }
        )*

        // Root-returning rows, likewise.
        $(
            #[neon::export]
            fn $root_name<'cx>(cx: &mut Cx<'cx>, i: u32) -> NeonResult<Root<$root_ty>> {
                let values: &[fn(&mut Cx<'cx>) -> NeonResult<Root<$root_ty>>] =
                    &[$($root_value),+];
                (values[i as usize])(cx)
            }
        )*

        // Rows from `json` exports, whose return is serialized as JSON.
        $(
            #[neon::export(json)]
            fn $json_name(i: u32) -> $json_ty {
                let values: &[fn() -> $json_ty] = &[$(|| $json_value),+];
                (values[i as usize])()
            }
        )*

        #[neon::export]
        fn conform_ret_variants() -> Json<Vec<(String, usize)>> {
            Json(vec![
                $((
                    neon_name(stringify!($name)),
                    [$(stringify!($value)),+].len(),
                ),)*
                $((
                    neon_name(stringify!($cx_name)),
                    [$(stringify!($cx_value)),+].len(),
                ),)*
                $((
                    neon_name(stringify!($root_name)),
                    [$(stringify!($root_value)),+].len(),
                ),)*
                $((
                    neon_name(stringify!($json_name)),
                    [$(stringify!($json_value)),+].len(),
                ),)*
            ])
        }
    };
}

/// The JavaScript name Neon exports a function under (camel case).
fn neon_name(rust_name: &str) -> String {
    let mut out = String::new();
    let mut upper = false;
    for c in rust_name.chars() {
        if c == '_' {
            upper = true;
        } else if upper {
            out.extend(c.to_uppercase());
            upper = false;
        } else {
            out.push(c);
        }
    }
    out
}

// ——— Arguments ———

conform_arg! {
    conform_arg_f64: f64,
    conform_arg_i32: i32,
    conform_arg_u32: u32,
    conform_arg_bool: bool,
    conform_arg_string: String,
    conform_arg_unit: (),
    conform_arg_date: Date,
    conform_arg_option_f64: Option<f64>,
    conform_arg_either_f64_string: Either<f64, String>,
    conform_arg_array_f64: Array<Vec<f64>>,

    // `Vec<T>` crosses as a typed array.
    conform_arg_vec_i8: Vec<i8>,
    conform_arg_vec_u8: Vec<u8>,
    conform_arg_vec_i16: Vec<i16>,
    conform_arg_vec_u16: Vec<u16>,
    conform_arg_vec_i32: Vec<i32>,
    conform_arg_vec_u32: Vec<u32>,
    conform_arg_vec_f32: Vec<f32>,
    conform_arg_vec_f64: Vec<f64>,
    conform_arg_vec_i64: Vec<i64>,
    conform_arg_vec_u64: Vec<u64>,

    conform_arg_array_buffer: ArrayBuffer<Vec<u8>>,
    conform_arg_buffer: Buffer<Vec<u8>>,
    conform_arg_int8_array: Int8Array<Vec<i8>>,
    conform_arg_uint8_array: Uint8Array<Vec<u8>>,
    conform_arg_int16_array: Int16Array<Vec<i16>>,
    conform_arg_uint16_array: Uint16Array<Vec<u16>>,
    conform_arg_int32_array: Int32Array<Vec<i32>>,
    conform_arg_uint32_array: Uint32Array<Vec<u32>>,
    conform_arg_float32_array: Float32Array<Vec<f32>>,
    conform_arg_float64_array: Float64Array<Vec<f64>>,
    conform_arg_big_int64_array: BigInt64Array<Vec<i64>>,
    conform_arg_big_uint64_array: BigUint64Array<Vec<u64>>,


    // Wrappers behind aliases that change the payload (see `aliases`).
    conform_arg_json_vec_alias: aliases::Json<f64>,
    conform_arg_option_array_alias: array_option::Option<Json<f64>>,

    // Built-in JSON shapes.
    conform_arg_json_f64: Json<f64>,
    conform_arg_json_f32: Json<f32>,
    conform_arg_json_i8: Json<i8>,
    conform_arg_json_u8: Json<u8>,
    conform_arg_json_i32: Json<i32>,
    conform_arg_json_u32: Json<u32>,
    conform_arg_json_i64: Json<i64>,
    conform_arg_json_u64: Json<u64>,
    conform_arg_json_string: Json<String>,
    conform_arg_json_bool: Json<bool>,
    conform_arg_json_unit: Json<()>,
    conform_arg_json_option_f64: Json<Option<f64>>,
    conform_arg_json_vec_f64: Json<Vec<f64>>,
    conform_arg_json_hash_set: Json<HashSet<String>>,
    conform_arg_json_btree_set: Json<BTreeSet<String>>,
    conform_arg_json_map: Json<HashMap<String, f64>>,
    conform_arg_json_btree_map: Json<BTreeMap<String, f64>>,
    conform_arg_json_tuple: Json<(f64, String)>,
    conform_arg_json_triple: Json<(f64, String, bool)>,
    // serde's transparent wrappers, sized and unsized.
    conform_arg_json_box: Json<Box<f64>>,
    conform_arg_json_box_str: Json<Box<str>>,
    conform_arg_json_box_slice: Json<Box<[f64]>>,
    conform_arg_json_arc: Json<Arc<f64>>,
    conform_arg_json_arc_str: Json<Arc<str>>,
    conform_arg_json_rc: Json<Rc<f64>>,
    conform_arg_json_ref_cell: Json<RefCell<f64>>,
    conform_arg_json_result: Json<Result<f64, String>>,
}

conform_echo! {
    conform_echo_root_object: Root<JsObject>,
    conform_echo_root_uint8_array: Root<JsTypedArray<u8>>,
    conform_echo_root_buffer: Root<JsBuffer>,
}

conform_echo_handle! {
    conform_echo_handle_value: JsValue,
    conform_echo_handle_string: JsString,
    conform_echo_handle_number: JsNumber,
    conform_echo_handle_boolean: JsBoolean,
    conform_echo_handle_null: JsNull,
    conform_echo_handle_undefined: JsUndefined,
    conform_echo_handle_array: JsArray,
    conform_echo_handle_object: JsObject,
    conform_echo_handle_function: JsFunction,
    conform_echo_handle_promise: JsPromise,
    conform_echo_handle_array_buffer: JsArrayBuffer,
    conform_echo_handle_buffer: JsBuffer,
    conform_echo_handle_error: JsError,
    conform_echo_handle_date: JsDate,
    conform_echo_handle_big_int: JsBigInt,
    conform_echo_handle_int8_array: JsTypedArray<i8>,
    conform_echo_handle_uint8_array: JsTypedArray<u8>,
    conform_echo_handle_int16_array: JsTypedArray<i16>,
    conform_echo_handle_uint16_array: JsTypedArray<u16>,
    conform_echo_handle_int32_array: JsTypedArray<i32>,
    conform_echo_handle_uint32_array: JsTypedArray<u32>,
    conform_echo_handle_float32_array: JsTypedArray<f32>,
    conform_echo_handle_float64_array: JsTypedArray<f64>,
    conform_echo_handle_big_int64_array: JsTypedArray<i64>,
    conform_echo_handle_big_uint64_array: JsTypedArray<u64>,
}

// ——— Returns ———

static STATIC_F64S: [f64; 2] = [1.0, 2.0];
static STATIC_STRING: String = String::new();
static STATIC_JSON: Json<(f64, String)> = Json((1.0, String::new()));
static STATIC_JSON_SLICE: Json<&[f64]> = Json(&STATIC_F64S);

conform_ret! {
    conform_ret_f64: f64 = [1.5, f64::NAN, f64::INFINITY],
    conform_ret_f32: f32 = [1.5],
    conform_ret_i32: i32 = [-1],
    conform_ret_u32: u32 = [7],
    conform_ret_i8: i8 = [-1],
    conform_ret_u8: u8 = [255],
    conform_ret_i16: i16 = [-1],
    conform_ret_u16: u16 = [65535],
    conform_ret_bool: bool = [true],
    conform_ret_string: String = [String::from("s")],
    conform_ret_str: &'static str = ["s"],
    conform_ret_string_ref: &'static String = [&STATIC_STRING],
    conform_ret_unit: () = [()],
    conform_ret_date: Date = [Date(0.0)],
    conform_ret_option_f64: Option<f64> = [Some(1.0), None],
    conform_ret_result_vec_alias: aliases::Result<f64> = [Ok(vec![3.0])],
    conform_ret_json_vec_alias: aliases::Json<f64> = [Json(vec![1.0])],
    conform_ret_option_array_alias: array_option::Option<Json<f64>> = [Array(vec![Json(1.0)])],
    conform_ret_box_f64: Box<f64> = [Box::new(1.5)],
    conform_ret_result_f64: Result<f64, String> = [Ok(1.0)],
    conform_ret_either_f64_string: Either<f64, String> = [
        Either::Left(1.0),
        Either::Right(String::from("s")),
    ],
    conform_ret_array_f64: Array<Vec<f64>> = [Array(vec![1.0, 2.0])],

    conform_ret_vec_i8: Vec<i8> = [vec![-1]],
    conform_ret_vec_u8: Vec<u8> = [vec![1]],
    conform_ret_vec_i16: Vec<i16> = [vec![-1]],
    conform_ret_vec_u16: Vec<u16> = [vec![1]],
    conform_ret_vec_i32: Vec<i32> = [vec![-1]],
    conform_ret_vec_u32: Vec<u32> = [vec![1]],
    conform_ret_vec_f32: Vec<f32> = [vec![1.5]],
    conform_ret_vec_f64: Vec<f64> = [vec![1.5]],
    conform_ret_vec_i64: Vec<i64> = [vec![-1]],
    conform_ret_vec_u64: Vec<u64> = [vec![1]],
    conform_ret_slice_f64: &'static [f64] = [&STATIC_F64S],
    conform_ret_array_of_f64: [f64; 2] = [[1.0, 2.0]],

    conform_ret_array_buffer: ArrayBuffer<Vec<u8>> = [ArrayBuffer(vec![1, 2])],
    conform_ret_buffer: Buffer<Vec<u8>> = [Buffer(vec![1, 2])],
    conform_ret_int8_array: Int8Array<Vec<i8>> = [Int8Array(vec![-1])],
    conform_ret_uint8_array: Uint8Array<Vec<u8>> = [Uint8Array(vec![1])],
    conform_ret_int16_array: Int16Array<Vec<i16>> = [Int16Array(vec![-1])],
    conform_ret_uint16_array: Uint16Array<Vec<u16>> = [Uint16Array(vec![1])],
    conform_ret_int32_array: Int32Array<Vec<i32>> = [Int32Array(vec![-1])],
    conform_ret_uint32_array: Uint32Array<Vec<u32>> = [Uint32Array(vec![1])],
    conform_ret_float32_array: Float32Array<Vec<f32>> = [Float32Array(vec![1.5])],
    conform_ret_float64_array: Float64Array<Vec<f64>> = [Float64Array(vec![1.5])],
    conform_ret_big_int64_array: BigInt64Array<Vec<i64>> = [BigInt64Array(vec![-1])],
    conform_ret_big_uint64_array: BigUint64Array<Vec<u64>> = [BigUint64Array(vec![1])],

    // Built-in JSON shapes.
    conform_ret_json_f64: Json<f64> = [Json(1.5), Json(f64::NAN)],
    conform_ret_json_f32: Json<f32> = [Json(1.5), Json(f32::NAN)],
    conform_ret_json_i8: Json<i8> = [Json(i8::MIN)],
    conform_ret_json_u8: Json<u8> = [Json(u8::MAX)],
    conform_ret_json_i32: Json<i32> = [Json(i32::MIN)],
    conform_ret_json_u32: Json<u32> = [Json(u32::MAX)],
    conform_ret_json_i64: Json<i64> = [Json(i64::MIN)],
    conform_ret_json_u64: Json<u64> = [Json(u64::MAX)],
    conform_ret_json_string: Json<String> = [Json(String::from("s"))],
    conform_ret_json_bool: Json<bool> = [Json(true)],
    conform_ret_json_unit: Json<()> = [Json(())],
    conform_ret_json_option_f64: Json<Option<f64>> = [Json(Some(1.0)), Json(None)],
    conform_ret_json_vec_f64: Json<Vec<f64>> = [Json(vec![1.0, 2.0])],
    conform_ret_json_slice: &'static Json<&'static [f64]> = [&STATIC_JSON_SLICE],
    conform_ret_json_ref: &'static Json<(f64, String)> = [&STATIC_JSON],
    conform_ret_json_hash_set: Json<HashSet<String>> = [
        Json(HashSet::from([String::from("a")])),
    ],
    conform_ret_json_btree_set: Json<BTreeSet<String>> = [
        Json(BTreeSet::from([String::from("a")])),
    ],
    conform_ret_json_map: Json<HashMap<String, f64>> = [
        Json(HashMap::from([(String::from("a"), 1.0)])),
    ],
    // Non-string keys still serialize as strings.
    conform_ret_json_btree_map: Json<BTreeMap<u32, f64>> = [
        Json(BTreeMap::from([(1, 1.0)])),
    ],
    conform_ret_json_tuple: Json<(f64, String)> = [Json((1.0, String::from("s")))],
    conform_ret_json_triple: Json<(f64, String, bool)> = [
        Json((1.0, String::from("s"), true)),
    ],
    conform_ret_json_box: Json<Box<f64>> = [Json(Box::new(1.5))],
    conform_ret_json_box_str: Json<Box<str>> = [Json(Box::from("s"))],
    conform_ret_json_box_slice: Json<Box<[f64]>> = [Json(Box::from([1.0, 2.0]))],
    conform_ret_json_arc: Json<Arc<f64>> = [Json(Arc::new(1.5))],
    conform_ret_json_arc_str: Json<Arc<str>> = [Json(Arc::from("s"))],
    conform_ret_json_rc: Json<Rc<f64>> = [Json(Rc::new(1.5))],
    conform_ret_json_ref_cell: Json<RefCell<f64>> = [Json(RefCell::new(1.5))],
    conform_ret_json_result: Json<Result<f64, String>> = [
        Json(Ok(1.0)),
        Json(Err(String::from("e"))),
    ],
    ;
    conform_ret_handle_value: JsValue = [|cx| Ok(cx.number(1).upcast())],
    conform_ret_handle_string: JsString = [|cx| Ok(cx.string("s"))],
    conform_ret_handle_number: JsNumber = [|cx| Ok(cx.number(1))],
    conform_ret_handle_boolean: JsBoolean = [|cx| Ok(cx.boolean(true))],
    conform_ret_handle_null: JsNull = [|cx| Ok(cx.null())],
    conform_ret_handle_undefined: JsUndefined = [|cx| Ok(cx.undefined())],
    conform_ret_handle_array: JsArray = [|cx| Ok(cx.empty_array())],
    conform_ret_handle_object: JsObject = [|cx| Ok(cx.empty_object())],
    conform_ret_handle_function: JsFunction = [|cx| {
        JsFunction::new(cx, |mut cx| Ok(cx.undefined()))
    }],
    conform_ret_handle_promise: JsPromise = [|cx| {
        let (deferred, promise) = cx.promise();
        let value = cx.undefined();
        deferred.resolve(cx, value);
        Ok(promise)
    }],
    conform_ret_handle_array_buffer: JsArrayBuffer = [|cx| JsArrayBuffer::new(cx, 2)],
    conform_ret_handle_buffer: JsBuffer = [|cx| JsBuffer::new(cx, 2)],
    conform_ret_handle_error: JsError = [|cx| cx.error("e")],
    conform_ret_handle_date: JsDate = [|cx| Ok(JsDate::new_lossy(cx, 0.0))],
    conform_ret_handle_big_int: JsBigInt = [|cx| Ok(JsBigInt::from_i64(cx, 10))],
    conform_ret_handle_int8_array: JsTypedArray<i8> = [|cx| JsTypedArray::from_slice(cx, &[-1])],
    conform_ret_handle_uint8_array: JsTypedArray<u8> = [|cx| JsTypedArray::from_slice(cx, &[1])],
    conform_ret_handle_int16_array: JsTypedArray<i16> = [|cx| JsTypedArray::from_slice(cx, &[-1])],
    conform_ret_handle_uint16_array: JsTypedArray<u16> = [|cx| JsTypedArray::from_slice(cx, &[1])],
    conform_ret_handle_int32_array: JsTypedArray<i32> = [|cx| JsTypedArray::from_slice(cx, &[-1])],
    conform_ret_handle_uint32_array: JsTypedArray<u32> = [|cx| JsTypedArray::from_slice(cx, &[1])],
    conform_ret_handle_float32_array: JsTypedArray<f32> = [|cx| JsTypedArray::from_slice(cx, &[1.5])],
    conform_ret_handle_float64_array: JsTypedArray<f64> = [|cx| JsTypedArray::from_slice(cx, &[1.5])],
    conform_ret_handle_big_int64_array: JsTypedArray<i64> = [|cx| JsTypedArray::from_slice(cx, &[-1])],
    conform_ret_handle_big_uint64_array: JsTypedArray<u64> = [|cx| JsTypedArray::from_slice(cx, &[1])],
    ;
    conform_ret_root_object: JsObject = [|cx| Ok(cx.empty_object().root(cx))],
    conform_ret_root_uint8_array: JsTypedArray<u8> = [|cx| {
        Ok(JsTypedArray::<u8>::from_slice(cx, &[1])?.root(cx))
    }],
    ;
    // A returned `Result` is peeled by type, behind an alias too.
    conform_ret_json_export_result: Result<f64, String> = [Ok(1.5)],
    conform_ret_json_export_result_alias: ApiResult<f64> = [Ok(1.5)],
    conform_ret_json_export_vec: Vec<f64> = [vec![1.5]],
    conform_ret_json_export_result_vec_alias: aliases::Result<f64> = [Ok(vec![3.0])],
}

// JSON `Option` arguments behind aliases accept `undefined` and omission,
// like the spelled-out forms.
type Maybe<T> = Option<T>;
type JsonMaybe<T> = Json<Option<T>>;

#[neon::export(json)]
fn conform_arg_json_maybe_alias(_x: Maybe<f64>) -> bool {
    true
}

#[neon::export]
fn conform_arg_json_option_alias(_x: JsonMaybe<f64>) -> bool {
    true
}

/// Aliases spelled like Neon's wrappers but with a different payload (or no
/// wrapper at all), which the macro must not describe by their spelling.
mod aliases {
    pub type Result<T> = std::result::Result<Vec<T>, String>;
    pub type Json<T> = neon::types::extract::Json<Vec<T>>;
    pub type Option<T> = Vec<T>;
    pub type LazyLock<T> = std::option::Option<T>;

    #[neon::export(json)]
    fn conform_arg_json_option_vec_alias(_x: Option<f64>) -> bool {
        true
    }

    #[neon::export]
    const CONFORM_LAZY_LOCK_ALIAS: LazyLock<u32> = None;
}

mod array_option {
    pub type Option<T> = neon::types::extract::Array<Vec<T>>;
}

/// A `Result` alias whose name doesn't say `Result`.
type ApiResult<T> = Result<T, String>;

// A type named `Json` that isn't Neon's: not a JSON conversion.
mod shadowed_json {
    type Json<T> = Vec<T>;

    #[neon::export]
    fn conform_echo_shadowed_json(x: Json<f64>) -> Json<f64> {
        x
    }
}
