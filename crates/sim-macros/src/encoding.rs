//! `#[encoding(parts...)]` on a decode function: it checks the pattern and the parameters and gives the function
//! the lint expectations its field names and number raise. `#[instruction]` builds the pattern into its entry.

use proc_macro2::TokenStream;
use quote::quote;
use syn::Item;
use syn::spanned::Spanned;

use crate::pattern;

/// The most parameters before `clippy::too_many_arguments` fires (clippy.toml).
const ARGUMENTS: usize = 5;

/// The decode function `item` with the pattern `attr`.
pub(crate) fn expand(attr: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    let item: Item = syn::parse2(item)?;
    let Item::Fn(f) = item else {
        return Err(syn::Error::new(
            item.span(),
            "`#[encoding]` is on a decode function",
        ));
    };
    let pattern = pattern::parse(attr, &f.sig.ident)?;
    let names = pattern::check_parameters(&pattern, &f.sig)?;
    let upper = names
        .iter()
        .any(|name| name.to_string().chars().any(char::is_uppercase));
    let snake = upper.then(|| {
        quote!(#[expect(non_snake_case, reason = "the field names of the vendor's encoding diagram")])
    });
    let many = (f.sig.inputs.len() > ARGUMENTS).then(|| {
        quote!(#[expect(clippy::too_many_arguments, reason = "an encoding's parameters are its pattern's fields")])
    });
    // An encoding returns `Decoded<Self>` even where it always decodes: the macro emits the lint's `allow` into the
    // description it can't inspect (coding-guidelines.md, "Simple over clever").
    let wraps =
        quote!(#[allow(clippy::unnecessary_wraps, reason = "an encoding returns `Decoded<Self>`")]);
    Ok(quote!(#snake #many #wraps #f))
}
