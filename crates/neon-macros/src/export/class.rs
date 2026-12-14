use proc_macro2::TokenStream;
use quote::quote;
use syn::spanned::Spanned;

pub(crate) mod meta;

pub(super) fn export(meta: meta::Meta, input: syn::ItemImpl) -> proc_macro::TokenStream {
    // Extract the class name from the impl block
    let class_ident = match extract_class_ident(&input) {
        Ok(ident) => ident,
        Err(err) => return err.into_compile_error().into(),
    };

    let rust_class_name = syn::ext::IdentExt::unraw(&class_ident).to_string();

    // Determine the JavaScript class name and export name based on the parsed metadata
    // CASE 1: #[export(class, name = "X")] -> both class and export use "X"
    // CASE 2: #[export(class(name = "X"))] -> both class and export use "X"
    // CASE 3: #[export(class(name = "X"), name = "Y")] -> class uses "X", export uses "Y"
    let (js_class_name, export_name) = match (&meta.class_name, &meta.export_name) {
        // CASE 3: Both specified - use each for its purpose
        (Some(class_name), Some(export_name)) => (Some(class_name), export_name.value()),

        // CASE 2: Only class name specified - use for both
        (Some(class_name), None) => (Some(class_name), class_name.value()),

        // CASE 1: Only export name specified - use for both
        (None, Some(export_name)) => (Some(export_name), export_name.value()),

        // Default: No names specified - use Rust type name
        (None, None) => (None, rust_class_name.clone()),
    };

    // The class name is a binding in the generated JavaScript (`class Name {}`),
    // so it must be an identifier. The export name is only a property key, so
    // it can be any string.
    if let Some(class_name) = js_class_name {
        if let Some(error) = crate::name::js_class_name_error(&class_name.value()) {
            let hint = if meta.class_name.is_none() {
                " (this `name` sets both the class name and the export name; use \
                 `class(name = \"...\")` to give the class a different name)"
            } else {
                ""
            };
            return syn::Error::new(class_name.span(), format!("{error}{hint}"))
                .into_compile_error()
                .into();
        }
    }
    if let Some(error) = crate::name::export_name_error(&export_name) {
        let span = meta
            .export_name
            .as_ref()
            .or(meta.class_name.as_ref())
            .map_or(class_ident.span(), |lit| lit.span());
        return syn::Error::new(span, error).into_compile_error().into();
    }
    let js_class_name = js_class_name.map(syn::LitStr::value);

    // Generate the class using the existing class implementation
    let class_input: proc_macro::TokenStream = quote!(#input).into();
    let class_options = crate::class::ClassOptions {
        custom_class_name: js_class_name,
        export_name: Some(export_name.clone()),
        ts_skip: meta.ts_skip,
    };
    let class_output = crate::class::class_with_options(
        proc_macro::TokenStream::new(),
        class_input,
        class_options,
    );
    let class_tokens: TokenStream = class_output.into();

    // Use the determined export name
    let export_name = quote!(#export_name);

    // Create the export registration function
    let create_name = quote::format_ident!("__NEON_EXPORT_CREATE__{}", class_ident);
    let create_fn = quote!(
        #[doc(hidden)]
        #[allow(non_snake_case)]
        #[neon::macro_internal::linkme::distributed_slice(neon::macro_internal::EXPORTS)]
        #[linkme(crate = neon::macro_internal::linkme)]
        fn #create_name<'cx>(
            cx: &mut neon::context::ModuleContext<'cx>,
        ) -> neon::result::NeonResult<(&'static str, neon::handle::Handle<'cx, neon::types::JsValue>)> {
            use neon::object::Class;
            static NAME: &str = #export_name;

            #class_ident::constructor(cx).map(|v| (
                NAME,
                neon::handle::Handle::upcast(&v),
            ))
        }
    );

    // Combine the class implementation with the export registration
    quote!(
        #class_tokens
        #create_fn
    )
    .into()
}

// Extract the class identifier from an impl block
fn extract_class_ident(input: &syn::ItemImpl) -> syn::Result<syn::Ident> {
    match &*input.self_ty {
        syn::Type::Path(syn::TypePath {
            path: syn::Path { segments, .. },
            ..
        }) => {
            let syn::PathSegment { ident, .. } = segments
                .last()
                .ok_or_else(|| syn::Error::new(input.self_ty.span(), "Expected type name"))?;
            Ok(ident.clone())
        }
        _ => Err(syn::Error::new(
            input.self_ty.span(),
            "Class export can only be applied to named types",
        )),
    }
}
