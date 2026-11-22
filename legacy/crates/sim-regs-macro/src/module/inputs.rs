//! The kept inputs of a model module (`ModelDef::Inputs`): one `Kept<G>` slot per sampled input of `Model`, where
//! `G` is the input's field type (`Sampled<V>` or `Each<I, Sampled<V>>`, `Sampled<V>` in a `Handshake<V>` or a
//! `Pin`), or one `KeptStream<T>` slot per stream input (`Sampled<Stream<T>>`), and the visits of the store in the
//! order of the port table's inputs.
//!
//! ```text
//!  struct Model { trg: Sampled<Level>, vin: Polled<u16>, lines: Each<Line, Sampled<bool>> }
//!        │
//!        ▼
//!  struct BlinkInputs { trg: Kept<Sampled<Level>>, lines: Kept<Each<Line, Sampled<bool>>> }
//!  visit: v.slot(0, &mut self.trg, &mut m.trg); v.slot(2, &mut self.lines, &mut m.lines);
//! ```
//! A model without a sampled input keeps nothing: its store is `()`.

use proc_macro2::{Literal, TokenStream};
use quote::{format_ident, quote};
use syn::{Ident, Type};

/// The kept inputs of the model of the description `description` with the sampled inputs `sampled` (index in the
/// port table, name, type of the sampled field, the accessor of a connector's sampled half): the store's type and its
/// items (none for `()`).
pub(super) fn generate(
    description: &Ident,
    sampled: &[(usize, &Ident, Type, Option<Ident>)],
) -> (TokenStream, TokenStream) {
    if sampled.is_empty() {
        return (quote!(()), TokenStream::new());
    }
    let name = format_ident!("{}Inputs", description);
    let fields = sampled.iter().map(|(_, field, ty, _)| {
        stream_item(ty).map_or_else(
            || quote!(#field: ::sim_periph::model::Kept<#ty>,),
            |item| quote!(#field: ::sim_periph::model::KeptStream<#item>,),
        )
    });
    let visits = sampled.iter().map(|(index, field, ty, half)| {
        let index = Literal::usize_unsuffixed(*index);
        let visit = visit_name(ty);
        let group = half
            .as_ref()
            .map_or_else(|| quote!(&mut m.#field), |half| quote!(m.#field.#half()));
        quote!(v.#visit(#index, &mut self.#field, #group);)
    });
    let reads = sampled.iter().map(|(_, field, ty, _)| {
        let visit = visit_name(ty);
        quote!(v.#visit(&self.#field);)
    });
    let items = quote! {
        /// The changes the model's sampled inputs keep for their samplings, one slot per input.
        #[doc(hidden)]
        #[derive(Debug, Default)]
        pub struct #name {
            #(#fields)*
        }

        impl ::sim_periph::model::InputStore<Model> for #name {
            fn visit<V: ::sim_periph::model::KeptVisitor>(&mut self, m: &mut Model, v: &mut V) {
                #(#visits)*
            }

            fn read<V: ::sim_periph::model::KeptReader>(&self, v: &mut V) {
                #(#reads)*
            }
        }
    };
    (quote!(#name), items)
}

/// The item type `T` of a stream input's type `Sampled<Stream<T>>`, `None` for any other input.
fn stream_item(ty: &Type) -> Option<&Type> {
    super::body::segment(ty)
        .filter(|(outer, _)| *outer == "Sampled")
        .and_then(|(_, args)| args.first().copied())
        .and_then(super::body::segment)
        .filter(|(inner, _)| *inner == "Stream")
        .and_then(|(_, items)| items.first().copied())
}

/// The visitor's method for an input of type `ty`: `stream` for a stream input, else `slot`.
fn visit_name(ty: &Type) -> Ident {
    let name = if stream_item(ty).is_some() {
        "stream"
    } else {
        "slot"
    };
    Ident::new(name, proc_macro2::Span::call_site())
}
