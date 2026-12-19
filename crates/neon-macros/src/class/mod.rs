mod meta;

use super::name::{is_valid_js_identifier, replace_self_in_type};
use proc_macro2::TokenStream;
use syn::{spanned::Spanned, Ident, ImplItemFn};

struct ClassItems {
    consts: Vec<syn::ImplItemConst>,
    fns: Vec<syn::ImplItemFn>,
    constructor: Option<syn::ImplItemFn>,
    has_finalizer: bool,
}

// Check if a method receiver is mutable (&mut self)
fn is_receiver_mutable(sig: &syn::Signature) -> bool {
    if let Some(syn::FnArg::Receiver(receiver)) = sig.inputs.first() {
        receiver.mutability.is_some()
    } else {
        false
    }
}

// Enum to track what kind of parameter we're dealing with
enum ParamKind {
    Value,
    Ref(Box<syn::Type>), // The inner type of the reference (e.g., Point for &Point)
    RefMut(Box<syn::Type>), // The inner type of the mutable reference (e.g., Point for &mut Point)
}

impl ParamKind {
    fn from_type(ty: &syn::Type) -> Self {
        match ty {
            syn::Type::Reference(type_ref) => {
                // Any reference to a path type (e.g., &Point, &mut Point, &Message)
                if let syn::Type::Path(_) = &*type_ref.elem {
                    if type_ref.mutability.is_some() {
                        ParamKind::RefMut(type_ref.elem.clone())
                    } else {
                        ParamKind::Ref(type_ref.elem.clone())
                    }
                } else {
                    ParamKind::Value
                }
            }
            _ => ParamKind::Value,
        }
    }
}

// Extract parameter types from signature, skipping self, context, and this
fn extract_param_types(sig: &syn::Signature, has_context: bool, has_this: bool) -> Vec<ParamKind> {
    let skip_count = 1 + (has_context as usize) + (has_this as usize);

    sig.inputs
        .iter()
        .skip(skip_count)
        .filter_map(|arg| match arg {
            syn::FnArg::Typed(pat_type) => Some(ParamKind::from_type(&pat_type.ty)),
            syn::FnArg::Receiver(_) => None,
        })
        .collect()
}

fn generate_method_wrapper(
    meta: &meta::Meta,
    class_id: &syn::Ident,
    sig: &syn::Signature,
) -> TokenStream {
    // Validate method attributes
    if let Err(err) = validate_method_attributes(meta, sig) {
        return err.into_compile_error();
    }

    let internal_name = &sig.ident;
    let external_name_string = match &meta.name {
        Some(name) => name.value(),
        None => crate::name::to_camel_case(&syn::ext::IdentExt::unraw(internal_name).to_string()),
    };
    let external_name_str = &external_name_string[..];
    let is_mut = is_receiver_mutable(sig);

    // Check for context parameter and generate context extraction/argument
    let (context_extract, context_arg) = match context_parse(meta, sig) {
        Ok((extract, arg)) => (extract, arg),
        Err(err) => return err.into_compile_error(),
    };

    // Determine if method has context parameter
    let has_context = context_arg.is_some();

    // Check for this parameter
    let has_this = check_this(meta, sig, has_context);

    // Generate this extraction if needed
    let this_extract = if has_this {
        quote::quote!(
            let js_this: neon::handle::Handle<neon::types::JsObject> = cx.this()?;
            let this = neon::types::extract::TryFromJs::from_js(&mut cx, neon::handle::Handle::upcast(&js_this))?;
        )
    } else {
        quote::quote!()
    };

    // Generate this argument for method call
    let this_arg = if has_this {
        quote::quote!(this,)
    } else {
        quote::quote!()
    };

    // Analyze parameter types to determine which are references
    let param_types = extract_param_types(sig, has_context, has_this);
    let num_args = param_types.len();

    // Generate tuple fields for cx.args() extraction and type annotations
    let (tuple_fields, ref_type_annotations): (Vec<_>, Vec<_>) = param_types
        .iter()
        .enumerate()
        .map(|(i, param_kind)| {
            let name = quote::format_ident!("a{i}");
            match param_kind {
                ParamKind::Ref(_) | ParamKind::RefMut(_) => {
                    // For reference parameters, extract as a generic arg then type annotate
                    let obj_name = quote::format_ident!("a{i}_obj");
                    let annotation = quote::quote! {
                        let #obj_name: neon::handle::Handle<neon::types::JsObject> = #obj_name;
                    };
                    (quote::quote!(#obj_name), Some(annotation))
                }
                ParamKind::Value => {
                    // For value parameters, use existing logic with JSON wrapping if needed
                    let field = if meta.json {
                        quote::quote!(neon::types::extract::Json(#name))
                    } else {
                        quote::quote!(#name)
                    };
                    (field, None)
                }
            }
        })
        .unzip();

    // Generate guard extraction code for reference parameters
    let ref_guards = param_types.iter().enumerate().filter_map(|(i, param_kind)| {
        match param_kind {
            ParamKind::Ref(inner_type) => {
                let obj_name = quote::format_ident!("a{i}_obj");
                let guard_name = quote::format_ident!("_guard_a{i}");
                let arg_name = quote::format_ident!("a{i}");

                Some(quote::quote! {
                    let #guard_name = <#inner_type as neon::types::extract::TryFromJsRef>::from_js_ref(
                        &mut cx,
                        neon::handle::Handle::upcast(&#obj_name)
                    )?;
                    let #arg_name: &#inner_type = &*#guard_name;
                })
            }
            ParamKind::RefMut(inner_type) => {
                let obj_name = quote::format_ident!("a{i}_obj");
                let guard_name = quote::format_ident!("_guard_a{i}");
                let arg_name = quote::format_ident!("a{i}");

                Some(quote::quote! {
                    let mut #guard_name = <#inner_type as neon::types::extract::TryFromJsRefMut>::from_js_ref_mut(
                        &mut cx,
                        neon::handle::Handle::upcast(&#obj_name)
                    )?;
                    let #arg_name: &mut #inner_type = &mut *#guard_name;
                })
            }
            ParamKind::Value => None,
        }
    });

    // Generate argument list for method call
    let args = (0..num_args).map(|i| quote::format_ident!("a{i}"));

    // Tag whether we should JSON wrap results
    let return_tag = if meta.json {
        quote::format_ident!("NeonJsonTag")
    } else {
        quote::format_ident!("NeonValueTag")
    };

    // Generate result conversion based on JSON setting
    let result_extract = quote::quote!({
        use neon::macro_internal::{ToNeonMarker, #return_tag as NeonReturnTag};
        (&res).to_neon_marker::<NeonReturnTag>().neon_into_js(&mut cx, res)
    });

    match meta.kind {
        meta::Kind::Async => {
            let borrow_call = if is_mut {
                quote::quote! {
                    let mut instance = instance_cell.borrow_mut();
                    let instance = &mut *instance;
                }
            } else {
                quote::quote! {
                    let instance = instance_cell.borrow();
                    let instance = &*instance;
                }
            };

            quote::quote! {
                JsFunction::with_name(cx, #external_name_str, |mut cx| {
                    use neon::result::ResultExt;

                    let js_this: neon::handle::Handle<neon::types::JsObject> = cx.this()?;
                    let instance_cell: &std::cell::RefCell<#class_id> = neon::object::unwrap(&mut cx, js_this)?.or_throw(&mut cx)?;

                    // Context extraction if needed
                    #context_extract

                    // This extraction if needed
                    #this_extract

                    // Extract non-context/this arguments with JSON wrapping if needed
                    let (#(#tuple_fields,)*) = cx.args()?;

                    // Type annotations for reference parameters
                    #(#ref_type_annotations)*

                    // Unwrap reference parameters and create guards
                    #(#ref_guards)*

                    // Borrow from RefCell
                    #borrow_call

                    // Call the method with &self or &mut self - developer controls cloning in their impl
                    let fut = instance.#internal_name(#context_arg #this_arg #(#args),*);
                    // Always use NeonValueTag for Future conversion, JSON only applies to final result
                    let fut = {
                        use neon::macro_internal::{ToNeonMarker, NeonValueTag};
                        (&fut).to_neon_marker::<NeonValueTag>().into_neon_result(&mut cx, fut)?
                    };
                    neon::macro_internal::spawn(&mut cx, fut, |mut cx, res| #result_extract)
                })
            }
        }
        meta::Kind::AsyncFn => {
            quote::quote! {
                JsFunction::with_name(cx, #external_name_str, |mut cx| {
                    use neon::result::ResultExt;

                    let js_this: neon::handle::Handle<neon::types::JsObject> = cx.this()?;
                    let instance_cell: &std::cell::RefCell<#class_id> = neon::object::unwrap(&mut cx, js_this)?.or_throw(&mut cx)?;

                    // Context extraction if needed
                    #context_extract

                    // This extraction if needed
                    #this_extract

                    // Extract non-context/this arguments with JSON wrapping if needed
                    let (#(#tuple_fields,)*) = cx.args()?;

                    // Type annotations for reference parameters
                    #(#ref_type_annotations)*

                    // Unwrap reference parameters and create guards
                    #(#ref_guards)*

                    // Clone the instance to move into async fn (takes self by value)
                    let instance_clone = instance_cell.borrow().clone();

                    // Call the async fn method - it takes self by value to produce 'static Future
                    let fut = instance_clone.#internal_name(#context_arg #this_arg #(#args),*);

                    neon::macro_internal::spawn(&mut cx, fut, |mut cx, res| #result_extract)
                })
            }
        }
        meta::Kind::Task => {
            quote::quote! {
                JsFunction::with_name(cx, #external_name_str, |mut cx| {
                    use neon::result::ResultExt;

                    let js_this: neon::handle::Handle<neon::types::JsObject> = cx.this()?;
                    let instance_cell: &std::cell::RefCell<#class_id> = neon::object::unwrap(&mut cx, js_this)?.or_throw(&mut cx)?;

                    // Context extraction if needed
                    #context_extract

                    // This extraction if needed
                    #this_extract

                    // Clone the instance to move into the task (takes self by value)
                    let instance_clone = instance_cell.borrow().clone();

                    // Extract non-context/this arguments with JSON wrapping if needed
                    let (#(#tuple_fields,)*) = cx.args()?;

                    // Type annotations for reference parameters
                    #(#ref_type_annotations)*

                    // Unwrap reference parameters and create guards
                    #(#ref_guards)*

                    let promise = neon::context::Context::task(&mut cx, move || {
                        instance_clone.#internal_name(#context_arg #this_arg #(#args),*)
                    })
                    .promise(|mut cx, res| #result_extract);
                    Ok(promise.upcast::<neon::types::JsValue>())
                })
            }
        }
        meta::Kind::Normal => {
            let borrow_call = if is_mut {
                quote::quote! {
                    let mut instance = instance_cell.borrow_mut();
                    let instance = &mut *instance;
                }
            } else {
                quote::quote! {
                    let instance = instance_cell.borrow();
                    let instance = &*instance;
                }
            };

            quote::quote! {
                JsFunction::with_name(cx, #external_name_str, |mut cx| {
                    use neon::result::ResultExt;

                    let js_this: neon::handle::Handle<neon::types::JsObject> = cx.this()?;
                    let instance_cell: &std::cell::RefCell<#class_id> = neon::object::unwrap(&mut cx, js_this)?.or_throw(&mut cx)?;

                    // Context extraction if needed
                    #context_extract

                    // This extraction if needed
                    #this_extract

                    // Extract non-context/this arguments with JSON wrapping if needed
                    let (#(#tuple_fields,)*) = cx.args()?;

                    // Type annotations for reference parameters
                    #(#ref_type_annotations)*

                    // Unwrap reference parameters and create guards
                    #(#ref_guards)*

                    // Borrow from RefCell
                    #borrow_call

                    let res = instance.#internal_name(#context_arg #this_arg #(#args),*);
                    #result_extract
                })
            }
        }
    }
}

// Generate context extraction and argument for class methods
fn context_parse(
    opts: &meta::Meta,
    sig: &syn::Signature,
) -> syn::Result<(
    Option<proc_macro2::TokenStream>,
    Option<proc_macro2::TokenStream>,
)> {
    match opts.kind {
        // Allow borrowing from context
        meta::Kind::Async | meta::Kind::Normal if check_context(opts, sig)? => {
            Ok((None, Some(quote::quote!(&mut cx,))))
        }

        // Require `'static` arguments
        meta::Kind::AsyncFn | meta::Kind::Task if check_channel(opts, sig)? => Ok((
            Some(quote::quote!(let ch = neon::context::Context::channel(&mut cx);)),
            Some(quote::quote!(ch,)),
        )),

        _ => Ok((None, None)),
    }
}

// Check if a sync method has a context argument (adapted from export function)
// Key difference from #[export]: methods have &self as first param, so context is second param
fn check_context(opts: &meta::Meta, sig: &syn::Signature) -> syn::Result<bool> {
    // Extract the first argument (after &self)
    let ty = match first_arg(opts, sig)? {
        Some(arg) => arg,
        None => return Ok(false),
    };

    // Extract the reference type
    let ty = match &*ty.ty {
        // Tried to use a borrowed Channel
        syn::Type::Reference(ty) if !opts.context && is_channel_type(&ty.elem) => {
            return Err(syn::Error::new(
                ty.elem.span(),
                "Expected `&mut Cx` instead of a `Channel` reference.",
            ))
        }

        syn::Type::Reference(ty) => ty,

        // Context needs to be a reference
        _ if opts.context || is_context_type(&ty.ty) => {
            return Err(syn::Error::new(
                ty.ty.span(),
                "Context parameters must be a `&mut` reference. Try `&mut FunctionContext` or `&mut Cx`.",
            ))
        }

        // Hint that `Channel` should be swapped for `&mut Cx`
        _ if is_channel_type(&ty.ty) => {
            return Err(syn::Error::new(
                ty.ty.span(),
                "Unexpected `Channel` in sync method. Use `&mut FunctionContext` for sync methods, or `Channel` in async/task methods.",
            ))
        }

        _ => return Ok(false),
    };

    // Not a forced or inferred context
    if !opts.context && !is_context_type(&ty.elem) {
        return Ok(false);
    }

    // Context argument must be mutable
    if ty.mutability.is_none() {
        return Err(syn::Error::new(ty.span(), "Must be a `&mut` reference."));
    }

    // All tests passed!
    Ok(true)
}

// Check if an async method has a Channel argument (adapted from export function)
fn check_channel(opts: &meta::Meta, sig: &syn::Signature) -> syn::Result<bool> {
    // Extract the first argument (after &self)
    let ty = match first_arg(opts, sig)? {
        Some(arg) => arg,
        None => return Ok(false),
    };

    // Check the type
    match &*ty.ty {
        // Provided `&mut Channel` instead of `Channel`
        syn::Type::Reference(ty) if opts.context || is_channel_type(&ty.elem) => {
            Err(syn::Error::new(
                ty.span(),
                "Expected an owned `Channel` instead of a reference.",
            ))
        }

        // Provided a `&mut Cx` instead of a `Channel`
        syn::Type::Reference(ty) if is_context_type(&ty.elem) => Err(syn::Error::new(
            ty.elem.span(),
            "Expected an owned `Channel` instead of a context reference.",
        )),

        // Found a `Channel`
        _ if opts.context || is_channel_type(&ty.ty) => Ok(true),

        // Tried to use an owned `Cx`
        _ if is_context_type(&ty.ty) => Err(syn::Error::new(
            ty.ty.span(),
            "Context is not available in async functions. Try a `Channel` instead.",
        )),

        _ => Ok(false),
    }
}

// Extract the first argument (after &self) from a method signature
fn first_arg<'a>(
    opts: &meta::Meta,
    sig: &'a syn::Signature,
) -> syn::Result<Option<&'a syn::PatType>> {
    // Extract the second argument (skip &self)
    let arg = match sig.inputs.iter().nth(1) {
        Some(arg) => arg,

        // If context was forced, error to let the user know the mistake
        None if opts.context => {
            return Err(syn::Error::new(
                sig.inputs.span(),
                "Expected a context argument after `&self` when using `#[neon(context)]`. Add a parameter like `cx: &mut FunctionContext` or remove the `context` attribute.",
            ))
        }

        None => return Ok(None),
    };

    // Expect a typed pattern; self receivers are not supported (but shouldn't appear here)
    match arg {
        syn::FnArg::Typed(ty) => Ok(Some(ty)),
        syn::FnArg::Receiver(arg) => Err(syn::Error::new(
            arg.span(),
            "Unexpected second receiver argument.",
        )),
    }
}

fn is_context_type(ty: &syn::Type) -> bool {
    let ident = match type_path_ident(ty) {
        Some(ident) => ident,
        None => return false,
    };

    ident == "FunctionContext" || ident == "Cx"
}

fn is_channel_type(ty: &syn::Type) -> bool {
    let ident = match type_path_ident(ty) {
        Some(ident) => ident,
        None => return false,
    };

    ident == "Channel"
}

// Extract the identifier from the last segment of a type's path
fn type_path_ident(ty: &syn::Type) -> Option<&syn::Ident> {
    let segment = match ty {
        syn::Type::Path(ty) => ty.path.segments.last()?,
        _ => return None,
    };

    Some(&segment.ident)
}

// Validate method attributes for common errors and conflicts
fn validate_method_attributes(meta: &meta::Meta, sig: &syn::Signature) -> syn::Result<()> {
    // Check for conflicting async attributes
    if matches!(meta.kind, meta::Kind::AsyncFn) && matches!(meta.kind, meta::Kind::Async) {
        return Err(syn::Error::new(
            sig.span(),
            "Cannot combine `async fn` with `#[neon(async)]` attribute",
        ));
    }

    // Check for async + task conflict
    if matches!(meta.kind, meta::Kind::AsyncFn | meta::Kind::Async)
        && matches!(meta.kind, meta::Kind::Task)
    {
        return Err(syn::Error::new(
            sig.span(),
            "Cannot combine async method with `#[neon(task)]` attribute",
        ));
    }

    // Validate that async fn and task methods take self by value
    if matches!(meta.kind, meta::Kind::AsyncFn | meta::Kind::Task) {
        if let Some(syn::FnArg::Receiver(receiver)) = sig.inputs.first() {
            if receiver.reference.is_some() {
                // This is &self or &mut self, but we need self by value
                let method_type = if matches!(meta.kind, meta::Kind::AsyncFn) {
                    "Async functions"
                } else {
                    "Task methods"
                };
                let reason = if matches!(meta.kind, meta::Kind::AsyncFn) {
                    "This is required because async functions capture `self` in the Future, which must be `'static` for spawning."
                } else {
                    "Since the instance is cloned before moving to the worker thread, taking `&self` would operate on a temporary reference to the clone, which is misleading."
                };
                return Err(syn::Error::new(
                    receiver.span(),
                    format!(
                        "{} in classes must take `self` by value, not `&self` or `&mut self`. {}",
                        method_type, reason
                    ),
                ));
            }
        } else {
            let method_type = if matches!(meta.kind, meta::Kind::AsyncFn) {
                "Async functions"
            } else {
                "Task methods"
            };
            return Err(syn::Error::new(
                sig.span(),
                format!(
                    "{} in classes must take `self` as their first parameter.",
                    method_type
                ),
            ));
        }
    }

    // Check for self parameter in constructor
    if sig.ident == "new" {
        if let Some(syn::FnArg::Receiver(_)) = sig.inputs.first() {
            return Err(syn::Error::new(
                sig.ident.span(),
                "Constructor methods cannot have a `self` receiver",
            ));
        }
    } else {
        fn starts_with_self_arg(sig: &syn::Signature) -> bool {
            if let Some(first_arg) = sig.inputs.first() {
                matches!(first_arg, syn::FnArg::Receiver(_))
            } else {
                false
            }
        }

        // Check for self parameter in non-constructor methods
        if !starts_with_self_arg(sig) {
            return Err(syn::Error::new(
                sig.ident.span(),
                "Class methods must have a `self` receiver (`&self` or `&mut self`) as their first parameter",
            ));
        }
    }

    Ok(())
}

// Check if a method has a `this` parameter (adapted from export function)
// For methods: &self is 1st, context is 2nd (optional), this is 3rd (or 2nd if no context)
fn check_this(opts: &meta::Meta, sig: &syn::Signature, has_context: bool) -> bool {
    static THIS: &str = "this";

    // Forced `this` argument
    if opts.this {
        return true;
    }

    // Get the parameter after &self and optional context
    let param_index = if has_context { 2 } else { 1 }; // Skip &self and optional context
    let param = match sig.inputs.iter().nth(param_index) {
        Some(param) => param,
        None => return false,
    };

    // Ignore `self` type receivers (shouldn't happen at this index, but be safe)
    let ty = match param {
        syn::FnArg::Receiver(_) => return false,
        syn::FnArg::Typed(ty) => ty,
    };

    // Check for `this` ident or a tuple struct
    let pat = match &*ty.pat {
        syn::Pat::Ident(ident) if ident.ident == THIS => return true,
        syn::Pat::TupleStruct(pat) => pat,
        _ => return false,
    };

    // Expect exactly one element in the tuple struct
    let elem = match pat.elems.first() {
        Some(elem) if pat.elems.len() == 1 => elem,
        _ => return false,
    };

    // Must be an identifier named `this`
    match elem {
        syn::Pat::Ident(ident) => ident.ident == THIS,
        _ => false,
    }
}

// Check if constructor has a context parameter using same heuristic as export functions
// * If the `context` attribute is included, must have at least one argument
// * Inferred to be context if first arg is `&mut FunctionContext` or `&mut Cx`
// * Context argument must be a `&mut` reference
fn check_constructor_context(opts: &meta::Meta, sig: &syn::Signature) -> syn::Result<bool> {
    // Extract the first argument
    let ty = match sig.inputs.first() {
        Some(syn::FnArg::Typed(ty)) => ty,
        Some(syn::FnArg::Receiver(_)) => {
            return Err(syn::Error::new(
                sig.inputs.span(),
                "Constructor cannot have a `self` receiver",
            ))
        }
        None if opts.context => {
            return Err(syn::Error::new(
                sig.inputs.span(),
                "Expected a context argument. Try removing the `context` attribute.",
            ))
        }
        None => return Ok(false),
    };

    // Extract the reference type
    let ty = match &*ty.ty {
        syn::Type::Reference(ty) => ty,

        // Context needs to be a reference
        _ if opts.context || is_context_type(&ty.ty) => {
            return Err(syn::Error::new(
                ty.ty.span(),
                "Context must be a `&mut` reference.",
            ))
        }

        _ => return Ok(false),
    };

    // Not a forced or inferred context
    if !opts.context && !is_context_type(&ty.elem) {
        return Ok(false);
    }

    // Context argument must be mutable
    if ty.mutability.is_none() {
        return Err(syn::Error::new(ty.span(), "Must be a `&mut` reference."));
    }

    // All tests passed!
    Ok(true)
}

// Generate constructor wrapper with support for context, JSON, and Result types
fn generate_constructor_wrapper(
    meta: &meta::Meta,
    class_id: &syn::Ident,
    sig: &syn::Signature,
    ctor_locals: &[Ident],
) -> syn::Result<TokenStream> {
    // Check for context parameter in constructor using same heuristic as export functions
    let has_context = check_constructor_context(meta, sig)?;

    // Determine which parameters are actual constructor arguments (skip context if present)
    let param_offset = if has_context { 1 } else { 0 };
    let arg_locals = &ctor_locals[param_offset..];

    // Generate the arguments tuple extraction
    let args_extract = {
        // Wrap arguments in Json() if needed for deserialization
        let tuple_fields = arg_locals.iter().map(|name| {
            if meta.json {
                quote::quote!(neon::types::extract::Json(#name))
            } else {
                quote::quote!(#name)
            }
        });

        // Generate type inference tokens for each argument
        let type_infers = arg_locals.iter().map(|_| {
            quote::quote! { _ }
        });

        quote::quote! {
            let (this, #(#tuple_fields,)*): (neon::handle::Handle<neon::types::JsObject>, #(#type_infers),*) = cx.args()?;
        }
    };

    // Build the argument list for calling the constructor
    let ctor_args = if has_context {
        if arg_locals.is_empty() {
            quote::quote! { &mut cx }
        } else {
            quote::quote! { &mut cx, #(#arg_locals),* }
        }
    } else {
        quote::quote! { #(#arg_locals),* }
    };

    // Generate the constructor call with Result handling
    let ctor_call = quote::quote! {
        let result = #class_id::new(#ctor_args);

        // Use ToNeonMarker to detect if result is Result<T, E> or just T
        use neon::macro_internal::{ToNeonMarker, NeonValueTag};
        let instance = (&result).to_neon_marker::<NeonValueTag>().into_neon_result(&mut cx, result)?;
    };

    // Generate the full wrapper
    Ok(quote::quote! {
        #args_extract
        #ctor_call
        neon::object::wrap(&mut cx, this, std::cell::RefCell::new(instance))?.or_throw(&mut cx)?;
        Ok(cx.undefined())
    })
}

fn group_class_items(items: Vec<syn::ImplItem>) -> Result<ClassItems, syn::Error> {
    let mut consts = Vec::new();
    let mut fns = Vec::new();
    let mut constructor = None;
    let mut has_finalizer = false;

    for item in items {
        match item {
            syn::ImplItem::Const(c) => consts.push(c),
            syn::ImplItem::Fn(f) => {
                // Check if the function is a constructor
                if f.sig.ident == "new" {
                    if constructor.is_some() {
                        let span = syn::spanned::Spanned::span(&f);
                        let msg = "Only one `new` constructor is allowed in a class.";
                        return Err(syn::Error::new(span, msg));
                    }
                    constructor = Some(f);
                    continue; // Skip adding to fns
                } else if f.sig.ident == "finalize" {
                    if has_finalizer {
                        let span = syn::spanned::Spanned::span(&f);
                        let msg = "Only one `finalize` method is allowed in a class.";
                        return Err(syn::Error::new(span, msg));
                    }
                    has_finalizer = true;
                    continue; // Skip adding to fns
                }
                fns.push(f)
            }
            _ => {
                let span = syn::spanned::Spanned::span(&item);
                let msg = "`neon::class` can only contain `const` and `fn` items.";
                return Err(syn::Error::new(span, msg));
            }
        }
    }

    Ok(ClassItems {
        consts,
        fns,
        constructor,
        has_finalizer,
    })
}

pub(crate) fn class(
    attr: proc_macro::TokenStream,
    item: proc_macro::TokenStream,
) -> proc_macro::TokenStream {
    // A bare class isn't exported by the macro, so it only takes the
    // TypeScript options. They're accepted whether or not the `typescript`
    // feature is on, so turning the feature off never breaks a build.
    let mut options = ClassOptions::default();
    let parser = syn::meta::parser(|meta| {
        if meta.path.is_ident("ts_skip") {
            options.ts_skip = true;
            Ok(())
        } else if meta.path.is_ident("ts_no_constructor") {
            Err(meta.error(
                "`ts_no_constructor` was removed; to keep JavaScript from constructing the class, \
                 move `new` out of the `#[neon::class]` block into a separate `impl` block; a class whose `#[neon::class]` block has no `new` can't be constructed from JavaScript, and is declared with a private constructor in TypeScript",
            ))
        } else if meta.path.is_ident("name") {
            Err(meta.error(
                "`#[neon::class]` doesn't export the class, so it has no name to set; \
                 use `#[neon::export(class(name = \"...\"))]` to export a renamed class",
            ))
        } else {
            Err(meta.error("unsupported `#[neon::class]` argument; expected `ts_skip`"))
        }
    });
    syn::parse_macro_input!(attr with parser);

    class_with_options(proc_macro::TokenStream::new(), item, options)
}

#[derive(Default)]
pub(crate) struct ClassOptions {
    pub custom_class_name: Option<String>,
    /// The module export binding, when the class is exported by
    /// `#[neon::export(class)]` (which may differ from the class name).
    pub export_name: Option<String>,
    pub ts_skip: bool,
}

pub(crate) fn class_with_options(
    _attr: proc_macro::TokenStream,
    item: proc_macro::TokenStream,
    options: ClassOptions,
) -> proc_macro::TokenStream {
    let ClassOptions {
        custom_class_name,
        export_name,
        ts_skip,
    } = options;
    let mut impl_block = syn::parse_macro_input!(item as syn::ItemImpl);

    // Parse the item as an implementation block
    let syn::ItemImpl { self_ty, items, .. } = impl_block.clone();

    let class_ident = match *self_ty {
        syn::Type::Path(syn::TypePath {
            path: syn::Path { segments, .. },
            ..
        }) => {
            let syn::PathSegment { ident, .. } = segments.last().unwrap();
            ident.clone()
        }
        _ => {
            panic!("class must be implemented for a type name");
        }
    };
    let class_name = match custom_class_name {
        // Already checked by `#[neon::export(class(...))]`, with its own span.
        Some(name) => name,
        // The class is named after the Rust type, which can still be a name
        // JavaScript rejects (a type named `eval`, or a raw identifier).
        None => {
            let name = class_ident.to_string();
            if let Some(error) = crate::name::js_class_name_error(&name) {
                return syn::Error::new(
                    class_ident.span(),
                    format!(
                        "{error}; rename the type, or export it under another class name with \
                         `#[neon::export(class(name = \"...\"))]`"
                    ),
                )
                .into_compile_error()
                .into();
            }
            name
        }
    };

    // Group the items into `const` and `fn` categories
    let ClassItems {
        consts,
        fns,
        constructor,
        has_finalizer,
    } = match group_class_items(items.clone()) {
        Ok(items) => items,
        Err(err) => {
            // If sorting fails, return the error as a compile error
            return err.to_compile_error().into();
        }
    };

    // Parse constructor metadata
    let ctor_meta = match &constructor {
        Some(ctor) => {
            let mut meta = meta::Meta::default();
            let mut found_neon_attr = false;
            for attr in &ctor.attrs {
                if let syn::Meta::List(syn::MetaList { path, tokens, .. }) = &attr.meta {
                    if path.is_ident("neon") {
                        if found_neon_attr {
                            return syn::Error::new_spanned(
                                attr,
                                "multiple #[neon(...)] attributes on constructor are not allowed",
                            )
                            .to_compile_error()
                            .into();
                        }
                        found_neon_attr = true;
                        let parser = meta::Parser(meta);
                        let tokens = tokens.clone();
                        match syn::parse::Parser::parse2(parser, tokens) {
                            Ok(parsed_meta) => meta = parsed_meta,
                            Err(err) => return err.to_compile_error().into(),
                        }
                    }
                }
            }

            // Validate that constructors don't use async/task attributes
            if !matches!(meta.kind, meta::Kind::Normal) {
                return syn::Error::new_spanned(
                    &ctor.sig,
                    "Constructors cannot use #[neon(async)] or #[neon(task)] attributes",
                )
                .to_compile_error()
                .into();
            }

            // Validate that constructors don't use 'this' attribute
            if meta.this {
                return syn::Error::new_spanned(
                    &ctor.sig,
                    "Constructors cannot use #[neon(this)] attribute",
                )
                .to_compile_error()
                .into();
            }

            // Hiding a constructor JavaScript can still call would make the
            // declarations stricter than the runtime.
            if meta.ts_skip {
                return syn::Error::new_spanned(
                    &ctor.sig.ident,
                    "`ts_skip` isn't supported on the constructor; to keep JavaScript from \
                     constructing the class, move `new` out of the `#[neon::class]` block into a separate `impl` block; a class whose `#[neon::class]` block has no `new` can't be constructed from JavaScript, and is declared with a private constructor in TypeScript",
                )
                .to_compile_error()
                .into();
            }

            Some(meta)
        }
        None => None,
    };

    let ctor_params = match &constructor {
        Some(ImplItemFn { sig, .. }) => {
            let mut params = Vec::new();
            for (i, arg) in sig.inputs.iter().enumerate() {
                match arg {
                    // A synthetic name, not the Rust one: a Rust identifier isn't
                    // always a JavaScript one (`r#type`).
                    syn::FnArg::Typed(_) => params.push(format!("$arg{i}")),
                    syn::FnArg::Receiver(_) => {
                        return syn::Error::new_spanned(
                            arg,
                            "Constructor methods cannot have a `self` receiver",
                        )
                        .to_compile_error()
                        .into();
                    }
                }
            }
            params
        }
        None => {
            vec![]
        }
    };

    let ctor_locals: Vec<Ident> = match &constructor {
        Some(ImplItemFn { sig, .. }) => sig
            .inputs
            .iter()
            .enumerate()
            .map(|(i, arg)| Ident::new(&format!("a{i}"), arg.span()))
            .collect::<Vec<_>>(),
        None => {
            vec![]
        }
    };

    let ctor_param_list = ctor_params.join(", ");
    let ctor_arg_list = format!(
        "{}{}",
        if ctor_params.is_empty() { "" } else { ", " },
        ctor_param_list
    );

    let mut method_names = String::new();
    let mut prototype_patches = String::new();
    let method_ids = fns.iter().map(|f| f.sig.ident.clone()).collect::<Vec<_>>();
    let mut method_metas = Vec::new();
    let mut method_js_names = std::collections::HashMap::new();

    for (method_index, f) in fns.iter().enumerate() {
        let fn_name = f.sig.ident.to_string();
        // A synthetic binding, not one derived from the Rust name (`r#type`
        // isn't a JavaScript identifier).
        let method_binding = format!("$method{method_index}");
        method_names.push_str(&format!(", {method_binding}"));
        // syn::parse_macro_input!(attr with parser);
        let mut parsed = meta::Meta::default();

        // Check if the function itself is async
        if f.sig.asyncness.is_some() {
            parsed.kind = meta::Kind::AsyncFn;
        }

        let mut found_neon_attr = false;
        for syn::Attribute { meta, .. } in &f.attrs {
            match meta {
                syn::Meta::List(syn::MetaList { path, tokens, .. }) if path.is_ident("neon") => {
                    if found_neon_attr {
                        return syn::Error::new_spanned(
                            meta,
                            "multiple #[neon(...)] attributes on class method are not allowed",
                        )
                        .to_compile_error()
                        .into();
                    }
                    found_neon_attr = true;
                    let parser = meta::Parser(parsed);
                    let tokens = tokens.clone().into();
                    parsed = syn::parse_macro_input!(tokens with parser);
                }
                _ => {}
            }
        }
        let js_name = match parsed.name.clone() {
            Some(name) => name.value(),
            None => {
                crate::name::to_camel_case(&syn::ext::IdentExt::unraw(&f.sig.ident).to_string())
            }
        };

        // A method name can be any string (it's quoted below), but a few would
        // silently break the class, and a repeated name would silently replace
        // the earlier method.
        let name_span = match &parsed.name {
            Some(name) => name.span(),
            None => f.sig.ident.span(),
        };
        if js_name == "constructor" || js_name == "__proto__" {
            return syn::Error::new(
                name_span,
                format!(
                    "`{js_name}` can't be used as a method name: it would replace the class's own `{js_name}`"
                ),
            )
            .to_compile_error()
            .into();
        }
        if let Some(previous) = method_js_names.insert(js_name.clone(), fn_name.clone()) {
            return syn::Error::new(
                name_span,
                format!(
                    "duplicate method name `{js_name}`: `{previous}` and `{fn_name}` would both be `{js_name}` in JavaScript"
                ),
            )
            .to_compile_error()
            .into();
        }

        prototype_patches.push_str(&format!(
            "\n  $prototype[{}] = {method_binding};",
            crate::name::js_string_literal(&js_name)
        ));
        method_metas.push(parsed);
    }

    // Process const items into static class properties
    let mut property_names = Vec::new();
    let mut property_assignments = Vec::new();
    let mut property_ids = Vec::new();
    let mut property_wrappers = Vec::new();
    let mut used_js_names = std::collections::HashSet::with_capacity(consts.len()); // Pre-allocate

    for (property_index, const_item) in consts.iter().enumerate() {
        let const_name = &const_item.ident;
        let property_id = quote::format_ident!(
            "__{}Property",
            const_name,
            span = proc_macro2::Span::call_site()
        );

        // Parse property attributes
        let mut property_meta = meta::PropertyMeta::default();
        let mut found_neon_attr = false;
        for attr in &const_item.attrs {
            if let syn::Meta::List(syn::MetaList { path, tokens, .. }) = &attr.meta {
                if path.is_ident("neon") {
                    if found_neon_attr {
                        return syn::Error::new_spanned(
                            attr,
                            "multiple #[neon(...)] attributes on const property are not allowed",
                        )
                        .to_compile_error()
                        .into();
                    }
                    found_neon_attr = true;
                    let parser = meta::PropertyParser;
                    let tokens = tokens.clone().into();
                    property_meta = syn::parse_macro_input!(tokens with parser);
                }
            }
        }

        // Determine JavaScript property name (use custom name or default)
        let js_property_name = match &property_meta.name {
            Some(name) => {
                let name_value = name.value();
                // Validate JavaScript identifier
                if !is_valid_js_identifier(&name_value) {
                    return syn::Error::new_spanned(
                        name,
                        format!("'{}' is not a valid JavaScript identifier", name_value),
                    )
                    .to_compile_error()
                    .into();
                }
                name_value
            }
            None => syn::ext::IdentExt::unraw(const_name).to_string(),
        };

        // A class's own `prototype` can't be redefined, so this would throw
        // when the module loads. A static `constructor` would shadow the
        // `constructor` every function inherits, and TypeScript can't declare
        // one (TS18006), so it's rejected like a method of that name.
        let reserved_reason = match js_property_name.as_str() {
            "prototype" => Some("the class's own `prototype` can't be redefined"),
            "constructor" => Some("it would replace the class's inherited `constructor`"),
            _ => None,
        };
        if let Some(reason) = reserved_reason {
            let message =
                format!("`{js_property_name}` can't be used as a static property name: {reason}");
            return match &property_meta.name {
                Some(name) => syn::Error::new_spanned(name, message),
                None => syn::Error::new_spanned(const_name, message),
            }
            .to_compile_error()
            .into();
        }

        // Check for name collisions
        if !used_js_names.insert(js_property_name.clone()) {
            return syn::Error::new_spanned(
                const_item,
                format!("duplicate property name '{}' - const property names must be unique in JavaScript", js_property_name)
            ).to_compile_error().into();
        }

        // Add to parameter list for JavaScript function
        // A synthetic binding for the getter, as for methods.
        let property_binding = format!("$property{property_index}");
        property_names.push(property_binding.clone());

        // Add property assignment in JavaScript (immutable const properties)
        property_assignments.push(format!(
            "\n  Object.defineProperty($external, {}, {{ value: {property_binding}(), enumerable: true }});",
            crate::name::js_string_literal(&js_property_name)
        ));

        // Create property getter function with JSON support
        let value_expr = if property_meta.json {
            quote::quote! {
                use neon::types::extract::{TryIntoJs, Json};
                let value = Json(#class_ident::#const_name);
                value.try_into_js(&mut cx).map(|v| v.upcast())
            }
        } else {
            quote::quote! {
                use neon::types::extract::TryIntoJs;
                let value = #class_ident::#const_name;
                value.try_into_js(&mut cx).map(|v| v.upcast())
            }
        };

        let property_wrapper = quote::quote! {
            neon::types::JsFunction::new(cx, |mut cx| -> neon::result::JsResult<neon::types::JsValue> {
                #value_expr
            })
        };

        property_ids.push(property_id);
        property_wrappers.push(property_wrapper);
    }

    let property_params = if property_names.is_empty() {
        String::new()
    } else {
        format!(", {}", property_names.join(", "))
    };

    let property_assignments = property_assignments.join("");

    // The class name is the only name that comes from the user. It's bound by
    // a class expression and a function expression, so it's in scope only
    // inside them, where the only other name referenced is the `wrap`
    // function's, which is chosen not to be the class name. Every other
    // binding is synthetic (`$method0`, `$arg0`, ...).
    let mut wrap = String::from("$wrap");
    while wrap == class_name {
        wrap.push('$');
    }

    let script = format!(
        r#"
(function makeClass({wrap}{method_names}{property_params}) {{
  // The class exposed directly to JavaScript.
  const $external = class {class_name} {{
    constructor({ctor_param_list}) {{
      {wrap}.call(this, this{ctor_arg_list});
    }}
  }};
  const $prototype = $external.prototype;{prototype_patches}

  // Static class properties{property_assignments}

  // The constructor Neon uses internally to construct instances from a
  // pre-existing Rust struct. Calling it directly doesn't create a valid
  // instance: Neon must wrap the resulting object with the Rust struct before
  // it's handed back to JavaScript.
  const $internal = function {class_name}() {{ }};
  $internal.prototype = $prototype;

  return {{
    external: $external,
    internal: $internal
  }};
}})
"#
    );

    // Generate method wrappers based on their metadata
    let method_wrappers: Vec<TokenStream> = fns
        .iter()
        .zip(&method_metas)
        .map(|(f, meta)| generate_method_wrapper(meta, &class_ident, &f.sig))
        .collect();

    // Generate constructor wrapper implementation
    let ctor_wrapper_impl = match (&constructor, &ctor_meta) {
        (Some(ctor), Some(meta)) => {
            match generate_constructor_wrapper(meta, &class_ident, &ctor.sig, &ctor_locals) {
                Ok(wrapper) => wrapper,
                Err(err) => return err.into_compile_error().into(),
            }
        }
        // With no `new` in the class block, JavaScript can't construct the
        // class: its constructor throws. Instances come from Rust, through the
        // internal constructor (see `TryIntoJs`), and Rust's own constructor,
        // if any, lives in a separate `impl` block.
        _ => {
            let message = format!("{class_name} cannot be constructed from JavaScript");
            quote::quote! {
                let result: neon::result::JsResult<neon::types::JsUndefined> =
                    neon::context::Context::throw_type_error(&mut cx, #message);
                result
            }
        }
    };

    let impl_class_internal: TokenStream = quote::quote! {
        impl neon::macro_internal::ClassInternal for #class_ident {
            fn local<'cx>(cx: &mut neon::context::Cx<'cx>) -> neon::result::NeonResult<neon::macro_internal::ClassMetadata<'cx>> {
                use neon::handle::{Handle, Root};
                use neon::macro_internal::{ClassMetadata, RootClassMetadata};
                use neon::thread::LocalKey;
                use neon::types::{JsFunction, JsObject};

                static CLASS_METADATA: LocalKey<RootClassMetadata> = LocalKey::new();

                CLASS_METADATA
                    .get_or_try_init(cx, |cx| Self::create(cx).map(|v| v.root(cx)))
                    .map(|v| v.to_inner(cx))
            }

            fn create<'cx>(cx: &mut neon::context::Cx<'cx>) -> neon::result::NeonResult<neon::macro_internal::ClassMetadata<'cx>> {
                use neon::handle::Handle;
                use neon::types::{JsFunction, JsObject};
                use neon::result::ResultExt;
                use neon::context::Context;
                use neon::object::Object;

                let wrap = JsFunction::new(cx, |mut cx| {
                    use neon::types::extract::TryFromJs;

                    #ctor_wrapper_impl
                });

                // Create method functions using the appropriate wrapper based on metadata
                #(let #method_ids = #method_wrappers;)*

                // Create property getter functions
                #(let #property_ids = #property_wrappers;)*

                const CLASS_MAKER_SCRIPT: &str = #script;
                let src = cx.string(CLASS_MAKER_SCRIPT);
                let factory: Handle<JsFunction> = neon::reflect::eval(cx, src)?
                    .downcast(cx)
                    .or_throw(cx)?;
                let pair: Handle<JsObject> = factory
                    .bind(cx)
                    .arg(wrap)?
                    #( .arg(#method_ids)? )*
                    #( .arg(#property_ids)? )*
                    .call()?;
                let external: Handle<JsFunction> = pair.prop(cx, "external").get()?;
                let internal: Handle<JsFunction> = pair.prop(cx, "internal").get()?;
                Ok(neon::macro_internal::new_class_metadata(external, internal))
            }
        }
    };

    // Generate the impl of `neon::object::Class` for the struct
    let impl_class: TokenStream = quote::quote! {
        impl neon::object::Class for #class_ident {
            fn name() -> String {
                stringify!(#class_ident).into()
            }

            fn constructor<'cx>(cx: &mut neon::context::Cx<'cx>) -> neon::result::JsResult<'cx, neon::types::JsFunction> {
                Ok(<Self as neon::macro_internal::ClassInternal>::local(cx)?.constructor())
            }
        }
    };

    let impl_finalize: TokenStream = if has_finalizer {
        quote::quote! {
            impl neon::types::Finalize for #class_ident {
                fn finalize<'a, C: neon::context::Context<'a>>(self, cx: &mut C) {
                    Self::finalize(self, cx)
                }
            }
        }
    } else {
        quote::quote! {
            impl neon::types::Finalize for #class_ident {
                fn finalize<'a, C: neon::context::Context<'a>>(self, _cx: &mut C) {}
            }
        }
    };

    let impl_sealed: TokenStream = quote::quote! {
        impl neon::macro_internal::Sealed for #class_ident {}
    };

    // This leverages the following hack: https://github.com/rust-lang/rust/issues/48214#issuecomment-2557829956
    // Adding an artificial `for<'a>` generalization circumvents the need for the unstable `trivial_bounds` feature.
    // This allows us to conditionally require `Clone` only for types that actually make use of `TryFromJs`.
    let impl_try_from_js: TokenStream = quote::quote! {
        impl<'cx> neon::types::extract::TryFromJs<'cx> for #class_ident where for<'a> Self: Clone {
            type Error = neon::macro_internal::WrapError;

            fn try_from_js(cx: &mut neon::context::Cx<'cx>, value: neon::handle::Handle<'cx, neon::types::JsValue>) -> neon::result::NeonResult<Result<Self, Self::Error>> {
                use neon::result::ResultExt;

                match neon::object::unwrap::<std::cell::RefCell<Self>, _>(cx, value) {
                    Ok(Ok(instance_cell)) => Ok(Ok(Self::clone(&*instance_cell.borrow()))),
                    Ok(Err(err)) => Ok(Err(err)),
                    Err(err) => Err(err),
                }
            }
        }
    };

    let impl_try_into_js: TokenStream = quote::quote! {
        impl<'cx> neon::types::extract::TryIntoJs<'cx> for #class_ident {
            type Value = neon::types::JsObject;

            fn try_into_js(self, cx: &mut neon::context::Cx<'cx>) -> neon::result::JsResult<'cx, Self::Value> {
                use neon::result::ResultExt;

                let object: neon::handle::Handle<neon::types::JsObject> =
                    neon::macro_internal::internal_constructor::<Self>(cx)?.bind(cx).construct()?;
                neon::macro_internal::object::wrap(cx, object, std::cell::RefCell::new(self))?.or_throw(cx)?;
                Ok(object)
            }
        }
    };

    let impl_try_from_js_ref: TokenStream = quote::quote! {
        impl<'cx> neon::types::extract::TryFromJsRef<'cx> for #class_ident {
            type Guard = std::cell::Ref<'cx, Self>;
            type Error = neon::macro_internal::WrapError;

            fn try_from_js_ref(
                cx: &mut neon::context::Cx<'cx>,
                value: neon::handle::Handle<'cx, neon::types::JsValue>
            ) -> neon::result::NeonResult<Result<Self::Guard, Self::Error>> {
                use neon::result::ResultExt;

                match neon::object::unwrap::<std::cell::RefCell<Self>, _>(cx, value) {
                    Ok(Ok(instance_cell)) => Ok(Ok(instance_cell.borrow())),
                    Ok(Err(err)) => Ok(Err(err)),
                    Err(err) => Err(err),
                }
            }
        }
    };

    let impl_try_from_js_ref_mut: TokenStream = quote::quote! {
        impl<'cx> neon::types::extract::TryFromJsRefMut<'cx> for #class_ident {
            type Guard = std::cell::RefMut<'cx, Self>;
            type Error = neon::macro_internal::WrapError;

            fn try_from_js_ref_mut(
                cx: &mut neon::context::Cx<'cx>,
                value: neon::handle::Handle<'cx, neon::types::JsValue>
            ) -> neon::result::NeonResult<Result<Self::Guard, Self::Error>> {
                use neon::result::ResultExt;

                match neon::object::unwrap::<std::cell::RefCell<Self>, _>(cx, value) {
                    Ok(Ok(instance_cell)) => Ok(Ok(instance_cell.borrow_mut())),
                    Ok(Err(err)) => Ok(Err(err)),
                    Err(err) => Err(err),
                }
            }
        }
    };

    // Remove #[neon(...)] attributes from methods, their parameters, and const
    // items in the impl block. (They've already been read from `fns`,
    // `constructor`, and `consts`, which are separate copies.)
    for item in &mut impl_block.items {
        match item {
            syn::ImplItem::Fn(f) => {
                f.attrs.retain(
                    |attr| !matches!(&attr.meta, syn::Meta::List(list) if list.path.is_ident("neon")),
                );
                for input in &mut f.sig.inputs {
                    if let syn::FnArg::Typed(pat_type) = input {
                        if let Err(err) = crate::name::validate_param_attrs(&pat_type.attrs) {
                            return err.into_compile_error().into();
                        }
                        pat_type.attrs.retain(|attr| !attr.path().is_ident("neon"));
                    }
                }
            }
            syn::ImplItem::Const(c) => {
                c.attrs.retain(
                    |attr| !matches!(&attr.meta, syn::Meta::List(list) if list.path.is_ident("neon")),
                );
            }
            _ => {}
        }
    }

    // --- TypeScript metadata generation ---
    // Only emit when the `typescript` feature is enabled (via
    // `neon/typescript` -> `neon-macros/typescript`). When off, no metadata
    // statics or TypeScript impls are emitted for the class, so there is zero
    // TypeScript-related cost. `cfg!` is resolved at neon-macros compile time;
    // Cargo unifies the feature across the build graph.
    let ts_metadata = if cfg!(feature = "typescript") {
        let metadata = generate_ts_class_metadata(
            &class_ident,
            &class_name,
            export_name.as_deref(),
            constructor.as_ref(),
            ctor_meta.as_ref(),
            &fns,
            &method_metas,
            &consts,
            ts_skip,
        );
        // Kept only if the `neon` being compiled against has the feature too.
        quote::quote!(neon::macro_internal::typescript_metadata! { #metadata })
    } else {
        proc_macro2::TokenStream::new()
    };

    quote::quote! {
        #impl_block
        #impl_class_internal
        #impl_class
        #impl_finalize
        #impl_sealed
        #impl_try_from_js
        #impl_try_into_js
        #impl_try_from_js_ref
        #impl_try_from_js_ref_mut
        #ts_metadata
    }
    .into()
}

#[allow(clippy::too_many_arguments)]
fn generate_ts_class_metadata(
    class_ident: &syn::Ident,
    class_name: &str,
    export_name: Option<&str>,
    constructor: Option<&ImplItemFn>,
    ctor_meta: Option<&meta::Meta>,
    methods: &[ImplItemFn],
    method_metas: &[meta::Meta],
    consts: &[syn::ImplItemConst],
    ts_skip_class_meta: bool,
) -> TokenStream {
    use crate::ts::{literal, unit_return, Position};

    let meta_name = quote::format_ident!(
        "__NEON_TS_CLASS_META__{}",
        class_ident,
        span = proc_macro2::Span::call_site()
    );

    // A parameter entry: a per-param `#[neon(ts_type = "...")]` override wins;
    // otherwise describe the boundary type (with `Self` resolved).
    let param_entry = |i: usize, pat_type: &syn::PatType, json: bool| -> TokenStream {
        let name_str = ts_param_name(&pat_type.pat, i);
        let (ts_type, ts_collect) = match crate::name::extract_param_ts_type(&pat_type.attrs) {
            Some(override_ty) => literal(&override_ty),
            None => member_type(&pat_type.ty, class_ident, json, Position::Param),
        };
        quote::quote!(
            neon::macro_internal::ParamMeta {
                name: #name_str,
                ts_type: #ts_type,
                ts_collect: #ts_collect,
            }
        )
    };

    // --- Constructor params ---
    let ctor_tokens = match (constructor, ctor_meta) {
        (Some(ctor), Some(ctor_meta)) => {
            let has_context = check_constructor_context(ctor_meta, &ctor.sig).unwrap_or(false);
            let skip = if has_context { 1 } else { 0 };

            let param_entries: Vec<TokenStream> = ctor
                .sig
                .inputs
                .iter()
                .skip(skip)
                .enumerate()
                .filter_map(|(i, arg)| match arg {
                    syn::FnArg::Typed(pat_type) => Some(param_entry(i, pat_type, ctor_meta.json)),
                    _ => None,
                })
                .collect();

            quote::quote!(Some(neon::macro_internal::ConstructorMeta {
                params: &[#(#param_entries),*],
            }))
        }
        _ => quote::quote!(None),
    };

    // --- Methods ---
    let method_entries: Vec<TokenStream> = methods
        .iter()
        .zip(method_metas.iter())
        .filter(|(_, meta)| !meta.ts_skip)
        .map(|(f, meta)| {
            let fn_name = &f.sig.ident;
            let js_name = match &meta.name {
                Some(name) => name.value(),
                None => crate::name::to_camel_case(&syn::ext::IdentExt::unraw(fn_name).to_string()),
            };

            // `ts_returns` is the declared return type exactly as written, so it
            // isn't wrapped in `Promise<…>` again for an async method.
            let is_async = meta.ts_returns.is_none()
                && matches!(
                    meta.kind,
                    meta::Kind::Task | meta::Kind::AsyncFn | meta::Kind::Async
                );

            // Skip &self, optional context/channel, optional this
            let has_context = match meta.kind {
                meta::Kind::Async | meta::Kind::Normal => {
                    check_context(meta, &f.sig).unwrap_or(false)
                }
                meta::Kind::AsyncFn | meta::Kind::Task => {
                    check_channel(meta, &f.sig).unwrap_or(false)
                }
            };
            let has_this = check_this(meta, &f.sig, has_context);
            let skip = 1 + (has_context as usize) + (has_this as usize);

            let param_entries: Vec<TokenStream> = f
                .sig
                .inputs
                .iter()
                .skip(skip)
                .enumerate()
                .filter_map(|(i, arg)| match arg {
                    // A reference argument borrows a class instance
                    // (`TryFromJsRef`), even in a `json` method; only value
                    // arguments are deserialized from JSON.
                    syn::FnArg::Typed(pat_type) => {
                        let json = meta.json
                            && matches!(ParamKind::from_type(&pat_type.ty), ParamKind::Value);
                        Some(param_entry(i, pat_type, json))
                    }
                    _ => None,
                })
                .collect();

            let (ret_type_tok, ret_collect_tok) =
                match (&meta.ts_returns, &f.sig.output) {
                    (Some(override_ty), _) => literal(override_ty),
                    (None, syn::ReturnType::Default) => unit_return(meta.json),
                    (None, syn::ReturnType::Type(_, ty)) => crate::ts::inferred_return(
                        member_type(ty, class_ident, meta.json, Position::Return),
                    ),
                };

            quote::quote!(
                neon::macro_internal::MethodMeta {
                    name: #js_name,
                    params: &[#(#param_entries),*],
                    ret_type: #ret_type_tok,
                    ret_collect: #ret_collect_tok,
                    is_async: #is_async,
                }
            )
        })
        .collect();

    // --- Static properties ---
    let property_entries: Vec<TokenStream> = consts
        .iter()
        .filter_map(|const_item| {
            let const_name = &const_item.ident;
            let const_ty = &const_item.ty;

            // Parse property meta to get the JS name and json flag
            let mut prop_meta = meta::PropertyMeta::default();
            for attr in &const_item.attrs {
                if let syn::Meta::List(syn::MetaList { path, tokens, .. }) = &attr.meta {
                    if path.is_ident("neon") {
                        let parser = meta::PropertyParser;
                        if let Ok(parsed) = syn::parse::Parser::parse2(parser, tokens.clone()) {
                            prop_meta = parsed;
                        }
                    }
                }
            }

            if prop_meta.ts_skip {
                return None;
            }

            let js_name = match &prop_meta.name {
                Some(name) => name.value(),
                None => syn::ext::IdentExt::unraw(const_name).to_string(),
            };

            // A static property's value is converted to JS like an exported
            // `const` (a JSON `Result` is data, not control flow).
            let resolved =
                replace_self_in_type(const_ty, class_ident).unwrap_or_else(|| const_ty.clone());
            let (ts_type_expr, ts_collect_expr) = crate::ts::value(&resolved, prop_meta.json);

            Some(quote::quote!(
                neon::macro_internal::PropertyMeta {
                    name: #js_name,
                    ts_type: #ts_type_expr,
                    ts_collect: #ts_collect_expr,
                }
            ))
        })
        .collect();

    // With no `new` in the class block, JavaScript's constructor throws, so it's
    // declared private, rather than omitted (which would mean a public one).
    let private_constructor = constructor.is_none();

    let export_name_tokens = match export_name {
        Some(name) => quote::quote!(Some(#name)),
        None => quote::quote!(None),
    };

    // The name the class is declared under in TypeScript (see
    // `ts_declaration_name`), used both in its declaration and wherever other
    // declarations refer to it.
    let decl_name = ts_declaration_name(class_name);

    // A `then` method makes instances thenables at runtime, whether or not the
    // method is declared, so this looks at every method, `ts_skip`ped or not.
    let thenable = methods.iter().zip(method_metas).any(|(f, meta)| {
        let js_name = match &meta.name {
            Some(name) => name.value(),
            None => {
                crate::name::to_camel_case(&syn::ext::IdentExt::unraw(&f.sig.ident).to_string())
            }
        };
        js_name == "then"
    });

    let class_meta_decl = if ts_skip_class_meta {
        quote::quote!()
    } else {
        quote::quote! {
            #[neon::macro_internal::linkme::distributed_slice(neon::macro_internal::TYPE_METADATA)]
            #[linkme(crate = neon::macro_internal::linkme)]
            static #meta_name: neon::macro_internal::ExportMeta =
                neon::macro_internal::ExportMeta::Class(neon::macro_internal::ClassMeta {
                    name: #class_name,
                    decl_name: #decl_name,
                    export_name: #export_name_tokens,
                    constructor: #ctor_tokens,
                    private_constructor: #private_constructor,
                    thenable: #thenable,
                    methods: &[#(#method_entries),*],
                    static_properties: &[#(#property_entries),*],
                });
        }
    };

    // A class instance crosses the boundary through the class's own bare
    // conversions, in both directions, and is declared by its class name. A
    // skipped class has no declaration for a reference to point to, so other
    // exports declare it `unknown` instead of naming a type that doesn't exist.
    let ts_class_type = if ts_skip_class_meta {
        "unknown"
    } else {
        &decl_name
    };

    quote::quote! {
        impl<__P> neon::macro_internal::TsFromJs<__P> for #class_ident {
            fn ts_from_js() -> std::borrow::Cow<'static, str> {
                std::borrow::Cow::Borrowed(#ts_class_type)
            }
        }

        impl<__P> neon::macro_internal::TsIntoJs<__P> for #class_ident {
            fn ts_into_js() -> std::borrow::Cow<'static, str> {
                std::borrow::Cow::Borrowed(#ts_class_type)
            }
        }

        #class_meta_decl
    }
}

/// Names that a JavaScript class can have but a TypeScript class declaration
/// can't use as-is: TypeScript's predefined type names (`class number` is an
/// error), and the global types Neon's declarations refer to (a class named
/// `Date` would silently turn every `Date` parameter into that class).
const TS_RESERVED_CLASS_NAMES: &[&str] = &[
    // Predefined types (`declare class number` is TS2414; `undefined` is
    // accepted but would shadow the `undefined` type).
    "any",
    "bigint",
    "boolean",
    "never",
    "number",
    "object",
    "string",
    "symbol",
    "undefined",
    "unknown",
    // Global types that Neon's declarations use.
    "Array",
    "ArrayBuffer",
    "ArrayBufferView",
    "BigInt64Array",
    "BigUint64Array",
    "Buffer",
    "Date",
    "Error",
    "Float32Array",
    "Float64Array",
    "Function",
    "Int16Array",
    "Int32Array",
    "Int8Array",
    "Promise",
    "Record",
    "Uint16Array",
    "Uint32Array",
    "Uint8Array",
    "Uint8ClampedArray",
];

/// The name a class is declared under in TypeScript: its class name, or for a
/// reserved one, an internal name (`__neon_class_Date`) that the generator
/// re-exports under the real binding.
fn ts_declaration_name(class_name: &str) -> String {
    if TS_RESERVED_CLASS_NAMES.contains(&class_name) {
        format!("__neon_class_{class_name}")
    } else {
        class_name.to_string()
    }
}

/// Describe a class member's argument or return type, after replacing `Self`
/// with the class name so it can be used in a static metadata entry.
fn member_type(
    ty: &syn::Type,
    class_ident: &syn::Ident,
    json: bool,
    position: crate::ts::Position,
) -> crate::ts::TsTokens {
    let resolved = replace_self_in_type(ty, class_ident).unwrap_or_else(|| ty.clone());
    crate::ts::boundary(&resolved, json, position)
}

/// Extract the parameter name from a pattern for TypeScript metadata.
fn ts_param_name(pat: &syn::Pat, index: usize) -> String {
    match pat {
        syn::Pat::Ident(ident) => crate::name::to_camel_case(&ident.ident.to_string()),
        syn::Pat::TupleStruct(ts) => {
            if let Some(inner) = ts.elems.first() {
                ts_param_name(inner, index)
            } else {
                format!("arg{index}")
            }
        }
        _ => format!("arg{index}"),
    }
}
