//! Proc-macro of machine descriptions (specs/architecture/machine-description.md "Describe"): `#[derive(Composite)]` on
//! a struct with named fields, whose fields are its parts (components or `#[model]` descriptions), generates
//! `impl sim_machine::Component` and the typed registration of its fields: the build visits the fields in
//! declaration order, each under its field name (`soc.usart1`) and with its own type, so slot order follows the field
//! order and each description's model gets its own instance type. Used through the re-export
//! `sim_machine::Composite`.
#![forbid(unsafe_code)]

use proc_macro::TokenStream;
use proc_macro2::TokenStream as TokenStream2;
use quote::quote;
use syn::{Data, DeriveInput, Error, Fields, Generics, parse_quote};

/// A composite: a struct whose named fields are its parts (each a `sim_machine::Component` or a `#[model]`
/// description).
#[proc_macro_derive(Composite)]
pub fn derive_composite(item: TokenStream) -> TokenStream {
    composite(item.into()).into()
}

/// The `Component` impl and the registration of the composite `item`, or the compile error.
fn composite(item: TokenStream2) -> TokenStream2 {
    expand(item).unwrap_or_else(Error::into_compile_error)
}

fn expand(item: TokenStream2) -> syn::Result<TokenStream2> {
    let input: DeriveInput = syn::parse2(item)?;
    let fields = match &input.data {
        Data::Struct(data) => match &data.fields {
            Fields::Named(named) => &named.named,
            _ => return Err(not_a_struct(&input)),
        },
        _ => return Err(not_a_struct(&input)),
    };
    let visits = fields.iter().map(|field| {
        let ident = &field.ident;
        let name = ident.as_ref().map(ToString::to_string);
        quote! { at.field(#name, &self.#ident); }
    });
    let ident = &input.ident;
    let generics = registered(&input.generics);
    let (impl_generics, ty_generics, where_clause) = generics.split_for_impl();
    Ok(quote! {
        impl #impl_generics ::sim_machine::__private::Register for #ident #ty_generics #where_clause {
            fn register(&self, at: &mut ::sim_machine::__private::Flatten) {
                #(#visits)*
            }
        }

        impl #impl_generics ::sim_machine::Component for #ident #ty_generics #where_clause {}
    })
}

/// `generics` with every type parameter bound by the registration, so a field of a parameter's type registers
/// whether it is a component or a description.
fn registered(generics: &Generics) -> Generics {
    let mut generics = generics.clone();
    for param in generics.type_params_mut() {
        param
            .bounds
            .push(parse_quote!(::sim_machine::__private::Register));
    }
    generics
}

fn not_a_struct(input: &DeriveInput) -> Error {
    Error::new(
        input.ident.span(),
        "a composite is a struct with named fields",
    )
}

#[cfg(test)]
mod tests;
