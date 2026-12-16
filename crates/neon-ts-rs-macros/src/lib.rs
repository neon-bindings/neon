//! The `neon_ts_rs::TsDeclare` derive. Generates a `neon_typescript::TsJson`
//! impl for a user type by delegating to the type's `ts_rs::TS` impl (via the
//! runtime helpers in `neon-ts-rs`). Reads nothing about the type's fields or
//! serde attributes: ts-rs does that.
//!
//! The derive is named for what it gives the user (the type's part in Neon's
//! declaration file) rather than after the trait, so that next to `TS` it
//! says what it adds. The trait keeps its name, `TsJson`, after Neon's `Json`
//! conversion, like `TsFromJs` and `TsIntoJs`.

use proc_macro::TokenStream;
use quote::quote;
use syn::{parse_macro_input, parse_quote, DeriveInput};

/// Lets Neon include a type in the declaration file (`.d.ts`) it generates.
///
/// ts-rs describes the type in TypeScript, using its `TS` trait. Neon
/// generates one declaration file for all of an addon's exports, and this
/// derive is how it asks each type for its part of that file. Derive both on
/// every type you exchange as JSON:
///
/// ```ignore
/// use neon_ts_rs::prelude::*;
///
/// #[derive(serde::Serialize, serde::Deserialize, TS, TsDeclare)]
/// #[serde(rename_all = "camelCase")]
/// struct SearchHit {
///     doc_id: u32,
///     score: Option<f64>,
/// }
/// ```
///
/// It implements `neon_typescript::TsJson` (Neon's trait for its `Json`
/// conversion) by delegating to the type's `ts_rs::TS` impl.
#[proc_macro_derive(TsDeclare)]
pub fn derive_ts_declare(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    let name = &input.ident;

    // The delegated helpers require exactly `Self: ts_rs::TS + 'static`, so
    // that's the bound. Bounding each type parameter instead (`T: TS`) would
    // get it wrong whenever the type's `TS` impl has different bounds: extra
    // ones (`#[ts(bound = "T: TS + Clone")]`, or a handwritten impl) wouldn't
    // be implied, and weaker ones would be needlessly required.
    //
    // `'static` makes a lifetime-parameterized type's impl apply to its
    // `'static` instantiation, which is what the export macros probe (they
    // rewrite lifetimes to `'static`).
    let mut generics = input.generics.clone();
    generics
        .make_where_clause()
        .predicates
        .push(parse_quote!(Self: ::ts_rs::TS + 'static));
    let (impl_generics, ty_generics, where_clause) = generics.split_for_impl();

    let expanded = quote! {
        impl #impl_generics ::neon_ts_rs::__private::TsJson for #name #ty_generics #where_clause {
            fn ts_json() -> ::std::borrow::Cow<'static, str> {
                ::neon_ts_rs::ts_json::<Self>()
            }
            fn ts_json_collect(decls: &mut ::std::collections::BTreeMap<::std::string::String, ::std::string::String>) {
                ::neon_ts_rs::ts_json_collect::<Self>(decls)
            }
        }
    };

    expanded.into()
}
