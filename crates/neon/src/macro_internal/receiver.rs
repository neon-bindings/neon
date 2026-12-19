//! Extracting a function's `this` argument.
//!
//! A native function gets its receiver the way a sloppy-mode JavaScript
//! function does: a primitive receiver arrives boxed (`f.call(1)` passes a
//! `Number` object), and `null` or `undefined` arrives as the global object. So
//! a receiver that doesn't convert as it is, but is a boxed number, string,
//! boolean, or bigint, is converted from its primitive.
//!
//! The primitive is read with the wrapper's original `prototype.valueOf`, which
//! is also the brand check: it throws unless its receiver is that kind of
//! wrapper (it checks the internal slot, so a wrapper from another realm works
//! too). With Node-API 6, the four functions are captured when the module
//! loads, before any of the addon's own code runs, so replacing
//! `Number.prototype.valueOf` (or `globalThis.Number`) later doesn't affect
//! them. Code that ran before the module loaded can't be guarded against:
//! Node-API has no way to reach pristine built-ins.

use crate::{
    context::{Context, Cx},
    handle::Handle,
    object::Object,
    result::NeonResult,
    types::{
        extract::{TryFromJs, TryIntoJs},
        JsFunction, JsObject, JsValue,
    },
};

#[cfg(feature = "napi-6")]
use crate::{handle::Root, thread::LocalKey};

/// The wrappers whose primitive a receiver can be converted from.
const WRAPPERS: [&str; 4] = ["Number", "String", "Boolean", "BigInt"];

/// Extract a function's `this` argument (see the module documentation). That
/// only adds calls that would otherwise throw: a receiver that converts as it
/// is (to `Handle<JsObject>`, say) is unchanged.
#[doc(hidden)]
pub fn receiver_from_js<'cx, T>(cx: &mut Cx<'cx>, this: Handle<'cx, JsValue>) -> NeonResult<T>
where
    T: TryFromJs<'cx>,
{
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
/// for any other value.
fn unbox_primitive<'cx>(
    cx: &mut Cx<'cx>,
    value: Handle<'cx, JsValue>,
) -> NeonResult<Option<Handle<'cx, JsValue>>> {
    if !value.is_a::<JsObject, _>(cx) {
        return Ok(None);
    }
    for value_of in value_of_functions(cx)? {
        let args: [Handle<JsValue>; 0] = [];
        if let Ok(primitive) = cx.try_catch(|cx| value_of.call(cx, value, args)) {
            return Ok(Some(primitive));
        }
    }
    Ok(None)
}

/// Each wrapper's `prototype.valueOf`, as it is now (skipping any that aren't
/// functions).
fn lookup_value_of_functions<'cx>(cx: &mut Cx<'cx>) -> NeonResult<Vec<Handle<'cx, JsFunction>>> {
    let global = cx.global_object();
    let mut functions = Vec::with_capacity(WRAPPERS.len());
    for wrapper in WRAPPERS {
        let constructor: Handle<JsValue> = global.prop(cx, wrapper).get()?;
        let Ok(constructor) = constructor.downcast::<JsFunction, _>(cx) else {
            continue;
        };
        let prototype: Handle<JsValue> = constructor.prop(cx, "prototype").get()?;
        let Ok(prototype) = prototype.downcast::<JsObject, _>(cx) else {
            continue;
        };
        let value_of: Handle<JsValue> = prototype.prop(cx, "valueOf").get()?;
        if let Ok(value_of) = value_of.downcast::<JsFunction, _>(cx) {
            functions.push(value_of);
        }
    }
    Ok(functions)
}

#[cfg(feature = "napi-6")]
static VALUE_OF: LocalKey<Vec<Root<JsFunction>>> = LocalKey::new();

/// Capture the wrappers' `valueOf` functions for this instance of the module.
/// Called when the module loads; if that failed, they're captured on first use.
#[cfg(feature = "napi-6")]
pub(crate) fn capture_value_of_functions(cx: &mut Cx) -> NeonResult<()> {
    cached_value_of_functions(cx).map(|_| ())
}

#[cfg(feature = "napi-6")]
fn cached_value_of_functions<'cx>(cx: &mut Cx<'cx>) -> NeonResult<&'cx Vec<Root<JsFunction>>> {
    VALUE_OF.get_or_try_init(cx, |cx| {
        let functions = lookup_value_of_functions(cx)?;
        Ok(functions.into_iter().map(|f| f.root(cx)).collect())
    })
}

#[cfg(feature = "napi-6")]
fn value_of_functions<'cx>(cx: &mut Cx<'cx>) -> NeonResult<Vec<Handle<'cx, JsFunction>>> {
    let roots = cached_value_of_functions(cx)?;
    Ok(roots.iter().map(|root| root.to_inner(cx)).collect())
}

// N.B.: Without Node-API 6 there's no instance data to cache them in, so this
// isn't semantically identical: replacing a wrapper's `prototype.valueOf`
// changes how receivers are unboxed. (`Json` has the same limitation for
// `JSON.stringify` and `JSON.parse`.)
#[cfg(not(feature = "napi-6"))]
fn value_of_functions<'cx>(cx: &mut Cx<'cx>) -> NeonResult<Vec<Handle<'cx, JsFunction>>> {
    lookup_value_of_functions(cx)
}
