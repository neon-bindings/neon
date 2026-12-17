// Project the cast path from rustc's expanded crate. The contracts are in
// contracts.rs. The emitted methods keep Neon's parameters, generics and bodies.
use std::collections::BTreeMap;
use std::io::{self, Read};

use proc_macro2::TokenStream;
use quote::{quote, ToTokens};
use syn::{ImplItem, Item, ItemImpl, ItemStruct, ReturnType, Signature, TraitItem, Type};

fn module<'a>(items: &'a [Item], name: &str) -> &'a [Item] {
    items
        .iter()
        .find_map(|item| match item {
            Item::Mod(m) if m.ident == name => {
                Some(m.content.as_ref().expect("expanded module").1.as_slice())
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing module {name}"))
}

fn walk(items: &[Item]) -> Vec<&Item> {
    let mut all = Vec::new();
    for item in items {
        all.push(item);
        if let Item::Mod(m) = item {
            if let Some((_, children)) = &m.content {
                all.extend(walk(children));
            }
        }
    }
    all
}

fn type_name(ty: &Type) -> Option<String> {
    let Type::Path(p) = ty else { return None };
    Some(p.path.segments.last()?.ident.to_string())
}

fn trait_name(i: &ItemImpl) -> Option<String> {
    Some(i.trait_.as_ref()?.1.segments.last()?.ident.to_string())
}

fn annotated(sig: &Signature, body: &syn::Block, post: TokenStream) -> TokenStream {
    let mut sig = sig.clone();
    let ReturnType::Type(_, ty) = std::mem::replace(&mut sig.output, ReturnType::Default) else {
        panic!("expected return type")
    };
    let bounds = sig.generics.where_clause.take();
    quote!(#sig -> (out: #ty) #bounds ensures #post #body)
}

fn transparent(s: &ItemStruct) {
    assert!(
        s.attrs.iter().any(|a| a.path().is_ident("repr")
            && a.parse_args::<syn::Ident>()
                .is_ok_and(|r| r == "transparent")),
        "{} needs repr(transparent)",
        s.ident
    );
}

fn emit(item: TokenStream) {
    println!("verus! {{ {item} }}");
}

fn deref_impl(i: &ItemImpl) {
    let mut i = i.clone();
    for member in &mut i.items {
        if let ImplItem::Fn(f) = member {
            assert_eq!(f.sig.ident, "deref");
            assert_eq!(
                f.block,
                syn::parse_quote!({ unsafe { mem::transmute(&self.value) } })
            );
            let f = annotated(&f.sig, &f.block, quote!(out.packed() == self.local()));
            *member = ImplItem::Verbatim(quote!(#[verifier::external_body] #f));
        }
    }
    emit(quote!(#i));
}

fn handle_items(items: &[Item]) {
    let mut found_public_cast = false;
    for item in items {
        match item {
            Item::Struct(s) if s.ident == "Handle" => {
                transparent(s);
                emit(quote!(#s));
            }
            Item::Struct(s) if s.ident == "DowncastError" => emit(quote!(#s)),
            Item::Type(t) if t.ident == "DowncastResult" => {
                assert_eq!(
                    *t.ty,
                    syn::parse_quote!(Result<Handle<'a, T>, DowncastError<F, T>>)
                );
                emit(quote!(#t));
            }
            Item::Impl(i) => {
                let ty = &i.self_ty;
                let name = type_name(ty);
                let generics = &i.generics;
                match (name.as_deref(), trait_name(i).as_deref()) {
                    (Some("Handle"), Some("Clone" | "Copy")) => emit(quote!(#i)),
                    (Some("Handle"), Some("Deref")) => deref_impl(i),
                    (Some("Handle" | "DowncastError"), None) => {}
                    _ => continue,
                }
                if i.trait_.is_some() {
                    continue;
                }
                for member in &i.items {
                    let ImplItem::Fn(f) = member else { continue };
                    let vis = &f.vis;
                    match (name.as_deref(), f.sig.ident.to_string().as_str()) {
                        (Some("Handle"), "new_internal") => {
                            let f =
                                annotated(&f.sig, &f.block, quote!(out.local() == value.packed()));
                            emit(quote!(impl #generics #ty { #vis #f }));
                        }
                        (Some("Handle"), "downcast") => {
                            assert_eq!(**ty, syn::parse_quote!(Handle<'a, T>));
                            assert_eq!(
                                f.sig.output,
                                syn::parse_quote!(-> DowncastResult<'a,T,U>),
                                "review output lifetime"
                            );
                            let f = annotated(
                                &f.sig,
                                &f.block,
                                quote!(cast_result(self, out, old(cx).type_matches())),
                            );
                            // The public entry point dispatches through the cast-capable trait.
                            let method = quote!(impl #generics #ty { #vis #f });
                            println!("mod api {{ use super::*; use super::Cast as Value; verus! {{ {method} }} }}");
                            found_public_cast = true;
                        }
                        (Some("DowncastError"), "new") => emit(quote!(impl #generics #ty { #f })),
                        (Some("Handle"), "to_local") => {
                            panic!("review inherent method shadowing ValueInternal::to_local")
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    assert!(found_public_cast, "missing Handle::downcast");
}

fn value_items(items: &[&Item]) {
    let mut fields = BTreeMap::new();
    let mut instances = Vec::new();
    for item in items {
        let Item::Impl(i) = item else { continue };
        let ty = &i.self_ty;
        match trait_name(i).as_deref() {
            Some("Binary") => emit(quote!(impl Binary for #ty {})),
            Some("ValueInternal") => {
                let name = type_name(ty).expect("expected concrete wrapper");
                // JsBox has a separate native-payload contract.
                if name == "JsBox" {
                    continue;
                }
                let mut methods = Vec::new();
                for member in &i.items {
                    if let ImplItem::Fn(f) = member {
                        match f.sig.ident.to_string().as_str() {
                            "from_local" | "to_local" => methods.push(f),
                            "downcast" => panic!("review overridden downcast for {name}"),
                            _ => {}
                        }
                    }
                }
                emit(quote!(impl Value for #ty { #(#methods)* } impl Cast for #ty {}));
                fields.insert(name, None);
                instances.push(quote!(#ty).to_string());
            }
            _ => {}
        }
    }

    for item in items {
        let Item::Struct(s) = item else { continue };
        let Some(field) = fields.get_mut(&s.ident.to_string()) else {
            continue;
        };
        transparent(s);
        for (index, f) in s.fields.iter().enumerate() {
            match f.ty.to_token_stream().to_string().as_str() {
                "raw :: Local" => {
                    assert!(field.is_none(), "multiple local fields on {}", s.ident);
                    *field = Some(f.ident.as_ref().map_or_else(
                        || syn::Index::from(index).to_token_stream(),
                        ToTokens::to_token_stream,
                    ));
                }
                "PhantomData < T >" => {}
                _ => panic!("review retained field on {}", s.ident),
            }
        }
        emit(quote!(#s));
    }

    for item in items {
        let Item::Impl(i) = item else { continue };
        if trait_name(i).as_deref() != Some("TransparentNoCopyWrapper") {
            continue;
        }
        let Some(field) = type_name(&i.self_ty).and_then(|name| fields.get(&name)) else {
            continue;
        };
        let field = field.as_ref().expect("missing raw local");
        let mut i = i.clone();
        i.items.push(ImplItem::Verbatim(
            quote!(closed spec fn packed(&self) -> Self::Inner { self.#field }),
        ));
        emit(quote!(#i));
    }
    assert!(fields.contains_key("JsTypedArray") && fields.contains_key("JsValue"));
    eprintln!(
        "Checking {} value implementations: {}",
        instances.len(),
        instances.join(", ")
    );
}

fn raw_types(sys: &[Item]) {
    let bindings = module(module(sys, "bindings"), "types");
    let types = bindings.iter().filter(|item| match item {
        Item::Struct(s) => s.ident == "Value__" || s.ident == "Env__",
        Item::Type(t) => t.ident == "Value" || t.ident == "Env",
        _ => false,
    });
    let local = module(sys, "raw")
        .iter()
        .find(|item| matches!(item, Item::Type(t) if t.ident == "Local"))
        .expect("missing raw::Local");
    emit(quote!(pub mod napi { #(#types)* } pub mod raw { use super::napi; #local }));
}

fn main() {
    let mut src = String::new();
    io::stdin().read_to_string(&mut src).unwrap();
    let root = syn::parse_file(&src).expect("parse rustc -Zunpretty=expanded");
    let types = module(&root.items, "types_impl");
    let private = module(types, "private");
    let default_cast = private
        .iter()
        .find_map(|item| match item {
            Item::Trait(t) if t.ident == "ValueInternal" => t.items.iter().find_map(|m| match m {
                TraitItem::Fn(f) if f.sig.ident == "downcast" => Some(f),
                _ => None,
            }),
            _ => None,
        })
        .expect("missing default ValueInternal::downcast");
    let method = annotated(
        &default_cast.sig,
        default_cast.default.as_ref().unwrap(),
        quote!(checked_cast(&other, out, old(cx).type_matches)),
    );
    println!(
        "{}",
        include_str!("../contracts.rs").replace("DEFAULT_DOWNCAST", &method.to_string())
    );
    raw_types(module(&root.items, "sys"));
    handle_items(module(&root.items, "handle"));
    value_items(&walk(types));
}
