//! Shared TypeScript metadata codegen for the export and class macros.
//!
//! Each argument or return type is described by the conversion that actually
//! runs at that position:
//!
//! - **JSON** (`#[neon::export(json)]`, or a top-level `Json<T>`): the payload's
//!   serde_json type, via `TsJson` (and an adapter's `TsJsonExt`, if imported).
//! - **Bare argument**: the values `TryFromJs` accepts, via `TsFromJs`.
//! - **Bare return**: the value `TryIntoJs` produces, via `TsIntoJs`.
//!
//! Each lookup is an autoref-specialization probe that falls back to `unknown`,
//! so a type without a known TypeScript type never causes a compile error.

use proc_macro2::TokenStream;

use crate::name::{substitute_lifetimes_with_static, type_needs_fallback};

/// Which side of the boundary a type sits on.
#[derive(Clone, Copy)]
pub(crate) enum Position {
    /// A function or method argument (converted with `TryFromJs`).
    Param,
    /// A return value or static property (converted with `TryIntoJs`).
    Return,
}

/// `(ts_type, ts_collect)` closure tokens for a metadata entry.
pub(crate) type TsTokens = (TokenStream, TokenStream);

/// Tokens for a literal TypeScript type (an override, or a fixed type).
pub(crate) fn literal(ts: &str) -> TsTokens {
    (
        quote::quote!(|| std::borrow::Cow::Borrowed(#ts)),
        quote::quote!(|_| {}),
    )
}

/// Tokens for a function or method with no declared return type.
///
/// The JSON path serializes the implicit `()` to `null`; the bare path
/// produces `undefined` (rendered as `void`).
pub(crate) fn unit_return(json: bool) -> TsTokens {
    literal(if json { "null" } else { "undefined" })
}

/// Tokens describing the type `ty` at a boundary position.
///
/// `json` is set when the item is marked `json`. For class members, `Self` must
/// already have been replaced with the class name.
pub(crate) fn boundary(ty: &syn::Type, json: bool, position: Position) -> TsTokens {
    describe(ty, json, position, matches!(position, Position::Return))
}

/// Tokens describing an exported value that's converted like a return value
/// but isn't the result of a call: an exported `const`/`static`, or a class's
/// static property.
///
/// A bare `Result` value converts like a returned one (the `Err` is thrown),
/// but through JSON a value is serialized whole, so a `Result` is data
/// (`{ "Ok": … }`), not control flow.
pub(crate) fn value(ty: &syn::Type, json: bool) -> TsTokens {
    describe(ty, json, Position::Return, !json)
}

fn describe(ty: &syn::Type, json: bool, position: Position, peel: bool) -> TsTokens {
    // `impl Trait`, `Self`, and unsized slices can't name a probe type.
    if type_needs_fallback(ty) {
        return literal("unknown");
    }

    let ty = substitute_lifetimes_with_static(ty);

    // A returned `Result` is control flow, not data: the `Err` is thrown, so
    // only the `Ok` type is observable. Peel it here (rather than leaving it to
    // a trait impl) so the payload stays visible to the JSON adapter lookup.
    let ty = if peel {
        peel_result(&ty).unwrap_or(ty)
    } else {
        ty
    };

    if json {
        return json_payload(&ty, position);
    }

    // Look through a top-level `Json<T>` so an adapter's `TsJsonExt` (which only
    // works at a concrete call site with the user's import in scope) can
    // describe a foreign payload.
    if let Some(payload) = outer_json(&ty) {
        return json_payload(&payload, position);
    }

    // Likewise for `Option<Json<T>>`, the usual way to write an optional JSON
    // argument. Without this, the payload would be described by the bare
    // `Option` and `Json` impls, which can't consult an adapter, so a type with
    // only a generator impl (e.g. `ts_rs::TS`) would be `unknown`. The shape is
    // the same as those impls produce: the bare `Option` around the payload's
    // JSON type.
    if let Some(payload) = first_type_arg(&ty, &["Option"]).and_then(|inner| outer_json(&inner)) {
        let suffix = match position {
            Position::Param => " | null | undefined",
            Position::Return => " | undefined",
        };
        return optional(json_probe(&payload), suffix);
    }

    match position {
        // Reference arguments (`&Class`, `&RefCell<T>`) are extracted from the
        // referent's JS value, so describe the referent.
        Position::Param => from_js_probe(&peel_reference(&ty)),
        Position::Return => into_js_probe(&ty),
    }
}

/// Tokens describing an exported `const` or `static` of type `ty`.
///
/// Its value is converted like a return value. A `LazyLock<T>` converts
/// through the value it holds, so describe `T`.
pub(crate) fn global(ty: &syn::Type, json: bool) -> TsTokens {
    let ty = first_type_arg(ty, &["LazyLock"]).unwrap_or_else(|| ty.clone());
    value(&ty, json)
}

/// Tokens describing a JSON payload `ty` (of a `Json<T>`, or of any position in
/// a `json` item).
///
/// An `Option<T>` argument also accepts `undefined`, and so an omitted
/// argument: the `Json` extractor deserializes `undefined` as a unit, which
/// `Option` reads as `None`. That's Neon's own behavior and serde's fixed
/// `Option` impl, not something user attributes control, so it's declared
/// (`T | null | undefined`, which a trailing parameter renders as `x?: T | null`).
/// A returned `None` serializes to `null`, so returns keep the JSON shape.
fn json_payload(ty: &syn::Type, position: Position) -> TsTokens {
    match (position, first_type_arg(ty, &["Option"])) {
        (Position::Param, Some(inner)) => optional(json_probe(&inner), " | null | undefined"),
        _ => json_probe(ty),
    }
}

/// `tokens`' type followed by `suffix` (e.g. `" | undefined"`).
fn optional((ts_type, ts_collect): TsTokens, suffix: &str) -> TsTokens {
    (
        quote::quote!(|| {
            let __inner: std::borrow::Cow<'static, str> = (#ts_type)();
            std::borrow::Cow::Owned(format!("{}{}", __inner, #suffix))
        }),
        ts_collect,
    )
}

/// The JSON probe: `TsJson`, then an adapter's `TsJsonExt`, then `unknown`.
fn json_probe(ty: &syn::Type) -> TsTokens {
    (
        quote::quote!(|| {
            use neon::macro_internal::TsJsonFallback as _;
            let __probe = neon::macro_internal::TsJsonProbe::<#ty>(std::marker::PhantomData);
            (&__probe).ts_json_of()
        }),
        quote::quote!(|decls| {
            use neon::macro_internal::TsJsonFallback as _;
            let __probe = neon::macro_internal::TsJsonProbe::<#ty>(std::marker::PhantomData);
            (&__probe).ts_json_collect_of(decls)
        }),
    )
}

/// The bare-argument probe: `TsFromJs`, then `unknown`.
fn from_js_probe(ty: &syn::Type) -> TsTokens {
    (
        quote::quote!(|| {
            use neon::macro_internal::TsFromJsFallback as _;
            let __probe = neon::macro_internal::TsFromJsProbe::<#ty>(std::marker::PhantomData);
            (&__probe).ts_from_js_of()
        }),
        quote::quote!(|decls| {
            use neon::macro_internal::TsFromJsFallback as _;
            let __probe = neon::macro_internal::TsFromJsProbe::<#ty>(std::marker::PhantomData);
            (&__probe).ts_from_js_collect_of(decls)
        }),
    )
}

/// The bare-return probe: `TsIntoJs`, then `unknown`.
fn into_js_probe(ty: &syn::Type) -> TsTokens {
    (
        quote::quote!(|| {
            use neon::macro_internal::TsIntoJsFallback as _;
            let __probe = neon::macro_internal::TsIntoJsProbe::<#ty>(std::marker::PhantomData);
            (&__probe).ts_into_js_of()
        }),
        quote::quote!(|decls| {
            use neon::macro_internal::TsIntoJsFallback as _;
            let __probe = neon::macro_internal::TsIntoJsProbe::<#ty>(std::marker::PhantomData);
            (&__probe).ts_into_js_collect_of(decls)
        }),
    )
}

/// The first generic type argument of a path type whose last segment is
/// `name`, e.g. `T` for `Json<T>` or `neon::types::extract::Json<T>`.
fn first_type_arg(ty: &syn::Type, names: &[&str]) -> Option<syn::Type> {
    let syn::Type::Path(type_path) = ungroup(ty) else {
        return None;
    };
    if type_path.qself.is_some() {
        return None;
    }
    let seg = type_path.path.segments.last()?;
    if !names.iter().any(|name| seg.ident == name) {
        return None;
    }
    let syn::PathArguments::AngleBracketed(args) = &seg.arguments else {
        return None;
    };
    args.args.iter().find_map(|arg| match arg {
        syn::GenericArgument::Type(inner) => Some(inner.clone()),
        _ => None,
    })
}

/// `T` for a top-level `Json<T>`.
fn outer_json(ty: &syn::Type) -> Option<syn::Type> {
    first_type_arg(ty, &["Json"])
}

/// The `Ok` type of a returned `Result<T, E>` (including one-parameter aliases
/// like `anyhow::Result<T>` and `NeonResult<T>`).
fn peel_result(ty: &syn::Type) -> Option<syn::Type> {
    first_type_arg(ty, &["Result", "NeonResult"])
}

/// The referent of a reference type, or the type itself.
fn peel_reference(ty: &syn::Type) -> syn::Type {
    match ungroup(ty) {
        syn::Type::Reference(r) => (*r.elem).clone(),
        _ => ty.clone(),
    }
}

/// `ty` without the invisible delimiters around it. A type that reaches the
/// macro through a `macro_rules!` `$ty` fragment is wrapped in a
/// `Type::Group`, which would otherwise hide `Json<T>` and the other shapes the
/// macro recognizes. Only the outer groups are looked through, where a type is
/// inspected: a group inside a type can be load-bearing (it keeps a
/// `dyn A + B` fragment together in `&$ty`), so types are emitted unchanged.
fn ungroup(mut ty: &syn::Type) -> &syn::Type {
    while let syn::Type::Group(group) = ty {
        ty = &group.elem;
    }
    ty
}
