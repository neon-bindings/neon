// Convert identifiers to camel case with the following rules:
// * All leading and trailing underscores are preserved
// * All other underscores are removed
// * Characters immediately following a non-leading underscore are uppercased
// * Bail (no conversion) if an unexpected condition is encountered:
//   - Uppercase character
//   - More than one adjacent interior underscore
pub(crate) fn to_camel_case(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut it = name.chars();
    let mut next = it.next();
    let mut count = 0usize;

    // Keep leading underscores
    while matches!(next, Some('_')) {
        out.push('_');
        next = it.next();
    }

    // Convert to camel case
    while let Some(c) = next {
        match c {
            // Keep a count for maintaining trailing underscores
            '_' => count += 1,

            // Bail if there is an unexpected uppercase character or extra underscore
            _ if c.is_uppercase() || count >= 2 => {
                return name.to_string();
            }

            // Don't uppercase the middle of a word
            _ if count == 0 => {
                out.push(c);
                count = 0;
            }

            // Uppercase characters following an underscore
            _ => {
                out.extend(c.to_uppercase());
                count = 0;
            }
        }

        next = it.next();
    }

    // We don't know underscores are a suffix until iteration has completed;
    // add them back.
    for _ in 0..count {
        out.push('_');
    }

    out
}

/// Extract `#[neon(ts_type = "...")]` from attributes (e.g. on a function parameter).
///
/// Used by the export/class macros to let a caller override a single parameter's
/// TypeScript type. For example, given
///
/// ```ignore
/// #[neon::export]
/// fn f(#[neon(ts_type = "ReadonlyArray<number>")] xs: Vec<f64>) -> f64 { ... }
/// ```
///
/// this returns `Some("ReadonlyArray<number>")` for the `xs` parameter.
pub(crate) fn extract_param_ts_type(attrs: &[syn::Attribute]) -> Option<String> {
    let mut result = None;
    for attr in attrs {
        if !attr.path().is_ident("neon") {
            continue;
        }
        let _ = attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("ts_type") {
                if let Ok(value) = meta.value().and_then(|v| v.parse::<syn::LitStr>()) {
                    result = Some(value.value());
                }
            }
            Ok(())
        });
    }
    result
}

/// Check a parameter's `#[neon(...)]` attributes, which are stripped from the
/// emitted signature. Only `ts_type = "..."` is supported; anything else (e.g. a
/// misspelling) is an error rather than a silent no-op.
pub(crate) fn validate_param_attrs(attrs: &[syn::Attribute]) -> syn::Result<()> {
    for attr in attrs.iter().filter(|attr| attr.path().is_ident("neon")) {
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("ts_type") {
                meta.value()?.parse::<syn::LitStr>()?;
                return Ok(());
            }
            Err(meta.error("unsupported parameter property; expected `ts_type = \"...\"`"))
        })?;
    }
    Ok(())
}

/// Whether `name` can be used as a JavaScript binding name: an identifier
/// that isn't a reserved word.
pub(crate) fn is_valid_js_identifier(name: &str) -> bool {
    // ECMAScript identifiers follow Unicode's identifier rules (UAX #31) plus
    // `$`, `_`, and the zero-width (non-)joiner. Rust's `char::is_alphanumeric`
    // is broader: it accepts characters like `²` that JavaScript rejects.
    let mut chars = name.chars();
    let valid_chars = chars
        .next()
        .is_some_and(|c| c == '$' || c == '_' || unicode_ident::is_xid_start(c))
        && chars.all(|c| {
            c == '$' || c == '\u{200C}' || c == '\u{200D}' || unicode_ident::is_xid_continue(c)
        });
    if !valid_chars {
        return false;
    }

    // Check against JavaScript reserved words
    !matches!(
        name,
        "await"
            | "break"
            | "case"
            | "catch"
            | "class"
            | "const"
            | "continue"
            | "debugger"
            | "default"
            | "delete"
            | "do"
            | "else"
            | "enum"
            | "export"
            | "extends"
            | "false"
            | "finally"
            | "for"
            | "function"
            | "if"
            | "import"
            | "in"
            | "instanceof"
            | "new"
            | "null"
            | "return"
            | "super"
            | "switch"
            | "this"
            | "throw"
            | "true"
            | "try"
            | "typeof"
            | "var"
            | "void"
            | "while"
            | "with"
            | "yield"
            | "let"
            | "static"
            | "implements"
            | "interface"
            | "package"
            | "private"
            | "protected"
            | "public"
    )
}

/// Why `name` can't name a class in the generated JavaScript, if it can't. A
/// class name is a binding in a class declaration, which is strict-mode code,
/// so beyond being an identifier it can't be `eval` or `arguments`.
pub(crate) fn js_class_name_error(name: &str) -> Option<String> {
    if matches!(name, "eval" | "arguments") {
        Some(format!(
            "class name `{name}` isn't allowed: classes are strict-mode code, where `eval` \
             and `arguments` can't be bindings"
        ))
    } else if !is_valid_js_identifier(name) {
        Some(format!(
            "class name `{name}` is not a valid JavaScript identifier"
        ))
    } else {
        None
    }
}

/// Why `name` can't be a module export name, if it can't. Exports are set as
/// properties of the module's exports object, and setting `__proto__` replaces
/// that object's prototype instead of adding a property, so the export would
/// never appear.
pub(crate) fn export_name_error(name: &str) -> Option<String> {
    (name == "__proto__").then(|| {
        "`__proto__` can't be used as an export name: setting it on the module's \
         exports replaces their prototype instead of adding an export"
            .to_string()
    })
}

/// `s` as a JavaScript string literal, for splicing into generated JS source.
pub(crate) fn js_string_literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            // Control characters, and the two line terminators JS doesn't
            // allow raw in a string literal before ES2019.
            c if c.is_control() || c == '\u{2028}' || c == '\u{2029}' => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Check if a type contains features that prevent it from being used in a
/// static metadata entry (`impl Trait` or `Self`). (Unsized types like `[T]`
/// are fine: the probes accept `?Sized` type parameters.)
/// Non-`'static` lifetimes are rewritten by `substitute_lifetimes_with_static`,
/// not flagged here.
pub(crate) fn type_needs_fallback(ty: &syn::Type) -> bool {
    use syn::visit::Visit;

    struct Checker {
        needs_fallback: bool,
    }

    impl<'ast> Visit<'ast> for Checker {
        fn visit_type_impl_trait(&mut self, _: &'ast syn::TypeImplTrait) {
            self.needs_fallback = true;
        }

        fn visit_path_segment(&mut self, seg: &'ast syn::PathSegment) {
            if seg.ident == "Self" {
                self.needs_fallback = true;
            }
            syn::visit::visit_path_segment(self, seg);
        }
    }

    let mut checker = Checker {
        needs_fallback: false,
    };
    checker.visit_type(ty);
    checker.needs_fallback
}

/// Rewrite all non-`'static` lifetimes in a type to `'static`, so the type can
/// be used as a type parameter in a `static fn` metadata closure. Returns a
/// new owned `Type`.
///
/// Lifetimes that are bound inside the type are left alone:
///
/// - those introduced by a higher-ranked binder (`for<'a> fn(&'a str)`,
///   `dyn for<'a> Fn(&'a str)`), along with their uses (`for<'static>` isn't
///   valid Rust);
/// - elided lifetimes (and `'_`) in a function pointer or `Fn(...)` signature,
///   which are implicitly higher-ranked: `fn(&str)` is
///   `for<'a> fn(&'a str)`, a different type from `fn(&'static str)`.
pub(crate) fn substitute_lifetimes_with_static(ty: &syn::Type) -> syn::Type {
    use syn::visit_mut::VisitMut;

    #[derive(Default)]
    struct Rewriter {
        /// Lifetimes bound by the enclosing `for<...>` binders.
        bound: Vec<syn::Ident>,
        /// How many function signatures (`fn(...)` or `Fn(...)`) enclose the
        /// current position, where elided lifetimes are higher-ranked.
        in_signature: usize,
    }

    impl Rewriter {
        /// Visit the contents of a binder's scope with its lifetimes bound.
        fn with_binder(
            &mut self,
            binder: Option<&syn::BoundLifetimes>,
            visit: impl FnOnce(&mut Self),
        ) {
            let depth = self.bound.len();
            if let Some(binder) = binder {
                self.bound
                    .extend(binder.lifetimes.iter().filter_map(|param| match param {
                        syn::GenericParam::Lifetime(param) => Some(param.lifetime.ident.clone()),
                        _ => None,
                    }));
            }
            visit(self);
            self.bound.truncate(depth);
        }
    }

    impl VisitMut for Rewriter {
        fn visit_lifetime_mut(&mut self, lt: &mut syn::Lifetime) {
            let elided_in_signature = self.in_signature > 0 && lt.ident == "_";
            if !self.bound.contains(&lt.ident) && !elided_in_signature {
                lt.ident = syn::Ident::new("static", lt.ident.span());
            }
        }

        fn visit_type_reference_mut(&mut self, r: &mut syn::TypeReference) {
            if r.lifetime.is_none() && self.in_signature == 0 {
                r.lifetime = Some(syn::Lifetime::new(
                    "'static",
                    proc_macro2::Span::call_site(),
                ));
            }
            syn::visit_mut::visit_type_reference_mut(self, r);
        }

        // `for<'a> fn(&'a str)`: the binder itself isn't visited (its
        // declarations stay as written); its scope is visited with `'a` bound.
        fn visit_type_bare_fn_mut(&mut self, f: &mut syn::TypeBareFn) {
            let binder = f.lifetimes.clone();
            self.with_binder(binder.as_ref(), |this| {
                this.in_signature += 1;
                for input in &mut f.inputs {
                    this.visit_bare_fn_arg_mut(input);
                }
                this.visit_return_type_mut(&mut f.output);
                this.in_signature -= 1;
            });
        }

        // `Fn(&str) -> u32` (in `dyn Fn(...)` or `Box<dyn FnMut(...)>`): the
        // parenthesized sugar is a signature, so its elided lifetimes are
        // higher-ranked too.
        fn visit_parenthesized_generic_arguments_mut(
            &mut self,
            args: &mut syn::ParenthesizedGenericArguments,
        ) {
            self.in_signature += 1;
            syn::visit_mut::visit_parenthesized_generic_arguments_mut(self, args);
            self.in_signature -= 1;
        }

        // `dyn for<'a> Fn(&'a str)` and `impl for<'a> Trait<'a>`.
        fn visit_trait_bound_mut(&mut self, b: &mut syn::TraitBound) {
            let binder = b.lifetimes.clone();
            self.with_binder(binder.as_ref(), |this| this.visit_path_mut(&mut b.path));
        }
    }

    let mut out = ty.clone();
    Rewriter::default().visit_type_mut(&mut out);
    out
}

/// Replace `Self` with the concrete class name in a type, so it can be used
/// in a static context. Returns `None` if no replacement was needed.
pub(crate) fn replace_self_in_type(ty: &syn::Type, class_ident: &syn::Ident) -> Option<syn::Type> {
    use syn::visit_mut::VisitMut;

    struct Replacer<'a> {
        class_ident: &'a syn::Ident,
        replaced: bool,
    }

    impl<'a> VisitMut for Replacer<'a> {
        fn visit_path_segment_mut(&mut self, seg: &mut syn::PathSegment) {
            if seg.ident == "Self" {
                seg.ident = self.class_ident.clone();
                self.replaced = true;
            }
            syn::visit_mut::visit_path_segment_mut(self, seg);
        }
    }

    let mut ty = ty.clone();
    let mut replacer = Replacer {
        class_ident,
        replaced: false,
    };
    replacer.visit_type_mut(&mut ty);

    if replacer.replaced {
        Some(ty)
    } else {
        None
    }
}

#[cfg(test)]
mod test {
    #[test]
    fn to_camel_case() {
        use super::to_camel_case;

        assert_eq!(to_camel_case(""), "");
        assert_eq!(to_camel_case("one"), "one");
        assert_eq!(to_camel_case("two_words"), "twoWords");
        assert_eq!(to_camel_case("three_word_name"), "threeWordName");
        assert_eq!(to_camel_case("extra__underscore"), "extra__underscore");
        assert_eq!(to_camel_case("PreserveCase"), "PreserveCase");
        assert_eq!(to_camel_case("PreServe_case"), "PreServe_case");
        assert_eq!(to_camel_case("_preserve_leading"), "_preserveLeading");
        assert_eq!(to_camel_case("__preserve_leading"), "__preserveLeading");
        assert_eq!(to_camel_case("preserve_trailing_"), "preserveTrailing_");
        assert_eq!(to_camel_case("preserve_trailing__"), "preserveTrailing__");
        assert_eq!(to_camel_case("_preserve_both_"), "_preserveBoth_");
        assert_eq!(to_camel_case("__preserve_both__"), "__preserveBoth__");
        assert_eq!(to_camel_case("_"), "_");
        assert_eq!(to_camel_case("__"), "__");
        assert_eq!(to_camel_case("___"), "___");
    }

    #[test]
    fn js_identifiers() {
        use super::is_valid_js_identifier as valid;

        assert!(valid("Point"));
        assert!(valid("_private$1"));
        assert!(valid("Café"));
        assert!(
            !valid("Foo²"),
            "superscript digits aren't identifier characters"
        );
        assert!(!valid("1st"));
        assert!(!valid("two words"));
        assert!(!valid("delete"), "reserved words can't be bindings");
    }

    #[test]
    fn substitute_lifetimes_with_static() {
        fn rewrite(ty: syn::Type) -> String {
            let out = super::substitute_lifetimes_with_static(&ty);
            quote::quote!(#out).to_string().replace(' ', "")
        }

        // Free lifetimes, explicit or elided, become `'static`.
        assert_eq!(rewrite(syn::parse_quote!(&'a str)), "&'staticstr");
        assert_eq!(rewrite(syn::parse_quote!(&str)), "&'staticstr");
        assert_eq!(rewrite(syn::parse_quote!(Foo<'a, T>)), "Foo<'static,T>");

        // Lifetimes bound by a `for<...>` binder are left alone, in both
        // function pointers and trait bounds.
        assert_eq!(
            rewrite(syn::parse_quote!(for<'a> fn(&'a str) -> &'a str)),
            "for<'a>fn(&'astr)->&'astr"
        );
        assert_eq!(
            rewrite(syn::parse_quote!(
                Box<dyn for<'a> Fn(&'a str) -> u32 + Send>
            )),
            "Box<dynfor<'a>Fn(&'astr)->u32+Send>"
        );

        // Elided lifetimes in a signature are higher-ranked, so they stay.
        assert_eq!(
            rewrite(syn::parse_quote!(fn(&str) -> &str)),
            "fn(&str)->&str"
        );
        assert_eq!(rewrite(syn::parse_quote!(fn(&'_ str))), "fn(&'_str)");
        assert_eq!(
            rewrite(syn::parse_quote!(Box<dyn Fn(&str) -> u32>)),
            "Box<dynFn(&str)->u32>"
        );
        // A named lifetime in a signature is still free.
        assert_eq!(rewrite(syn::parse_quote!(fn(&'b str))), "fn(&'staticstr)");
        // Outside any signature, an elided reference is rewritten as before.
        assert_eq!(
            rewrite(syn::parse_quote!((&str, fn(&str)))),
            "(&'staticstr,fn(&str))"
        );

        // Only the bound lifetimes: a free one in the same type is rewritten.
        assert_eq!(
            rewrite(syn::parse_quote!(&'b (dyn for<'a> Fn(&'a str) -> &'b u8))),
            "&'static(dynfor<'a>Fn(&'astr)->&'staticu8)"
        );
    }
}
