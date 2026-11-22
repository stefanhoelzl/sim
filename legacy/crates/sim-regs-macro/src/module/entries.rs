//! The input entries of a model module: one hidden `Model::__input_<name>()` per input (`__input_<name>(index)` for a
//! port group), the typed end where a wire hands the input its value (`ModelInput`, or `ModelStream` for a stream
//! input and for a `Requester<R>`'s acknowledges). The port handles carry them ([`super::handles`]):
//!
//! ```text
//!  pub trg: Sampled<Level>
//!    ──► __input_trg() -> ModelInput<Model, Level>
//!          { input: 0, index: 0, field: Sampled(|i, m, p| i.trg.at(p, &mut m.trg)) }
//!  pub vin: Polled<u16>
//!    ──► __input_vin() -> ModelInput<Model, u16> { .., field: Polled(|m, _| m.vin.cell()) }
//!  #[noted] pub irq: Polled<V>
//!    ──► __input_irq() -> ModelInput<Model, V> { .., field: Noted(|m| &mut m.irq) }
//!  pub rx: Sampled<Stream<u8>>
//!    ──► __input_rx() -> ModelStream<Model, u8> { .., field: Sampled((|i| .., |m| ..)) }
//!  pub dma: Requester<R>
//!    ──► __input_dma() -> ModelStream<Model, Ack> { .., field: Noted(|m| m.dma.acks_mut()) }
//!  pub req: Each<I, Handshake<R>>
//!    ──► __input_req(index) -> ModelInput<Model, R> { .., field: Noted(|m| m.req.req_mut()) }
//!  pub sda: Pin<Polled<Level>>
//!    ──► __input_sda() -> ModelInput<Model, Level>
//!          { .., field: Polled(|m, _| m.sda.input_mut().cell()) }
//!  pub pin: Each<I, Pin<Polled<Level>>>
//!    ──► __input_pin(index) -> ModelInput<Model, Level>
//!          { .., field: Polled(|m, p| m.pin.port_mut(p).input_mut().cell()) }
//! ```
//! A polled port group reaches the port of the entry's index by its position (`Each::port_mut`).

use proc_macro2::{Literal, TokenStream};
use quote::quote;
use syn::{Ident, Type};

use super::body::segment;
use super::ports::{Connector, Input};

/// What kind of entry an input has.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Entry {
    /// A `ModelInput`: a value input.
    Value,
    /// A `ModelStream`: a stream input or a requester's acknowledges.
    Stream,
}

/// The kind of entry of input `input`.
pub(super) fn of(input: &Input) -> Entry {
    if input.connector == Some(Connector::Requester) || stream_item(&input.value).is_some() {
        Entry::Stream
    } else {
        Entry::Value
    }
}

/// The name of the entry of input `input`.
pub(super) fn name(input: &Input) -> Ident {
    super::hidden("input", &input.name)
}

/// The item type `T` of `Stream<T>`, `None` for any other type.
fn stream_item(ty: &Type) -> Option<&Type> {
    segment(ty)
        .filter(|(outer, _)| *outer == "Stream")
        .and_then(|(_, items)| items.first().copied())
}

/// The entries of the inputs `inputs` of a model whose kept inputs are the store `store`, in one `impl Model`
/// (nothing without an entry).
pub(super) fn generate(inputs: &[Input], store: &TokenStream) -> TokenStream {
    let entries: Vec<TokenStream> = (inputs.iter()).map(|i| entry(i, of(i), store)).collect();
    if entries.is_empty() {
        return TokenStream::new();
    }
    quote! {
        impl Model {
            #(#entries)*
        }
    }
}

/// The entry of kind `kind` of input `i` of a model whose kept inputs are the store `store`.
fn entry(i: &Input, kind: Entry, store: &TokenStream) -> TokenStream {
    let (name, field, entry) = (&i.name, &i.name, name(i));
    let p = quote!(::sim_periph::model);
    let position = Literal::u16_unsuffixed(i.index);
    let doc = format!(" Where a wire hands the input `{name}` its value.");
    let (param, index) = if i.group.is_some() {
        (quote!(index: usize), quote!(index))
    } else {
        (TokenStream::new(), quote!(0))
    };
    let value = &i.value;
    let (ty, body) = match kind {
        Entry::Stream if i.connector.is_some() => (
            quote!(#p::ModelStream<Model, #p::Ack>),
            quote!(#p::ModelStream { input: #position,
                field: #p::StreamInput::Noted(|m: &mut Model| m.#field.acks_mut()) }),
        ),
        Entry::Stream => {
            let item = stream_item(value);
            (
                quote!(#p::ModelStream<Model, #item>),
                quote!(#p::ModelStream { input: #position,
                    field: #p::StreamInput::Sampled((|i: &mut #store| &mut i.#field, |m: &mut Model| &mut m.#field)) }),
            )
        }
        Entry::Value => {
            let (value, field) = value_field(i, store);
            (
                quote!(#p::ModelInput<Model, #value>),
                quote!(#p::ModelInput { input: #position, index: #index, field: #field }),
            )
        }
    };
    quote! {
        #[doc = #doc]
        #[doc(hidden)]
        #[must_use]
        pub const fn #entry(#param) -> #ty {
            #body
        }
    }
}

/// `ModelDef::pin_resolved` of a model with the inputs `inputs`: the cell of the resolution of each pin pair's input
/// half by its input and port (none without a pin pair: the default has no cell).
///
/// ```text
///  pub sda: Pin<Polled<Level>>              ──►  0 => Some(self.sda.resolved_mut()),
///  pub pin: Each<I, Pin<Polled<Level>>>     ──►  1 => Some(self.pin.port_mut(index).resolved_mut()),
/// ```
pub(super) fn pin_resolved(inputs: &[Input]) -> Option<TokenStream> {
    let arms = pin_arms(inputs, |name, group| {
        let half = if group {
            quote!(self.#name.port_mut(index))
        } else {
            quote!(self.#name)
        };
        quote!(::core::option::Option::Some(#half.resolved_mut()))
    });
    (!arms.is_empty()).then(|| {
        quote! {
            fn pin_resolved(
                &mut self,
                input: u16,
                index: usize,
            ) -> ::core::option::Option<&mut ::sim_periph::State<::sim_periph::Resolved>> {
                let _ = index;
                match input {
                    #(#arms)*
                    _ => ::core::option::Option::None,
                }
            }
        }
    })
}

/// `ModelDef::pin_lazy` of a model with the inputs `inputs`: the key of each polled pin pair while it is lazy, to set,
/// by its input and port (none without a polled pin pair: the default has none).
///
/// ```text
///  pub sda: Pin<Polled<Level>>           ──►  0 => Some(self.sda.lazy_mut()),
///  pub pin: Each<I, Pin<Polled<Level>>>  ──►  1 => Some(self.pin.port_mut(index).lazy_mut()),
/// ```
pub(super) fn pin_lazy(inputs: &[Input]) -> Option<TokenStream> {
    let arms = pin_arms(inputs.iter().filter(|i| !i.sampled), |name, group| {
        let half = if group {
            quote!(self.#name.port_mut(index))
        } else {
            quote!(self.#name)
        };
        quote!(::core::option::Option::Some(#half.lazy_mut()))
    });
    (!arms.is_empty()).then(|| {
        quote! {
            fn pin_lazy(
                &mut self,
                input: u16,
                index: usize,
            ) -> ::core::option::Option<&mut ::core::option::Option<u32>> {
                let _ = index;
                match input {
                    #(#arms)*
                    _ => ::core::option::Option::None,
                }
            }
        }
    })
}

/// `ModelDef::pin_level` of a model with the inputs `inputs`: the resolution each pin pair's input half keeps, by its
/// input and port (none without a pin pair: the default has none).
///
/// ```text
///  pub sda: Pin<Polled<Level>>           ──►  0 => Some(self.sda.resolved()),
///  pub pin: Each<I, Pin<Polled<Level>>>  ──►  1 => self.pin.iter().nth(index)
///                                                     .map(|(_, p)| p.resolved()),
/// ```
pub(super) fn pin_level(inputs: &[Input]) -> Option<TokenStream> {
    let arms = pin_arms(inputs, |name, group| {
        if group {
            quote!(self.#name.iter().nth(index).map(|(_, pin)| pin.resolved()))
        } else {
            quote!(::core::option::Option::Some(self.#name.resolved()))
        }
    });
    (!arms.is_empty()).then(|| {
        quote! {
            fn pin_level(
                &self,
                input: u16,
                index: usize,
            ) -> ::core::option::Option<::sim_periph::Resolved> {
                let _ = index;
                match input {
                    #(#arms)*
                    _ => ::core::option::Option::None,
                }
            }
        }
    })
}

/// One match arm per pin pair among `inputs`, by its input's position: what `read` gives of its field's name and
/// whether it's a pin array.
fn pin_arms<'a>(
    inputs: impl IntoIterator<Item = &'a Input>,
    read: impl Fn(&Ident, bool) -> TokenStream,
) -> Vec<TokenStream> {
    let pins = inputs
        .into_iter()
        .filter(|i| i.connector == Some(Connector::Pin));
    pins.map(|i| {
        let position = Literal::u16_unsuffixed(i.index);
        let read = read(&i.name, i.group.is_some());
        quote!(#position => #read,)
    })
    .collect()
}

/// The value type and the `InputField` of the value input `i` of a model whose kept inputs are the store `store`.
fn value_field(i: &Input, store: &TokenStream) -> (TokenStream, TokenStream) {
    let (p, field, value) = (quote!(::sim_periph::model), &i.name, &i.value);
    if i.noted {
        let store = if i.connector.is_some() {
            quote!(m.#field.req_mut())
        } else {
            quote!(&mut m.#field)
        };
        return (
            quote!(#value),
            quote!(#p::InputField::Noted(|m: &mut Model| #store)),
        );
    }
    if !i.sampled {
        let (param, port) = if i.group.is_some() {
            (quote!(p), quote!(m.#field.port_mut(p)))
        } else {
            (quote!(_), quote!(m.#field))
        };
        let port = if i.connector == Some(Connector::Pin) {
            quote!(#port.input_mut())
        } else {
            port
        };
        return (
            quote!(<#value as #p::Pollable>::Source),
            quote!(#p::InputField::Polled(|m: &mut Model, #param| #port.cell())),
        );
    }
    let group = i
        .connector
        .map(Connector::sampled_half)
        .map_or_else(|| quote!(&mut m.#field), |half| quote!(m.#field.#half()));
    (
        quote!(<#value as #p::Sampleable>::Held),
        quote!(#p::InputField::Sampled(|i: &mut #store, m: &mut Model, p| i.#field.at(p, #group))),
    )
}
