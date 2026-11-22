//! `#[derive(ResetKind)]` (model.md "Reset"): the reset kinds of a model, a fieldless enum of one to 64
//! variants (one kind, such as `System`, so that `#[survives(System)]` names it; a model without
//! the enum calls `self.reset()`). The derive implements `sim_periph::model::ResetKind`
//! and the traits a kind needs (`Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug`).

use proc_macro2::TokenStream;
use quote::quote;
use syn::{Data, DeriveInput, Error, Fields};

/// The most kinds a model has: the framework requests a reset by one bit per kind (`sim_periph::model::ResetRequest`).
const MAX_KINDS: usize = 64;

/// `#[derive(ResetKind)]`; errors become `compile_error!`.
pub(crate) fn derive(item: TokenStream) -> TokenStream {
    expand(item).unwrap_or_else(Error::into_compile_error)
}

fn expand(item: TokenStream) -> syn::Result<TokenStream> {
    let input: DeriveInput = syn::parse2(item)?;
    let Data::Enum(e) = &input.data else {
        return Err(Error::new_spanned(
            &input.ident,
            "#[derive(ResetKind)] is for a fieldless enum",
        ));
    };
    if let Some(v) = e
        .variants
        .iter()
        .find(|v| !matches!(v.fields, Fields::Unit))
    {
        return Err(Error::new_spanned(v, "a reset kind has no fields"));
    }
    if e.variants.is_empty() {
        return Err(Error::new_spanned(
            &input.ident,
            "#[derive(ResetKind)] lists one or more kinds",
        ));
    }
    if e.variants.len() > MAX_KINDS {
        return Err(Error::new_spanned(
            &input.ident,
            "#[derive(ResetKind)] lists at most 64 kinds",
        ));
    }
    let name = &input.ident;
    let variants: Vec<_> = e.variants.iter().map(|v| &v.ident).collect();
    let index = 0..variants.len();
    let order = order(name, &quote!(::sim_periph::model::ResetKind::index));
    Ok(quote! {
        #order
        #[automatically_derived]
        impl ::sim_periph::model::ResetKind for #name {
            const ALL: &'static [Self] = &[#(Self::#variants),*];

            fn index(self) -> usize {
                match self { #(Self::#variants => #index,)* }
            }
        }
        #[automatically_derived]
        impl ::core::fmt::Debug for #name {
            fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                f.write_str(match self { #(Self::#variants => ::core::stringify!(#variants),)* })
            }
        }
    })
}

/// `Clone`, `Copy`, and the comparisons of the fieldless enum `name`, by its index (the function `index`).
pub(super) fn order(name: &syn::Ident, index: &TokenStream) -> TokenStream {
    quote! {
        #[automatically_derived]
        impl ::core::clone::Clone for #name {
            fn clone(&self) -> Self {
                *self
            }
        }
        #[automatically_derived]
        impl ::core::marker::Copy for #name {}
        #[automatically_derived]
        impl ::core::cmp::PartialEq for #name {
            fn eq(&self, other: &Self) -> bool {
                #index(*self) == #index(*other)
            }
        }
        #[automatically_derived]
        impl ::core::cmp::Eq for #name {}
        #[automatically_derived]
        impl ::core::cmp::PartialOrd for #name {
            fn partial_cmp(&self, other: &Self) -> ::core::option::Option<::core::cmp::Ordering> {
                ::core::option::Option::Some(::core::cmp::Ord::cmp(self, other))
            }
        }
        #[automatically_derived]
        impl ::core::cmp::Ord for #name {
            fn cmp(&self, other: &Self) -> ::core::cmp::Ordering {
                let index = #index;
                ::core::cmp::Ord::cmp(&index(*self), &index(*other))
            }
        }
    }
}
