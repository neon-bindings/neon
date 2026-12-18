//! Shared TypeScript metadata codegen for the export and class macros.
//!
//! Each argument or return type is described by the conversion that actually
//! runs at that position:
//!
//! - **JSON** (`#[neon::export(json)]`, or a top-level `Json<T>`): the payload's
//!   serde_json type, via `TsJson` (or the JSON provider of an adapter, such as
//!   `neon-ts-rs`, if imported).
//! - **Bare argument**: the values `TryFromJs` accepts, via `TsFromJs`.
//! - **Bare return**: the value `TryIntoJs` produces, via `TsIntoJs`.
//!
//! The macro can't tell which applies from a type's spelling (a `Result` or
//! `Json` may be behind an alias), so it doesn't decide: it emits a *dispatch
//! chain*, a sequence of method calls on the type as written, which the
//! compiler resolves at the export, ending in a probe that falls back to
//! `unknown` instead of failing to compile. How it works is documented in
//! `neon::typescript::dispatch`; this module only chooses each position's
//! steps.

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
    let peel = match position {
        Position::Param => Peel::Nothing,
        Position::Return => Peel::ReturnedResult,
    };
    describe(ty, json, position, peel)
}

/// Tokens describing an exported value that's converted like a return value
/// but isn't the result of a call: a class's static property.
///
/// A bare `Result` value converts like a returned one (the `Err` is thrown),
/// but through JSON a value is serialized whole, so a `Result` is data
/// (`{ "Ok": … }`), not control flow.
pub(crate) fn value(ty: &syn::Type, json: bool) -> TsTokens {
    describe(ty, json, Position::Return, Peel::Value)
}

/// Tokens describing an exported `const` or `static`: a value, which converts
/// through the `T` in a `LazyLock<T>`.
pub(crate) fn global(ty: &syn::Type, json: bool) -> TsTokens {
    describe(ty, json, Position::Return, Peel::Global)
}

/// Which wrappers a position looks through before describing its type.
#[derive(Clone, Copy)]
enum Peel {
    /// Nothing (an argument).
    Nothing,
    /// A returned `Result`, whose `Err` is thrown, so only its `Ok` value
    /// reaches JavaScript. That's so even when the return is JSON: the
    /// `Result` is control flow, not part of the serialized value.
    ReturnedResult,
    /// A value's `Result` (a class's static property), which is control flow
    /// when converted bare, but serialized whole, as data, through JSON.
    Value,
    /// An exported `const` or `static`: a value, after looking through a
    /// `LazyLock`.
    Global,
}

fn describe(ty: &syn::Type, json: bool, position: Position, peel: Peel) -> TsTokens {
    // `impl Trait`, `Self`, and unsized slices can't name a probe type.
    if type_needs_fallback(ty) {
        return literal("unknown");
    }

    let ty = substitute_lifetimes_with_static(ty);

    // A reference argument (`&Class`, `&RefCell<T>`) is extracted from its
    // referent's JS value, so it's described by the referent. Peeling it from
    // the spelling is safe, unlike other wrappers: a referent is always a
    // complete type of its own.
    let ty = match (position, json) {
        (Position::Param, false) => peel_reference(&ty),
        _ => ty,
    };

    // The dispatch chain's steps for this position (see
    // `neon::typescript::dispatch`).
    let mut steps: Vec<&str> = Vec::new();
    if let Peel::Global = peel {
        steps.push("neon_ts_peel_lazy_lock");
    }
    match peel {
        Peel::Nothing => {}
        Peel::ReturnedResult => steps.push("neon_ts_peel_result"),
        Peel::Value | Peel::Global if !json => steps.push("neon_ts_peel_result"),
        Peel::Value | Peel::Global => {}
    }
    match (json, position) {
        (true, Position::Param) => steps.push("neon_ts_json_param"),
        (true, Position::Return) => steps.push("neon_ts_json_return"),
        (false, Position::Param) => steps.extend(["neon_ts_bare", "neon_ts_finish_param"]),
        (false, Position::Return) => steps.extend(["neon_ts_bare", "neon_ts_finish_return"]),
    }

    dispatch_chain(&ty, &steps)
}

/// Tokens running the dispatch chain `steps` on `ty`, then the probe they end
/// in.
///
/// Every step is an autoref-specialized method call, `(&stage).step()`, so the
/// chain names only `ty` itself; each step's result type is inferred. The last
/// step also takes the export's JSON provider, which is selected first, by
/// what the export's module imports (see `neon_typescript::ProviderProbe`).
fn dispatch_chain(ty: &syn::Type, steps: &[&str]) -> TsTokens {
    let mut chain = quote::quote!(neon::macro_internal::Shape::<#ty>::new());
    for (i, step) in steps.iter().enumerate() {
        let step = syn::Ident::new(step, proc_macro2::Span::call_site());
        chain = if i + 1 == steps.len() {
            quote::quote!((&#chain).#step(__provider))
        } else {
            quote::quote!((&#chain).#step())
        };
    }
    let provider = quote::quote! {
        let __provider = (&neon::macro_internal::ProviderProbe).neon_ts_provider();
    };
    (
        quote::quote!(|| {
            use neon::macro_internal::dispatch_prelude::*;
            #provider
            let (__probe, __suffix) = #chain;
            let __ts: std::borrow::Cow<'static, str> = (&__probe).neon_ts_type_of();
            if __suffix.is_empty() {
                __ts
            } else {
                std::borrow::Cow::Owned(format!("{}{}", __ts, __suffix))
            }
        }),
        quote::quote!(|decls| {
            use neon::macro_internal::dispatch_prelude::*;
            #provider
            let (__probe, _) = #chain;
            (&__probe).neon_ts_collect_of(decls)
        }),
    )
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
