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
/// produces `undefined`, declared as `void`.
pub(crate) fn unit_return(json: bool) -> TsTokens {
    literal(if json { "null" } else { "void" })
}

/// Tokens for an inferred return type: as `tokens`, but a return of exactly
/// `undefined` (a bare `()`, or `NeonResult<()>`) is declared `void`, the usual
/// way to say a function returns nothing. (An explicit `ts_returns` override
/// isn't passed through this, so it stays exactly as written.)
pub(crate) fn inferred_return((ts_type, ts_collect): TsTokens) -> TsTokens {
    (
        quote::quote!(|| {
            let __ret: std::borrow::Cow<'static, str> = (#ts_type)();
            if __ret == "undefined" {
                std::borrow::Cow::Borrowed("void")
            } else {
                __ret
            }
        }),
        ts_collect,
    )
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
    // only the `Ok` type is observable. The runtime recognizes a `Result` by
    // type, and so do these probes. A JSON return is always checked by type
    // (`TsJsonOkProbe` also consults an adapter, for the `Ok` type, whatever
    // the `Result` is spelled). A bare return spelled like `Result<T, E>` is
    // peeled to the `T` it's spelled with, keeping a `Json<T>` inside it
    // visible to the adapter lookup, but only once a probe confirms that's
    // really its `Ok` type (an alias can change it).
    if peel {
        if json {
            return choose(
                is_result(&ty),
                json_ok_probe(&ty),
                json_payload(&ty, position),
            );
        }
        if let Some(ok) = peel_result(&ty) {
            return choose(
                is_result_ok(&ty, &ok),
                describe_unpeeled(&ok, json, position),
                describe_unpeeled(&ty, json, position),
            );
        }
    }

    describe_unpeeled(&ty, json, position)
}

/// Tokens describing `ty` once any returned `Result` has been peeled.
fn describe_unpeeled(ty: &syn::Type, json: bool, position: Position) -> TsTokens {
    if json {
        return json_payload(ty, position);
    }

    // Look through a top-level `Json<T>` so an adapter's `TsJsonExt` (which only
    // works at a concrete call site with the user's import in scope) can
    // describe a foreign payload. A type probe confirms it's Neon's `Json` of
    // that payload, not another type with that name, or an alias that changes
    // the payload.
    if let Some(payload) = outer_json(ty) {
        return choose(
            is_json_of(ty, &payload),
            json_payload(&payload, position),
            bare(ty, position),
        );
    }

    // Likewise for `Option<Json<T>>`, the usual way to write an optional JSON
    // argument. Without this, the payload would be described by the bare
    // `Option` and `Json` impls, which can't consult an adapter, so a type with
    // only a generator impl (e.g. `ts_rs::TS`) would be `unknown`. The shape is
    // the same as those impls produce: the bare `Option` around the payload's
    // JSON type.
    if let Some(inner) = first_type_arg(ty, &["Option"]) {
        if let Some(payload) = outer_json(&inner) {
            let suffix = match position {
                Position::Param => " | null | undefined",
                Position::Return => " | undefined",
            };
            let condition = {
                let (is_option, is_json) = (is_option_of(ty, &inner), is_json_of(&inner, &payload));
                quote::quote!(#is_option && #is_json)
            };
            return choose(
                condition,
                optional(json_probe(&payload), suffix),
                bare(ty, position),
            );
        }
    }

    bare(ty, position)
}

/// Tokens describing a bare (non-JSON) conversion of `ty`.
fn bare(ty: &syn::Type, position: Position) -> TsTokens {
    match position {
        // Reference arguments (`&Class`, `&RefCell<T>`) are extracted from the
        // referent's JS value, so describe the referent. A `Json<Option<T>>`
        // behind an alias also accepts `undefined`, like the spelled-out form.
        Position::Param => {
            let ty = peel_reference(ty);
            choose(
                is_json_option(&ty),
                optional(from_js_probe(&ty), " | undefined"),
                from_js_probe(&ty),
            )
        }
        Position::Return => into_js_probe(ty),
    }
}

/// `then` if `condition` (an expression) is true when the metadata is read,
/// otherwise `otherwise`. Both are compiled, so each must be valid for the
/// type in question whichever way the condition turns out.
fn choose(condition: TokenStream, then: TsTokens, otherwise: TsTokens) -> TsTokens {
    let ((then_type, then_collect), (else_type, else_collect)) = (then, otherwise);
    (
        quote::quote!(|| if #condition { (#then_type)() } else { (#else_type)() }),
        quote::quote!(|decls| if #condition {
            (#then_collect)(decls)
        } else {
            (#else_collect)(decls)
        }),
    )
}

/// An expression that's true if `ty` is a `Result`.
fn is_result(ty: &syn::Type) -> TokenStream {
    quote::quote!({
        use neon::macro_internal::IsResultFallback as _;
        (&neon::macro_internal::IsResultProbe::<#ty>(std::marker::PhantomData)).is_result()
    })
}

/// An expression that's true if `ty` is an `Option`.
fn is_option(ty: &syn::Type) -> TokenStream {
    quote::quote!({
        use neon::macro_internal::IsOptionFallback as _;
        (&neon::macro_internal::IsOptionProbe::<#ty>(std::marker::PhantomData)).is_option()
    })
}

/// An expression that's true if `ty` is `Json<Option<_>>`.
fn is_json_option(ty: &syn::Type) -> TokenStream {
    quote::quote!({
        use neon::macro_internal::IsJsonOptionFallback as _;
        (&neon::macro_internal::IsJsonOptionProbe::<#ty>(std::marker::PhantomData))
            .is_json_option()
    })
}

/// An expression that's true if `ty` is `Result<ok, _>`.
fn is_result_ok(ty: &syn::Type, ok: &syn::Type) -> TokenStream {
    quote::quote!({
        use neon::macro_internal::IsResultOkFallback as _;
        (&neon::macro_internal::IsResultOkProbe::<#ty, #ok>(
            std::marker::PhantomData,
            std::marker::PhantomData,
        ))
            .is_result_ok()
    })
}

/// An expression that's true if `ty` is `Option<inner>`.
fn is_option_of(ty: &syn::Type, inner: &syn::Type) -> TokenStream {
    quote::quote!({
        use neon::macro_internal::IsOptionOfFallback as _;
        (&neon::macro_internal::IsOptionOfProbe::<#ty, #inner>(
            std::marker::PhantomData,
            std::marker::PhantomData,
        ))
            .is_option_of()
    })
}

/// An expression that's true if `ty` is Neon's `Json<payload>`.
fn is_json_of(ty: &syn::Type, payload: &syn::Type) -> TokenStream {
    quote::quote!({
        use neon::macro_internal::IsJsonOfFallback as _;
        (&neon::macro_internal::IsJsonOfProbe::<#ty, #payload>(
            std::marker::PhantomData,
            std::marker::PhantomData,
        ))
            .is_json_of()
    })
}

/// An expression that's true if `ty` is `std::sync::LazyLock<inner, _>`.
fn is_lazy_lock_of(ty: &syn::Type, inner: &syn::Type) -> TokenStream {
    quote::quote!({
        use neon::macro_internal::IsLazyLockOfFallback as _;
        (&neon::macro_internal::IsLazyLockOfProbe::<#ty, #inner>(
            std::marker::PhantomData,
            std::marker::PhantomData,
        ))
            .is_lazy_lock_of()
    })
}

/// Tokens describing an exported `const` or `static` of type `ty`.
///
/// Its value is converted like a return value. A `LazyLock<T>` converts
/// through the value it holds, so describe `T`.
pub(crate) fn global(ty: &syn::Type, json: bool) -> TsTokens {
    match first_type_arg(ty, &["LazyLock"]) {
        Some(inner) if !type_needs_fallback(ty) => {
            let ty = substitute_lifetimes_with_static(ty);
            let inner = substitute_lifetimes_with_static(&inner);
            choose(
                is_lazy_lock_of(&ty, &inner),
                value(&inner, json),
                value(&ty, json),
            )
        }
        _ => value(ty, json),
    }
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
    if let Position::Return = position {
        return json_probe(ty);
    }
    // An `Option` behind an alias (`type Maybe<T> = Option<T>`), or a type
    // named `Option` that isn't one: its JSON type, already `T | null` for an
    // `Option`, comes from the whole type.
    let by_type = choose(
        is_option(ty),
        optional(json_probe(ty), " | undefined"),
        json_probe(ty),
    );
    match first_type_arg(ty, &["Option"]) {
        // Spelled `Option<T>`: describe `T` (visible to the adapter lookup),
        // once a probe confirms that's what it is.
        Some(inner) => choose(
            is_option_of(ty, &inner),
            optional(json_probe(&inner), " | null | undefined"),
            by_type,
        ),
        None => by_type,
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

/// The JSON probe for the `Ok` type of a `Result` `ty` (`TsJson`, then an
/// adapter's `TsJsonExt`, then `unknown`).
fn json_ok_probe(ty: &syn::Type) -> TsTokens {
    (
        quote::quote!(|| {
            use neon::macro_internal::TsJsonFallback as _;
            let __probe = neon::macro_internal::TsJsonOkProbe::<#ty>(std::marker::PhantomData);
            (&__probe).ts_json_of()
        }),
        quote::quote!(|decls| {
            use neon::macro_internal::TsJsonFallback as _;
            let __probe = neon::macro_internal::TsJsonOkProbe::<#ty>(std::marker::PhantomData);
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
