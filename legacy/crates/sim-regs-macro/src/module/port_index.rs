//! `#[derive(PortIndex)]` (ports.md "Port arrays"): named ports, a fieldless enum whose variants are the ports of an
//! `Each<I, T>` group in declaration order and whose variant names are the names on the port handles. The derive
//! implements `sim_periph::model::PortIndex` and the traits an index needs (`Clone, Copy, PartialEq, Eq, PartialOrd,
//! Ord, Debug`).

use proc_macro2::TokenStream;
use quote::quote;
use syn::{Data, DeriveInput, Error, Fields};

use super::reset_kind::order;

/// `#[derive(PortIndex)]`; errors become `compile_error!`.
pub(crate) fn derive(item: TokenStream) -> TokenStream {
    expand(item).unwrap_or_else(Error::into_compile_error)
}

/// The variants of the named ports `input`; an error for anything but a fieldless enum with one or more variants.
fn ports(input: &DeriveInput) -> syn::Result<Vec<&syn::Ident>> {
    let Data::Enum(e) = &input.data else {
        return Err(Error::new_spanned(
            &input.ident,
            "#[derive(PortIndex)] is for a fieldless enum",
        ));
    };
    if let Some(v) = e
        .variants
        .iter()
        .find(|v| !matches!(v.fields, Fields::Unit))
    {
        return Err(Error::new_spanned(v, "a named port has no fields"));
    }
    if e.variants.is_empty() {
        return Err(Error::new_spanned(
            &input.ident,
            "#[derive(PortIndex)] lists one or more ports",
        ));
    }
    Ok(e.variants.iter().map(|v| &v.ident).collect())
}

fn expand(item: TokenStream) -> syn::Result<TokenStream> {
    let input: DeriveInput = syn::parse2(item)?;
    let variants = ports(&input)?;
    let name = &input.ident;
    let (index, count) = (0..variants.len(), variants.len());
    let key = key(&variants);
    let order = order(name, &quote!(::sim_periph::model::PortIndex::index));
    Ok(quote! {
        #order
        #[automatically_derived]
        impl ::sim_periph::model::PortIndex for #name {
            const COUNT: usize = #count;
            #key

            fn index(self) -> usize {
                match self { #(Self::#variants => #index,)* }
            }

            fn from_index(index: usize) -> ::core::option::Option<Self> {
                const ALL: [#name; #count] = [#(#name::#variants),*];
                ALL.get(index).copied()
            }
        }
        #[automatically_derived]
        impl ::core::fmt::Debug for #name {
            fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                f.write_str(::sim_periph::model::PortIndex::name(*self))
            }
        }
    })
}

/// What the port handles of the named ports `variants` use: the key, the variant, whose index is its position, and
/// the name.
fn key(variants: &[&syn::Ident]) -> TokenStream {
    let names = variants.iter().map(ToString::to_string);
    let keys = (0usize..)
        .zip(variants)
        .map(|(i, _)| proc_macro2::Literal::usize_unsuffixed(i));
    quote! {
        type Key = Self;

        fn key_index(key: Self) -> usize {
            match key { #(Self::#variants => #keys,)* }
        }

        fn name(self) -> &'static str {
            match self { #(Self::#variants => #names,)* }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fieldless_enum_gets_its_index_and_names() {
        let out = derive("enum Event { Update, Cc1 }".parse().unwrap()).to_string();
        let out: String = out.split_whitespace().collect();
        for part in [
            "impl::sim_periph::model::PortIndexforEvent{constCOUNT:usize=2usize;",
            "matchself{Self::Update=>0usize,Self::Cc1=>1usize,}",
            "constALL:[Event;2usize]=[Event::Update,Event::Cc1];ALL.get(index).copied()",
            "matchself{Self::Update=>\"Update\",Self::Cc1=>\"Cc1\",}",
            "typeKey=Self;fnkey_index(key:Self)->usize{matchkey{Self::Update=>0,Self::Cc1=>1,}}",
            "::sim_periph::model::PortIndex::index(*self)==::sim_periph::model::PortIndex::index(*other)",
        ] {
            assert!(out.contains(part), "`{part}` missing in {out}");
        }
    }

    #[test]
    fn anything_else_is_refused() {
        let refused = |item: &str, message: &str| {
            let out = derive(item.parse().unwrap()).to_string();
            assert!(out.contains(message), "`{out}` lacks `{message}`");
        };
        refused("struct S;", "is for a fieldless enum");
        refused("enum E { A(u8) }", "a named port has no fields");
        refused("enum E {}", "one or more ports");
        refused("fn f() {}", "compile_error");
    }
}
