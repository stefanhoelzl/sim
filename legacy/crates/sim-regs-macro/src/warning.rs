//! `#[derive(ModelWarning)]`: `impl From<E> for sim_periph::Warning` for a model's fieldless warning enum, with the
//! enum's name as the model and the variant's name as the warning's name.
//!
//! A struct, a union, and an enum with a variant that has fields are refused: a model warning names its case only.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{Data, DeriveInput, Error, Fields, LitStr};

/// `#[derive(ModelWarning)]`; errors become `compile_error!`.
pub(crate) fn derive(item: TokenStream) -> TokenStream {
    expand(item).unwrap_or_else(Error::into_compile_error)
}

fn expand(item: TokenStream) -> syn::Result<TokenStream> {
    let input: DeriveInput = syn::parse2(item)?;
    let e = match &input.data {
        Data::Enum(e) => e,
        Data::Struct(s) => return Err(not_an_enum(&s.struct_token)),
        Data::Union(u) => return Err(not_an_enum(&u.union_token)),
    };
    let name = &input.ident;
    let model = LitStr::new(&name.to_string(), name.span());
    let arms = e
        .variants
        .iter()
        .map(|v| {
            if matches!(v.fields, Fields::Unit) {
                let variant = &v.ident;
                let text = LitStr::new(&variant.to_string(), variant.span());
                Ok(quote!(#name::#variant => ::sim_periph::Warning::Model { model: #model, name: #text },))
            } else {
                Err(Error::new_spanned(
                    &v.fields,
                    "#[derive(ModelWarning)]: a model warning names its case only; this variant has fields",
                ))
            }
        })
        .collect::<syn::Result<Vec<_>>>()?;
    Ok(quote! {
        impl ::core::convert::From<#name> for ::sim_periph::Warning {
            fn from(warning: #name) -> Self {
                match warning { #(#arms)* }
            }
        }
    })
}

fn not_an_enum(token: &impl quote::ToTokens) -> Error {
    Error::new_spanned(
        token,
        "#[derive(ModelWarning)] is for fieldless enums: a model warning names its case only",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(item: &str) -> String {
        derive(item.parse().unwrap())
            .to_string()
            .split_whitespace()
            .collect()
    }

    #[test]
    fn an_enum_converts_with_its_name_and_the_variants_names() {
        let out = run("enum UsartWarning { BrrWhileEnabled, TdrWhileFull = 3 }");
        assert!(
            out.contains("impl::core::convert::From<UsartWarning>for::sim_periph::Warning"),
            "{out}"
        );
        assert!(
            out.contains(
                "matchwarning{\
                 UsartWarning::BrrWhileEnabled=>::sim_periph::Warning::Model{\
                 model:\"UsartWarning\",name:\"BrrWhileEnabled\"},\
                 UsartWarning::TdrWhileFull=>::sim_periph::Warning::Model{\
                 model:\"UsartWarning\",name:\"TdrWhileFull\"},}"
            ),
            "{out}"
        );
    }

    #[test]
    fn an_enum_without_variants_matches_nothing() {
        let out = run("enum Silent {}");
        assert!(
            out.contains("fnfrom(warning:Silent)->Self{matchwarning{}}"),
            "{out}"
        );
    }

    #[test]
    fn a_variant_with_fields_is_refused() {
        for item in ["enum W { A, B(u8) }", "enum W { A { n: u8 } }"] {
            let out = run(item);
            assert!(out.contains("compile_error"), "{out}");
            assert!(out.contains("thisvarianthasfields"), "{out}");
        }
    }

    #[test]
    fn a_struct_and_a_union_are_refused() {
        for item in ["struct W;", "union W { a: u32 }"] {
            let out = run(item);
            assert!(out.contains("compile_error"), "{out}");
            assert!(out.contains("isforfieldlessenums"), "{out}");
        }
    }

    #[test]
    fn a_malformed_item_is_an_error() {
        assert!(run("fn f() {}").contains("compile_error"));
    }
}
