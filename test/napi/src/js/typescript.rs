// Test module for TypeScript declaration generation.
// These exports exist solely to verify .d.ts output.

use indexmap::IndexMap;
use neon::types::extract::Json;
use neon::types::extract::{Array, Boxed, Buffer};
use neon::{handle::Handle, types::JsFunction};
use neon_ts_rs::UseTsRs as _;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

// --- Stage 2: Derived types ---

#[derive(Serialize, Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct SearchResult {
    pub doc_id: u32,
    pub score: f64,
    // Exercises `#[serde(skip)]` (left out of the declaration); never read.
    #[serde(skip)]
    #[allow(dead_code)]
    pub internal: Vec<u8>,
    #[serde(default)]
    pub highlights: Vec<String>,
}

#[derive(Serialize, Deserialize, ts_rs::TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Shape {
    Circle {
        radius: f64,
    },
    Rectangle {
        width: f64,
        height: f64,
    },
    #[serde(rename = "dot")]
    Point,
}

#[derive(Serialize, Deserialize, ts_rs::TS)]
pub struct Config {
    pub name: String,
    // `globalThis.`, because the file also declares a type named `Record` (see
    // `JsonRecord`) that a plain `Record` would mean.
    #[ts(type = "globalThis.Record<string, unknown>")]
    pub metadata: serde_json::Value,
}

// A simple opaque type. Boxed values are branded by the Rust type inside the
// `JsBox`, so no TypeScript impl is needed.
pub struct Database;

impl neon::types::Finalize for Database {}

#[neon::export]
fn ts_add(a: f64, b: f64) -> f64 {
    a + b
}

#[neon::export]
fn ts_greet(name: String) -> String {
    format!("Hello, {name}!")
}

#[neon::export]
fn ts_is_even(n: f64) -> bool {
    (n as i64) % 2 == 0
}

// Bare `Option`: `TryIntoJs` produces `undefined` for `None`, and `TryFromJs`
// accepts `null` or `undefined`.
#[neon::export]
fn ts_maybe_number(flag: bool) -> Option<f64> {
    flag.then_some(42.0)
}

#[neon::export]
fn ts_optional_arg(x: Option<f64>) -> f64 {
    x.unwrap_or(-1.0)
}

// An optional argument followed by a required one can't be declared optional.
#[neon::export]
fn ts_optional_then_required(x: Option<f64>, y: f64) -> f64 {
    x.unwrap_or(0.0) + y
}

// `Json<Option<T>>` also accepts an omitted argument: `Json` deserializes
// `undefined` as a unit, which `Option` reads as `None`.
#[neon::export]
fn ts_json_optional_arg(Json(x): Json<Option<f64>>) -> f64 {
    x.unwrap_or(-1.0)
}

// So does an `Option` argument of a `json` export, which is extracted the same way.
#[neon::export(json)]
fn ts_json_item_optional_arg(x: Option<f64>) -> f64 {
    x.unwrap_or(-1.0)
}

// The same `Option` through JSON: serde_json produces `null` for `None`.
#[neon::export(json)]
fn ts_json_maybe_number(flag: bool) -> Option<f64> {
    flag.then_some(42.0)
}

// A bare `Vec<f64>` is a `Float64Array` in both directions.
#[neon::export]
fn ts_typed_array(xs: Vec<f64>) -> Vec<f64> {
    xs.into_iter().map(|x| x * 2.0).collect()
}

// The JSON path serializes the implicit `()` to `null`.
#[neon::export(json)]
fn ts_json_unit() {}

#[neon::export(task)]
fn ts_async_add(a: f64, b: f64) -> f64 {
    a + b
}

// Async function returning unit should render as Promise<void>, not
// Promise<undefined>.
#[neon::export(task)]
fn ts_async_noop() {}

#[neon::export(name = "tsRenamedFunc")]
fn ts_renamed(x: f64) -> f64 {
    x
}

#[neon::export]
fn ts_create_db() -> Arc<Database> {
    Arc::new(Database)
}

#[neon::export]
fn ts_query_db(_db: Arc<Database>, _query: String) -> String {
    String::new()
}

// `Boxed<T>` boxes `T` itself, so it gets a different brand than `Arc<T>`.
#[neon::export]
fn ts_create_boxed_db() -> Boxed<Database> {
    Boxed(Database)
}

#[neon::export]
fn ts_no_args_or_return() {}

#[neon::export(json)]
fn ts_search(query: String) -> SearchResult {
    SearchResult {
        doc_id: 1,
        score: 0.95,
        internal: vec![],
        highlights: vec![query],
    }
}

#[neon::export(json)]
fn ts_create_shape(kind: String) -> Shape {
    match kind.as_str() {
        "circle" => Shape::Circle { radius: 1.0 },
        _ => Shape::Rectangle {
            width: 1.0,
            height: 2.0,
        },
    }
}

#[neon::export(json)]
fn ts_get_config() -> Config {
    Config {
        name: "default".into(),
        metadata: serde_json::json!({}),
    }
}

// --- Stage 4: Extended enum representations ---

// Externally tagged enum (serde default)
#[derive(Serialize, Deserialize, ts_rs::TS)]
pub enum ExternalMsg {
    Quit,
    Echo(String),
    Move { x: f64, y: f64 },
}

// Adjacently tagged enum
#[derive(Serialize, Deserialize, ts_rs::TS)]
#[serde(tag = "type", content = "data")]
pub enum ApiResponse {
    Success(String),
    Error { code: u32, message: String },
    Loading,
}

// Untagged enum
#[derive(Serialize, Deserialize, ts_rs::TS)]
#[serde(untagged)]
pub enum StringOrNumber {
    Str(String),
    Num(f64),
}

#[neon::export(json)]
fn ts_send_message(kind: String) -> ExternalMsg {
    match kind.as_str() {
        "quit" => ExternalMsg::Quit,
        "echo" => ExternalMsg::Echo("hello".into()),
        _ => ExternalMsg::Move { x: 1.0, y: 2.0 },
    }
}

#[neon::export(json)]
fn ts_api_response(ok: bool) -> ApiResponse {
    if ok {
        ApiResponse::Success("ok".into())
    } else {
        ApiResponse::Error {
            code: 404,
            message: "not found".into(),
        }
    }
}

#[neon::export(json)]
fn ts_parse_value(input: String) -> StringOrNumber {
    match input.parse::<f64>() {
        Ok(n) => StringOrNumber::Num(n),
        Err(_) => StringOrNumber::Str(input),
    }
}

#[neon::export(json)]
fn ts_get_any_value() -> serde_json::Value {
    serde_json::json!({"key": "value"})
}

// --- Stage 4b: Flatten and generics ---

// Flatten: intersection types
#[derive(Serialize, Deserialize, ts_rs::TS)]
pub struct Pagination {
    pub page: u32,
    pub per_page: u32,
}

#[derive(Serialize, Deserialize, ts_rs::TS)]
pub struct UserList {
    pub users: Vec<String>,
    #[serde(flatten)]
    pub pagination: Pagination,
}

// Generic struct
#[derive(Serialize, Deserialize, ts_rs::TS)]
pub struct Envelope<T> {
    pub data: T,
    pub timestamp: f64,
}

#[neon::export(json)]
fn ts_get_user_list() -> UserList {
    UserList {
        users: vec!["alice".into()],
        pagination: Pagination {
            page: 1,
            per_page: 10,
        },
    }
}

#[neon::export(json)]
fn ts_get_string_envelope() -> Envelope<String> {
    Envelope {
        data: "hello".into(),
        timestamp: 1.0,
    }
}

#[neon::export(json)]
fn ts_get_number_envelope() -> Envelope<f64> {
    Envelope {
        data: 42.0,
        timestamp: 2.0,
    }
}

// --- Stage 4c: Exercise built-in TypeScript impls that the type-mapping tests
// missed (HashMap, tuples, nested generics, manual TypeScript impl with ts_decl). ---

#[neon::export(json)]
fn ts_get_scores() -> std::collections::HashMap<String, f64> {
    let mut m = std::collections::HashMap::new();
    m.insert("alice".into(), 0.9);
    m
}

// A map with a non-string key: JSON stringifies the keys, so the TS type must
// still be `Record<string, V>` (not `Record<number, V>`).
#[neon::export(json)]
fn ts_get_counts() -> std::collections::HashMap<u32, f64> {
    std::collections::HashMap::new()
}

#[neon::export(json)]
fn ts_get_pair() -> (f64, String) {
    (1.0, "one".into())
}

#[neon::export(json)]
fn ts_get_triple() -> (f64, String, bool) {
    (1.0, "one".into(), true)
}

#[neon::export(json)]
fn ts_get_nested() -> std::collections::HashMap<String, Vec<f64>> {
    std::collections::HashMap::new()
}

// Manual `TsJson` impl with a custom `ts_json_decl` (not just a name): exercises
// the trait's default `ts_json_collect` and the generator's interface-dedup path.
pub struct GeoPoint {
    pub lat: f64,
    pub lng: f64,
}

impl neon::typescript::TsJson for GeoPoint {
    fn ts_json() -> std::borrow::Cow<'static, str> {
        "GeoPoint".into()
    }
    fn ts_json_decl() -> Option<std::borrow::Cow<'static, str>> {
        Some("interface GeoPoint {\n  lat: number;\n  lng: number;\n}".into())
    }
}

impl serde::Serialize for GeoPoint {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut st = s.serialize_struct("GeoPoint", 2)?;
        st.serialize_field("lat", &self.lat)?;
        st.serialize_field("lng", &self.lng)?;
        st.end()
    }
}

impl<'de> serde::Deserialize<'de> for GeoPoint {
    fn deserialize<D: serde::Deserializer<'de>>(_d: D) -> Result<Self, D::Error> {
        // Test fixtures only construct, never deserialize.
        Ok(GeoPoint { lat: 0.0, lng: 0.0 })
    }
}

#[neon::export(json)]
fn ts_get_point() -> GeoPoint {
    GeoPoint {
        lat: 37.5,
        lng: -122.3,
    }
}

// --- Foreign type as a JSON payload ---
//
// `IndexMap` has no `TsJson` impl, only `ts_rs::TS`. As a JSON payload it would
// fall back to `unknown` (and drop `FieldDescriptor`) without the adapter's
// provider (selected by `use neon_ts_rs::UseTsRs as _;` above).
#[derive(Serialize, Deserialize, ts_rs::TS)]
pub struct FieldDescriptor {
    pub name: String,
    pub required: bool,
}

#[neon::export]
fn ts_index_map() -> Json<IndexMap<String, FieldDescriptor>> {
    unimplemented!()
}

// A returned `Result` is control flow: the `Err` is thrown, so only the `Ok`
// type is declared (not ts-rs's serde shape `{ Ok: T } | { Err: E }`).
#[neon::export(json)]
fn ts_json_fallible() -> Result<IndexMap<String, FieldDescriptor>, String> {
    Err("nope".into())
}

#[neon::export]
fn ts_bare_fallible_json() -> Result<Json<IndexMap<String, FieldDescriptor>>, String> {
    Err("nope".into())
}

// --- Attributes: ts_skip, ts_returns, per-param ts_type ---

#[neon::export(ts_skip)]
fn ts_skipped_function() -> String {
    "internal".into()
}

#[neon::export(ts_returns = "bigint")]
fn ts_returns_override() -> f64 {
    42.0
}

// `ts_returns` is the whole declared return type, so an async export writes the
// `Promise` itself (and it isn't wrapped again).
#[neon::export(task, ts_returns = "Promise<bigint>")]
fn ts_task_returns_override() -> f64 {
    42.0
}

#[neon::export]
fn ts_bigint_return<'cx>(
    cx: &mut neon::context::FunctionContext<'cx>,
) -> neon::result::JsResult<'cx, neon::types::JsBigInt> {
    Ok(neon::types::JsBigInt::from_i64(cx, 42))
}

#[neon::export]
fn ts_handle_string_return<'cx>(
    cx: &mut neon::context::FunctionContext<'cx>,
) -> neon::result::JsResult<'cx, neon::types::JsString> {
    use neon::context::Context;
    Ok(cx.string("hi"))
}

// A class only Rust constructs: its `#[neon::class]` block has no `new`, so
// JavaScript's constructor throws, and it's declared `private constructor();`.
// Rust's constructor, in a separate `impl` block, takes a type with no
// JavaScript conversion.
pub struct PrivateCtorSeed;

pub struct PrivateCtor;

impl PrivateCtor {
    pub fn new(_seed: PrivateCtorSeed) -> Self {
        PrivateCtor
    }
}

#[neon::export(class)]
impl PrivateCtor {
    pub fn ping(&self) -> String {
        "pong".into()
    }
}

#[neon::export]
fn ts_make_private_ctor() -> PrivateCtor {
    PrivateCtor::new(PrivateCtorSeed)
}

// Bare `#[neon::class]`es take `ts_skip`, and a private constructor (no `new`
// in the class block) works the same way. (Neither is exported by Neon, so both
// are declared without `export`.)
#[derive(Clone)]
pub struct BareSkipped;

#[neon::class(ts_skip)]
impl BareSkipped {
    pub fn new() -> Self {
        BareSkipped
    }
}

#[derive(Clone)]
pub struct BarePrivateCtor;

#[neon::class]
impl BarePrivateCtor {}

// Refer to both, so they'd be declared if they weren't skipped.
#[neon::export]
fn ts_bare_classes(_skipped: BareSkipped) -> BarePrivateCtor {
    BarePrivateCtor
}

#[neon::export]
fn ts_param_override(#[neon(ts_type = "ReadonlyArray<number>")] xs: Array<Vec<f64>>) -> f64 {
    xs.0.iter().sum()
}

pub struct Hidden;

#[neon::export(class, ts_skip)]
impl Hidden {
    pub fn new() -> Self {
        Hidden
    }
}

// References a skipped class: there's no `declare class Hidden` to point to, so
// this must declare `unknown` (naming `Hidden` would make the whole file fail
// to typecheck).
#[neon::export]
fn ts_make_hidden() -> Hidden {
    Hidden
}

pub struct Renamed;

// Renamed at runtime: the declarations use the runtime names.
#[neon::export(class, name = "PublicName")]
impl Renamed {
    pub fn new() -> Self {
        Renamed
    }

    #[neon(ts_skip)]
    pub fn ts_internal_method(&self) -> f64 {
        0.0
    }

    #[neon(name = "publicName")]
    pub fn ts_renamed_method(&self) -> String {
        "ok".into()
    }

    #[neon(ts_returns = "bigint")]
    pub fn ts_method_returns(&self) -> f64 {
        0.0
    }
}

// A recursive type at a JSON boundary. Declarations are generated at module
// init, so a collector that recursed forever here would crash `require()`.
#[derive(Serialize, Deserialize, ts_rs::TS)]
pub struct TreeNode {
    pub label: String,
    pub children: Vec<TreeNode>,
}

#[neon::export(json)]
fn ts_tree() -> TreeNode {
    TreeNode {
        label: "root".into(),
        children: vec![],
    }
}

// Per-parameter `#[neon(ts_type = "...")]` overrides on a class constructor and
// method (these used to fail to compile: the class macro left the attribute on
// the re-emitted parameters).
#[derive(Clone)]
pub struct ParamOverrides;

#[neon::export(class)]
impl ParamOverrides {
    #[neon(task, ts_returns = "Promise<bigint>")]
    pub fn later(self) -> f64 {
        0.0
    }

    pub fn new(#[neon(ts_type = "number | undefined")] _seed: Option<f64>) -> Self {
        ParamOverrides
    }

    pub fn sum(&self, #[neon(ts_type = "ReadonlyArray<number>")] xs: Array<Vec<f64>>) -> f64 {
        xs.0.iter().sum()
    }

    // A method name that isn't an identifier: quoted in the generated JS and
    // in the declaration.
    #[neon(name = "two words")]
    pub fn two_words(&self) -> f64 {
        2.0
    }

    // A name with a control character followed by a digit: quoting it with
    // Rust's `Debug` format would emit `"\01"`, an octal escape that strict
    // mode forbids.
    #[neon(name = "\u{0}1")]
    pub fn control_char_name(&self) -> f64 {
        3.0
    }
}

// A Node `Buffer`, which needs Node's types: the output references them itself.
#[neon::export]
fn ts_echo_buffer(b: Buffer<Vec<u8>>) -> Buffer<Vec<u8>> {
    b
}

// Names that aren't valid TypeScript identifiers must not break the file.

// A reserved word: declared under an internal name and re-exported as `delete`.
#[neon::export(name = "delete")]
fn ts_delete() -> f64 {
    1.0
}

// Not an identifier at all: omitted from the declarations (with a comment).
#[neon::export(name = "my-func")]
fn ts_dash() -> f64 {
    2.0
}

// Raw identifiers and reserved words as parameter names.
#[neon::export]
fn ts_keyword_params(r#type: String, r#in: f64) -> f64 {
    r#type.len() as f64 + r#in
}

// Names that collide once repaired: `r#in` becomes `in_`, like the second one.
#[neon::export]
fn ts_colliding_params(r#in: f64, in_: f64) -> f64 {
    r#in + in_
}

// A module whose only TypeScript-related import is the `neon_ts_rs` prelude.
// Its type derives only ts-rs's `TS`, and appears as `Option<Json<T>>`, which
// the prelude's provider describes.
mod prelude_only {
    use neon::types::extract::Json;
    use neon_ts_rs::prelude::*;
    use serde::{Deserialize, Serialize};

    #[derive(Serialize, Deserialize, TS)]
    #[serde(rename_all = "camelCase")]
    pub struct PreludeOptions {
        pub max_hits: u32,
    }

    #[neon::export]
    fn ts_prelude_optional(options: Option<Json<PreludeOptions>>) -> Option<Json<PreludeOptions>> {
        options
    }
}

// A higher-ranked type written inline (not behind an alias): the `for<'a>`
// binder must survive the macro's lifetime rewriting, or this doesn't compile.
// (An alias would hide the binder from the macro, defeating the test.)
#[allow(clippy::type_complexity)]
#[neon::export]
fn ts_make_callback() -> Arc<Box<dyn for<'a> Fn(&'a str) -> u32 + Send + Sync>> {
    Arc::new(Box::new(|s: &str| s.len() as u32))
}

#[allow(clippy::type_complexity)]
#[neon::export]
fn ts_call_callback(f: Arc<Box<dyn for<'a> Fn(&'a str) -> u32 + Send + Sync>>, s: String) -> u32 {
    f(&s)
}

// A JSON value holding a `Result` is serialized whole (`{ "Ok": 1 }`), unlike a
// returned `Result`, whose `Err` is thrown. A bare one still converts like a
// returned `Result`.
#[neon::export(json)]
const TS_JSON_STATUS: Result<u32, &str> = Ok(1);

#[neon::export]
const TS_BARE_STATUS: Result<f64, &str> = Ok(2.0);

pub struct StatusHolder;

#[neon::export(class)]
impl StatusHolder {
    #[neon(json)]
    const STATUS: Result<u32, &'static str> = Ok(3);
}

// A class whose JavaScript name is a global TypeScript type. Declared as
// `Error`, it would turn `Handle<JsError>` declarations (a real JS `Error`)
// into this class, so it's declared under an internal name and re-exported as
// `Error`.
#[derive(Clone)]
pub struct ErrorLike;

#[neon::export(class, name = "Error")]
impl ErrorLike {
    pub fn new() -> Self {
        ErrorLike
    }
}

#[neon::export]
fn ts_make_error_like() -> ErrorLike {
    ErrorLike
}

// A JSON data type deriving only `TS`, which Neon can declare anywhere: when
// the whole value is JSON, and nested inside another Neon conversion
// (`Either`), through the prelude's provider. So can a foreign type that
// implements `TS`.
mod ts_only {
    use either::Either;
    use indexmap::IndexMap;
    use neon::types::extract::Json;
    use neon_ts_rs::prelude::*;
    use serde::{Deserialize, Serialize};

    use super::FieldDescriptor;

    #[derive(Serialize, Deserialize, TS)]
    #[serde(rename_all = "camelCase")]
    pub struct DeclaredHit {
        pub doc_id: u32,
        pub score: Option<f64>,
    }

    #[neon::export]
    fn ts_declared_display(result: Either<Json<DeclaredHit>, String>) -> String {
        match result {
            Either::Left(hit) => format!("Document {}", hit.0.doc_id),
            Either::Right(message) => message,
        }
    }

    #[neon::export(json)]
    fn ts_declared_best(hits: Vec<DeclaredHit>) -> Option<DeclaredHit> {
        hits.into_iter().next()
    }

    #[neon::export]
    fn ts_foreign_nested(fields: Either<Json<IndexMap<String, FieldDescriptor>>, bool>) -> bool {
        match fields {
            Either::Left(fields) => fields.0.values().all(|field| field.required),
            Either::Right(required) => required,
        }
    }
}

// Without an adapter's import, the provider is Neon's built-in one, so a
// payload that only implements `TS`, nested inside another Neon conversion,
// is `unknown`.
mod no_adapter {
    use either::Either;
    use neon::types::extract::Json;

    #[neon::export]
    fn ts_no_adapter_nested(hit: Either<Json<super::ts_only::DeclaredHit>, String>) -> String {
        match hit {
            Either::Left(hit) => format!("Document {}", hit.0.doc_id),
            Either::Right(message) => message,
        }
    }
}

// An unrelated trait in scope at an export, with a method named like a probe's
// and implemented for every type, must not be picked over the probe's own
// fallback rung (which is why the probe methods are prefixed `neon_`).
mod stray_trait {
    use std::borrow::Cow;

    // Methods named like the dispatch chain's steps, unprefixed, and like its
    // probes: if any step or probe weren't prefixed, it would be shadowed
    // here, breaking the build (a step) or the declarations (a probe).
    #[allow(dead_code)]
    pub trait Stray {
        fn peel_result(&self) -> &'static str {
            "STRAY"
        }
        fn peel_lazy_lock(&self) -> &'static str {
            "STRAY"
        }
        fn json_param(&self) -> &'static str {
            "STRAY"
        }
        fn json_return(&self) -> &'static str {
            "STRAY"
        }
        fn bare(&self) -> &'static str {
            "STRAY"
        }
        fn finish_param(&self) -> &'static str {
            "STRAY"
        }
        fn finish_return(&self) -> &'static str {
            "STRAY"
        }
        fn ts_type_of(&self) -> Cow<'static, str> {
            "STRAY".into()
        }
        fn ts_collect_of(&self, _: &mut std::collections::BTreeMap<String, String>) {}
    }

    impl<T: ?Sized> Stray for T {}

    // A JSON payload with no TypeScript description (no `TsJson`, and no
    // type provider), so its probe reaches the fallback rung, where a stray
    // method would otherwise win.
    #[derive(serde::Serialize)]
    pub struct NoTypeScript {
        pub n: f64,
    }

    #[neon::export]
    fn ts_stray_trait() -> neon::types::extract::Json<NoTypeScript> {
        neon::types::extract::Json(NoTypeScript { n: 1.0 })
    }

    #[neon::export]
    fn ts_stray_trait_number(n: f64) -> f64 {
        n
    }

    // Every position: bare and JSON arguments and returns, a `Result` return,
    // a `LazyLock`, and an `Option<Json<_>>`.
    #[neon::export]
    fn ts_stray_trait_bare(
        a: Option<f64>,
        b: Option<neon::types::extract::Json<f64>>,
    ) -> Result<f64, neon::types::extract::Error> {
        Ok(a.unwrap_or(0.0) + b.map_or(0.0, |b| b.0))
    }

    #[neon::export(json)]
    fn ts_stray_trait_json(values: Option<Vec<f64>>) -> Result<Vec<f64>, String> {
        Ok(values.unwrap_or_default())
    }

    #[neon::export]
    static TS_STRAY_TRAIT_LAZY: std::sync::LazyLock<f64> = std::sync::LazyLock::new(|| 1.0);
}

// Aliases with const generic arguments. In `Result<SIZE>`, `SIZE` is a
// constant, not a type, so the macro must not use it where a type goes; it
// describes each type only as written, and lets the compiler resolve it.
mod const_generic_aliases {
    type Result<const LENGTH: usize> = std::result::Result<[u8; LENGTH], String>;
    type Option<const LENGTH: usize> = [u32; LENGTH];
    const SIZE: usize = 3;

    #[neon::export]
    fn ts_const_result_alias() -> Result<SIZE> {
        Ok([1, 2, 3])
    }

    // A fixed-size array has no JSON shape (`unknown`), but it compiles.
    #[neon::export(json)]
    fn ts_const_option_alias(values: Option<SIZE>) -> bool {
        values[1] == 2
    }
}

// Receivers. A primitive receiver arrives boxed, and is unboxed when the
// boxed object doesn't convert; a nullish one arrives as the global object.
#[neon::export]
fn ts_receiver_number(this: f64) -> f64 {
    this
}

#[neon::export]
fn ts_receiver_string(this: String) -> String {
    this
}

#[neon::export]
fn ts_receiver_boolean(this: bool) -> bool {
    this
}

#[neon::export]
fn ts_receiver_optional(this: Option<f64>) -> f64 {
    this.unwrap_or(-1.0)
}

#[neon::export]
fn ts_receiver_object(this: Handle<neon::types::JsObject>) -> Handle<neon::types::JsObject> {
    this
}

// Thenable classes: a promise resolved with an instance calls its `then`,
// which fulfills with 42, whether or not `then` is declared.
#[derive(Clone)]
pub struct VisibleThen;

#[neon::export(class)]
impl VisibleThen {
    pub fn then<'cx>(
        &self,
        cx: &mut neon::context::FunctionContext<'cx>,
        resolve: Handle<'cx, JsFunction>,
    ) -> neon::result::NeonResult<()> {
        resolve.bind(cx).arg(42.0)?.exec()
    }
}

#[derive(Clone)]
pub struct SkippedThen;

#[neon::export(class)]
impl SkippedThen {
    #[neon(ts_skip)]
    pub fn then<'cx>(
        &self,
        cx: &mut neon::context::FunctionContext<'cx>,
        resolve: Handle<'cx, JsFunction>,
    ) -> neon::result::NeonResult<()> {
        resolve.bind(cx).arg(42.0)?.exec()
    }

    pub fn read(&self) -> f64 {
        1.0
    }
}

#[neon::export(task)]
fn ts_visible_then() -> VisibleThen {
    VisibleThen
}

#[neon::export(task)]
fn ts_skipped_then() -> SkippedThen {
    SkippedThen
}

// A promise adopts the array, not its elements, so they keep their type.
#[neon::export(task)]
fn ts_skipped_then_list() -> Array<Vec<SkippedThen>> {
    Array(vec![SkippedThen])
}

// The `undefined` here is the callback's return, not the parameter's, so the
// parameter is required...
#[neon::export]
fn ts_callback_maybe_number(
    #[neon(ts_type = "() => number | undefined")] _cb: Handle<JsFunction>,
) -> bool {
    true
}

// ...while here the parameter itself may be `undefined`, so it's optional.
#[neon::export]
fn ts_optional_callback(
    #[neon(ts_type = "(() => number) | undefined")] cb: Option<Handle<JsFunction>>,
) -> bool {
    cb.is_some()
}

// An explicit return override is declared exactly as written.
#[neon::export(ts_returns = "undefined")]
fn ts_always_undefined() {}

// A promise adopts a returned promise's eventual value, so these resolve to
// whatever the argument resolves to.
#[neon::export(task)]
fn ts_task_promise(
    value: neon::handle::Root<neon::types::JsPromise>,
) -> neon::handle::Root<neon::types::JsPromise> {
    value
}

#[neon::export(task)]
fn ts_task_object(
    value: neon::handle::Root<neon::types::JsObject>,
) -> neon::handle::Root<neon::types::JsObject> {
    value
}

// A type only ts-rs describes (no `TsJson` derive), returned through a
// `Result` alias: the `Ok` type is still found through the adapter.
#[derive(Serialize, ts_rs::TS)]
pub struct AdapterOnly {
    pub n: f64,
}

type Outcome<T> = Result<T, String>;

#[neon::export(json)]
fn ts_outcome() -> Outcome<AdapterOnly> {
    Ok(AdapterOnly { n: 1.0 })
}

// A class that also has a JSON shape. In a `json` method, a reference
// argument still borrows a class instance; only value arguments are JSON.
#[derive(Clone, Serialize, Deserialize, ts_rs::TS)]
#[ts(rename = "WireTally")]
pub struct Tally {
    pub count: f64,
}

#[neon::export(class)]
impl Tally {
    pub fn new(count: f64) -> Self {
        Self { count }
    }

    #[neon(json)]
    pub fn combine(&self, other: &Tally, extra: Vec<f64>) -> f64 {
        self.count + other.count + extra.iter().sum::<f64>()
    }

    #[neon(json)]
    pub fn absorb(&self, other: &mut Tally) -> f64 {
        other.count += self.count;
        other.count
    }

    #[neon(json)]
    pub fn snapshot(&self, wire: Tally) -> Tally {
        Tally {
            count: self.count + wire.count,
        }
    }
}

// Static properties named like built-in function properties. They replace
// `name` and `length` at runtime, and TypeScript accepts them in a
// `declare class` (TS2699 applies only to non-ambient classes).
#[derive(Clone)]
pub struct StaticNames;

#[neon::export(class)]
impl StaticNames {
    #[neon(name = "name")]
    const NAME: u32 = 7;

    #[neon(name = "length")]
    const LENGTH: u32 = 8;
}

// JSON types named after global types that Neon's own declarations use. Each
// hides its global for the whole file, so Neon keeps its references to those
// globals qualified (`globalThis.Date`). The conformance rows for dates and
// maps run against these declarations too.
#[derive(Serialize, Deserialize, ts_rs::TS)]
#[ts(rename = "Date")]
pub struct JsonDate {
    pub iso: String,
}

#[derive(Serialize, Deserialize, ts_rs::TS)]
#[ts(rename = "Record")]
pub struct JsonRecord {
    pub id: f64,
}

#[neon::export(json)]
fn ts_json_date(date: JsonDate) -> JsonDate {
    date
}

#[neon::export(json)]
fn ts_json_record(record: JsonRecord) -> JsonRecord {
    record
}

#[neon::export]
fn ts_date_millis(date: neon::types::extract::Date) -> f64 {
    date.0
}

// `ArrayBufferView` appears in buffer argument types, so a class with that
// name must not shadow the global.
#[derive(Clone)]
pub struct ViewLike;

#[neon::export(class, name = "ArrayBufferView")]
impl ViewLike {
    pub fn new() -> Self {
        ViewLike
    }
}

// Strict mode forbids `eval` and `arguments` as bindings, so a function
// exported as `eval` is declared under an internal name and re-exported.
#[neon::export(name = "eval")]
fn ts_eval_export() -> f64 {
    7.0
}

// The same type as `ts_make_callback`'s, written with elided lifetimes: in an
// `Fn(...)` signature they're higher-ranked, so this is
// `dyn for<'a> Fn(&'a str)`, and must get the same brand.
#[allow(clippy::type_complexity)]
#[neon::export]
fn ts_call_callback_elided(f: Arc<Box<dyn Fn(&str) -> u32 + Send + Sync>>, s: String) -> u32 {
    f(&s)
}

// Exports generated by `macro_rules!`: a `$ty` fragment reaches the export
// macro wrapped in an invisible group, which mustn't hide the shapes it looks
// through (`Json<Option<T>>`, `Option<Json<T>>`, ...).
macro_rules! ts_macro_generated {
    ($($name:ident: $ty:ty),* $(,)?) => {$(
        #[neon::export]
        fn $name(_x: $ty) -> f64 {
            0.0
        }
    )*};
}

ts_macro_generated! {
    ts_macro_json_option: Json<Option<f64>>,
    ts_macro_option_json: Option<Json<prelude_only::PreludeOptions>>,
}
