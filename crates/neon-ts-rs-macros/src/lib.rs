//! The `neon_ts_rs::TsJson` bridge derive. Generates a
//! `neon_typescript::TsJson` impl for a user type by delegating to the
//! type's `ts_rs::TS` impl (via the runtime helpers in `neon-ts-rs`). Reads
//! nothing about the type's fields or serde attributes.

use proc_macro::TokenStream;
use quote::quote;
use syn::{parse_macro_input, parse_quote, DeriveInput};

#[proc_macro_derive(TsJson)]
pub fn derive_ts_json(input: TokenStream) -> TokenStream {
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
