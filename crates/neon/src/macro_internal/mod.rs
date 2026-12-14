//! Internals needed by macros. These have to be exported for the macros to work

use std::marker::PhantomData;

pub use linkme;

use crate::{
    context::{Context, Cx, ModuleContext},
    handle::Handle,
    result::{JsResult, NeonResult},
    types::{extract::TryIntoJs, JsValue},
};

#[cfg(feature = "serde")]
use crate::types::extract::Json;

#[cfg(all(feature = "napi-6", feature = "futures"))]
pub use self::futures::*;

pub mod object {
    pub use crate::object::wrap::{unwrap, wrap};
}

#[cfg(all(feature = "napi-6", feature = "futures"))]
mod futures;

type Export<'cx> = (&'static str, Handle<'cx, JsValue>);

#[linkme::distributed_slice]
pub static EXPORTS: [for<'cx> fn(&mut ModuleContext<'cx>) -> NeonResult<Export<'cx>>];

#[linkme::distributed_slice]
pub static MAIN: [for<'cx> fn(ModuleContext<'cx>) -> NeonResult<()>];

#[linkme::distributed_slice]
pub static TYPE_METADATA: [ExportMeta];

// ——— Receivers ———

/// Extract a function's `this` argument.
///
/// A native function gets its receiver the way a sloppy-mode function does: a
/// primitive receiver arrives boxed (`f.call(1)` passes a `Number` object), and
/// `null` or `undefined` arrives as the global object. So if the receiver
/// doesn't convert as it is, and it's a boxed number, string, boolean, or
/// bigint, its primitive is tried too. That only adds calls that would
/// otherwise throw: a receiver that converts as it is (to `Handle<JsObject>`,
/// say) is unchanged.
#[doc(hidden)]
pub fn receiver_from_js<'cx, T>(cx: &mut Cx<'cx>, this: Handle<'cx, JsValue>) -> NeonResult<T>
where
    T: crate::types::extract::TryFromJs<'cx>,
{
    use crate::types::extract::TryIntoJs;

    let err = match T::try_from_js(cx, this)? {
        Ok(value) => return Ok(value),
        Err(err) => err,
    };
    if let Some(primitive) = unbox_primitive(cx, this)? {
        if let Ok(value) = T::try_from_js(cx, primitive)? {
            return Ok(value);
        }
    }
    let err = err.try_into_js(cx)?;
    cx.throw(err)
}

/// The primitive inside a boxed number, string, boolean, or bigint, or `None`
/// for any other value. Each wrapper's `valueOf` is its brand check: it throws
/// unless its receiver is that kind of wrapper.
fn unbox_primitive<'cx>(
    cx: &mut Cx<'cx>,
    value: Handle<'cx, JsValue>,
) -> NeonResult<Option<Handle<'cx, JsValue>>> {
    use crate::{context::Context, object::Object, types::JsFunction};

    if !value.is_a::<crate::types::JsObject, _>(cx) {
        return Ok(None);
    }
    for wrapper in ["Number", "String", "Boolean", "BigInt"] {
        let constructor: Handle<JsFunction> = cx.global(wrapper)?;
        let prototype: Handle<crate::types::JsObject> = constructor.get(cx, "prototype")?;
        let value_of: Handle<JsFunction> = prototype.get(cx, "valueOf")?;
        let args: [Handle<JsValue>; 0] = [];
        if let Ok(primitive) = cx.try_catch(|cx| value_of.call(cx, value, args)) {
            return Ok(Some(primitive));
        }
    }
    Ok(None)
}

// ——— TypeScript metadata gate ———
//
// `neon-macros` is a proc-macro, built once for the host, so its `typescript`
// feature can be on (another `neon` in the build, such as a build dependency,
// enabled it) while the copy of `neon` a crate compiles against has it off,
// and so lacks the probes the metadata refers to. The macros wrap their
// TypeScript items in this macro, which keeps or discards them according to
// how this copy of `neon` was compiled.

#[cfg(feature = "typescript")]
#[doc(hidden)]
#[macro_export]
macro_rules! __neon_typescript_metadata {
    ($($tokens:tt)*) => { $($tokens)* };
}

#[cfg(not(feature = "typescript"))]
#[doc(hidden)]
#[macro_export]
macro_rules! __neon_typescript_metadata {
    ($($tokens:tt)*) => {};
}

#[doc(hidden)]
pub use crate::__neon_typescript_metadata as typescript_metadata;

// ——— TypeScript probes ———
//
// The macros resolve each argument and return type through one of three
// autoref-specialization probes, chosen by the conversion used at that
// position: JSON (`TsJsonProbe`, which lives in `neon-typescript` so adapters
// can hang a rung on it), bare arguments (`TsFromJsProbe`), or bare returns
// (`TsIntoJsProbe`). See `neon::typescript` for details.
#[cfg(feature = "typescript")]
pub use crate::typescript::{
    TsFromJs, TsFromJsFallback, TsFromJsProbe, TsIntoJs, TsIntoJsFallback, TsIntoJsProbe,
};
#[cfg(feature = "typescript")]
pub use neon_typescript::{
    IsOptionFallback, IsOptionOfFallback, IsOptionOfProbe, IsOptionProbe, IsResultFallback,
    IsResultOkFallback, IsResultOkProbe, IsResultProbe, TsJsonFallback, TsJsonOkProbe, TsJsonProbe,
};

/// Compile-time probe for whether `T` is `Json<Option<_>>`, which also accepts
/// `undefined` as an argument (it deserializes as `None`).
#[doc(hidden)]
pub struct IsJsonOptionProbe<T: ?Sized>(pub PhantomData<T>);

#[cfg(feature = "serde")]
impl<T> IsJsonOptionProbe<crate::types::extract::Json<Option<T>>> {
    pub fn is_json_option(&self) -> bool {
        true
    }
}

#[doc(hidden)]
pub trait IsJsonOptionFallback {
    fn is_json_option(&self) -> bool;
}

impl<T: ?Sized> IsJsonOptionFallback for &IsJsonOptionProbe<T> {
    fn is_json_option(&self) -> bool {
        false
    }
}

/// Compile-time probe for whether `J` is Neon's
/// [`Json<T>`](crate::types::extract::Json), for exactly the given `T` (rather
/// than another type named `Json`, or an alias that changes the payload).
#[doc(hidden)]
pub struct IsJsonOfProbe<J: ?Sized, T: ?Sized>(pub PhantomData<J>, pub PhantomData<T>);

#[cfg(feature = "serde")]
impl<T> IsJsonOfProbe<crate::types::extract::Json<T>, T> {
    pub fn is_json_of(&self) -> bool {
        true
    }
}

#[doc(hidden)]
pub trait IsJsonOfFallback {
    fn is_json_of(&self) -> bool;
}

impl<J: ?Sized, T: ?Sized> IsJsonOfFallback for &IsJsonOfProbe<J, T> {
    fn is_json_of(&self) -> bool {
        false
    }
}

/// Compile-time probe for whether `L` is `std::sync::LazyLock<T, _>`, for
/// exactly the given `T` (an exported `LazyLock` converts through its value).
#[doc(hidden)]
pub struct IsLazyLockOfProbe<L: ?Sized, T: ?Sized>(pub PhantomData<L>, pub PhantomData<T>);

impl<T, F> IsLazyLockOfProbe<std::sync::LazyLock<T, F>, T> {
    pub fn is_lazy_lock_of(&self) -> bool {
        true
    }
}

#[doc(hidden)]
pub trait IsLazyLockOfFallback {
    fn is_lazy_lock_of(&self) -> bool;
}

impl<L: ?Sized, T: ?Sized> IsLazyLockOfFallback for &IsLazyLockOfProbe<L, T> {
    fn is_lazy_lock_of(&self) -> bool {
        false
    }
}

// ——— TypeScript metadata ———
//
// Emitted by the `#[neon::export]` / class macros into `TYPE_METADATA` and read
// by `neon::typescript::generate()`. These types are an implementation detail
// shared by the macros and the generator, not part of Neon's public API, so
// their shape can change in any release.

/// Metadata for a single function parameter.
pub struct ParamMeta {
    /// The parameter name (used in the TypeScript declaration).
    pub name: &'static str,
    /// Returns the TypeScript type expression for this parameter.
    pub ts_type: fn() -> std::borrow::Cow<'static, str>,
    /// Collects type declarations needed by this parameter.
    pub ts_collect: fn(&mut std::collections::BTreeMap<String, String>),
}

/// Metadata for an exported function.
pub struct FunctionMeta {
    /// The JavaScript export name.
    pub name: &'static str,
    /// The receiver, if the function extracts one from JavaScript's `this`.
    pub this: Option<ParamMeta>,
    /// Parameter metadata.
    pub params: &'static [ParamMeta],
    /// Returns the TypeScript type expression for the return type.
    pub ret_type: fn() -> std::borrow::Cow<'static, str>,
    /// Collects type declarations needed by the return type.
    pub ret_collect: fn(&mut std::collections::BTreeMap<String, String>),
    /// Whether the function returns a Promise.
    pub is_async: bool,
}

/// Metadata for a class method.
pub struct MethodMeta {
    /// The JavaScript method name.
    pub name: &'static str,
    /// Parameter metadata.
    pub params: &'static [ParamMeta],
    /// Returns the TypeScript type expression for the return type.
    pub ret_type: fn() -> std::borrow::Cow<'static, str>,
    /// Collects type declarations needed by the return type.
    pub ret_collect: fn(&mut std::collections::BTreeMap<String, String>),
    /// Whether the method returns a Promise.
    pub is_async: bool,
}

/// Metadata for a class constructor.
pub struct ConstructorMeta {
    /// Constructor parameter metadata.
    pub params: &'static [ParamMeta],
}

/// Metadata for a static class property.
pub struct PropertyMeta {
    /// The JavaScript property name.
    pub name: &'static str,
    /// Returns the TypeScript type expression for this property.
    pub ts_type: fn() -> std::borrow::Cow<'static, str>,
    /// Collects type declarations needed by this property.
    pub ts_collect: fn(&mut std::collections::BTreeMap<String, String>),
}

/// Metadata for an exported class.
pub struct ClassMeta {
    /// The JavaScript class name.
    pub name: &'static str,
    /// The name the class is declared under in TypeScript: `name`, or an
    /// internal name for one TypeScript can't use as a class declaration
    /// (e.g. `number`, or `Date`, which would shadow the global type).
    pub decl_name: &'static str,
    /// The module export binding, if the class is exported by
    /// `#[neon::export(class)]`. `None` for a bare `#[neon::class]`, which Neon
    /// doesn't export, so it's declared without `export`.
    pub export_name: Option<&'static str>,
    /// Constructor metadata (None if there is no constructor to declare).
    pub constructor: Option<ConstructorMeta>,
    /// Whether to declare `private constructor();`, for a class whose
    /// constructor is deliberately hidden (so TypeScript doesn't assume an
    /// implicit public `constructor()`).
    pub private_constructor: bool,
    /// Whether instances have a `then` method in JavaScript (declared or
    /// `ts_skip`ped), which makes them thenables that a promise adopts.
    pub thenable: bool,
    /// Instance methods.
    pub methods: &'static [MethodMeta],
    /// Static readonly properties.
    pub static_properties: &'static [PropertyMeta],
}

/// Metadata for an exported `const` or `static`.
pub struct GlobalMeta {
    /// The JavaScript export name.
    pub name: &'static str,
    /// Returns the TypeScript type expression for the value.
    pub ts_type: fn() -> std::borrow::Cow<'static, str>,
    /// Collects type declarations needed by the value.
    pub ts_collect: fn(&mut std::collections::BTreeMap<String, String>),
}

/// Metadata for an exported item.
pub enum ExportMeta {
    /// A function export.
    Function(FunctionMeta),
    /// A class export.
    Class(ClassMeta),
    /// A `const` or `static` export.
    Global(GlobalMeta),
}

// Wrapper for the value type and return type tags
pub struct NeonMarker<Tag, Return>(PhantomData<Tag>, PhantomData<Return>);

// Markers to determine the type of a value
#[cfg(feature = "serde")]
pub struct NeonJsonTag;
pub struct NeonValueTag;
pub struct NeonResultTag;

pub trait ToNeonMarker {
    type Return;

    fn to_neon_marker<Tag>(&self) -> NeonMarker<Tag, Self::Return>;
}

// Specialized implementation for `Result`
impl<T, E> ToNeonMarker for Result<T, E> {
    type Return = NeonResultTag;

    fn to_neon_marker<Tag>(&self) -> NeonMarker<Tag, Self::Return> {
        NeonMarker(PhantomData, PhantomData)
    }
}

// Default implementation that takes lower precedence due to autoref
impl<T> ToNeonMarker for &T {
    type Return = NeonValueTag;

    fn to_neon_marker<Tag>(&self) -> NeonMarker<Tag, Self::Return> {
        NeonMarker(PhantomData, PhantomData)
    }
}

impl<Return> NeonMarker<NeonValueTag, Return> {
    pub fn neon_into_js<'cx, T>(self, cx: &mut Cx<'cx>, v: T) -> JsResult<'cx, JsValue>
    where
        T: TryIntoJs<'cx>,
    {
        v.try_into_js(cx).map(|v| v.upcast())
    }
}

#[cfg(feature = "serde")]
impl NeonMarker<NeonJsonTag, NeonValueTag> {
    pub fn neon_into_js<'cx, T>(self, cx: &mut Cx<'cx>, v: T) -> JsResult<'cx, JsValue>
    where
        Json<T>: TryIntoJs<'cx>,
    {
        Json(v).try_into_js(cx).map(|v| v.upcast())
    }
}

#[cfg(feature = "serde")]
impl NeonMarker<NeonJsonTag, NeonResultTag> {
    pub fn neon_into_js<'cx, T, E>(
        self,
        cx: &mut Cx<'cx>,
        res: Result<T, E>,
    ) -> JsResult<'cx, JsValue>
    where
        Result<Json<T>, E>: TryIntoJs<'cx>,
    {
        res.map(Json).try_into_js(cx).map(|v| v.upcast())
    }
}

impl<Tag> NeonMarker<Tag, NeonValueTag> {
    pub fn into_neon_result<T>(self, _cx: &mut Cx, v: T) -> NeonResult<T> {
        Ok(v)
    }
}

impl<Tag> NeonMarker<Tag, NeonResultTag> {
    pub fn into_neon_result<'cx, T, E>(self, cx: &mut Cx<'cx>, res: Result<T, E>) -> NeonResult<T>
    where
        E: TryIntoJs<'cx>,
    {
        match res {
            Ok(v) => Ok(v),
            Err(err) => err.try_into_js(cx).and_then(|err| cx.throw(err)),
        }
    }
}

#[cfg(feature = "napi-6")]
pub use crate::object::class::new_class_metadata;

#[cfg(feature = "napi-6")]
pub use crate::types_impl::extract::private::Sealed;

#[cfg(feature = "napi-6")]
pub use crate::object::wrap::WrapError;

#[cfg(feature = "napi-6")]
pub use crate::object::class::ClassInternal;

#[cfg(feature = "napi-6")]
pub use crate::object::class::{ClassMetadata, RootClassMetadata};

#[cfg(feature = "napi-6")]
pub fn internal_constructor<'cx, T: crate::object::Class>(
    cx: &mut Cx<'cx>,
) -> NeonResult<Handle<'cx, crate::types::JsFunction>> {
    let class_instance = T::local(cx)?;
    Ok(class_instance.internal_constructor())
}
