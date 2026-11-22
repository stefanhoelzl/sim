//! The value outputs of a model module (ports.md "Value outputs"): each `pub fn` of `Model` is a view that takes
//! `&self`, and an index for a port array, and returns the wire's value. It is a variant of the generated output
//! enum, in source order, and stays where it stands, a `pub` method of `Model`.
//!
//! ```text
//!  pub fn irq(&self) -> Level { .. }                pub fn event(&self, e: Event) -> Level { .. }
//!        │                                                │
//!        ▼                                                ▼
//!  enum UsartOutput { Irq, .. }                     enum TimOutput { Event, .. }
//! ```
//! A method with `#[on]`, `#[read]`, `#[write]`, or `#[continuous]` is no value output, nor is one with
//! `#[position]`: the expansion takes that fn off `Model` before it reads the outputs (`handles.rs`).
//!
//! Each output has a slot `OutputSlot<V>` in the generated output store (`ModelDef::Outputs`), and `ModelDef::output`
//! calls its method and hands the value, or the timeline, to the framework's sink with the slot. A wire takes the
//! value through the hidden entry `Model::__output_<name>` (with the port of an array). A stream output, a
//! `Stream<T>` field, takes its place, count, and release in the port table and the hidden entry
//! `Model::__stream_<name>`; so does the acknowledge stream of a `Handshake<R>` field, the connector's output half
//! (`m.req.acks()`). The place names the stream's cell for its port, whatever the order of the model's visit.
//! The acknowledges of a request group `Each<I, Handshake<R>>` are a group of streams, one port per index.
//!
//! ```text
//!  pub fn irq(&self) -> Level      ──►  struct UsartOutputs { irq: OutputSlot<Level> }
//!                                       UsartOutput::Irq => sink.put(&mut outputs.irq, self.irq())
//!  pub tx: Stream<u8>              ──►  StreamDef { name: "tx", ports: 1, place, count, release },
//!                                       Model::__stream_tx()
//!  pub req: Each<I, Handshake<R>>  ──►  StreamDef { name: "req", ports: I::COUNT, .. },
//!                                       Model::__stream_req(index)
//! ```

use proc_macro2::{Literal, TokenStream};
use quote::{format_ident, quote};
use syn::{
    Error, FnArg, GenericArgument, ImplItem, ImplItemFn, ItemImpl, PathArguments, PathSegment,
    ReturnType, Type, TypeParamBound, Visibility,
};

use super::body::StreamField;
use super::describe::name_of;

/// A value output: a `pub fn` of `Model`.
pub(super) struct Output {
    /// Its position among the value outputs, in source order.
    position: u16,
    /// Its variant of the output enum.
    variant: syn::Ident,
    /// Its method, the name of its port handle.
    pub(super) method: syn::Ident,
    /// The index type of a port array.
    pub(super) index: Option<Type>,
    /// The wire's value type: what it returns, or the `Value` of an `impl Timeline<Value = V>` it returns.
    pub(super) value: Type,
    /// Whether it returns a timeline (`impl Timeline<Value = V>`).
    timeline: bool,
}

impl Output {
    /// Its count of ports: 1, or the `COUNT` of its index type.
    fn count(&self) -> TokenStream {
        self.index.as_ref().map_or_else(
            || quote!(1),
            |i| quote!(<#i as ::sim_periph::model::PortIndex>::COUNT),
        )
    }

    /// The name of its slot in the output store and of its hidden entry `__output_<method>`.
    fn slot(&self) -> (syn::Ident, syn::Ident) {
        let name = syn::ext::IdentExt::unraw(&self.method).to_string();
        (
            format_ident!("{}", name),
            super::hidden("output", &self.method),
        )
    }
}

/// The value outputs of a model, in source order.
pub(super) struct Outputs {
    /// The output enum, `<Description>Output`.
    name: syn::Ident,
    /// The outputs, in source order.
    pub(super) outputs: Vec<Output>,
}

impl Outputs {
    /// The value outputs among the methods of `impls`, in source order; an error for a `pub fn` that is no view
    /// (`&mut self` or no receiver), takes more than an index, or returns nothing.
    pub(super) fn of(impls: &[ItemImpl], description: &syn::Ident) -> syn::Result<Self> {
        let methods = impls.iter().flat_map(|i| &i.items);
        let outputs = methods
            .filter_map(|item| match item {
                ImplItem::Fn(f) if is_output(f) => Some(f),
                _ => None,
            })
            .enumerate()
            .map(|(n, f)| output(f, n))
            .collect::<syn::Result<_>>()?;
        Ok(Self {
            name: format_ident!("{}Output", description),
            outputs,
        })
    }

    /// `ModelDef::Output`: the output enum, `()` for a model without one.
    pub(super) fn name(&self) -> TokenStream {
        if self.outputs.is_empty() {
            quote!(())
        } else {
            let name = &self.name;
            quote!(#name)
        }
    }

    /// The output enum, one variant per value output in source order (none without one).
    pub(super) fn generate(&self) -> TokenStream {
        if self.outputs.is_empty() {
            return TokenStream::new();
        }
        let name = &self.name;
        let variants = self.outputs.iter().map(
            |Output {
                 variant, method, ..
             }| {
                let doc = format!(" The value output `{method}`.");
                quote!(#[doc = #doc] #variant)
            },
        );
        let store = self.store_items();
        let entries = self.entries();
        quote! {
            /// The model's value outputs, one per `pub fn` in source order.
            #[doc(hidden)]
            #[derive(Clone, Copy, PartialEq, Eq, Debug)]
            pub enum #name {
                #(#variants,)*
            }

            #store
            #entries
        }
    }

    /// The name of the output store, `<Description>Outputs`.
    fn store_name(&self) -> syn::Ident {
        format_ident!("{}s", self.name)
    }

    /// `ModelDef::Outputs`: the output store, `()` for a model without value outputs.
    pub(super) fn store(&self) -> TokenStream {
        if self.outputs.is_empty() {
            quote!(())
        } else {
            let name = self.store_name();
            quote!(#name)
        }
    }

    /// The output store: one `OutputSlot<V>` per value output, each with the output's count of ports.
    fn store_items(&self) -> TokenStream {
        let name = self.store_name();
        let slots = self.outputs.iter().map(|o| {
            let ((slot, _), value) = (o.slot(), &o.value);
            let doc = format!(" The values of `{}`.", o.method);
            quote!(#[doc = #doc] #slot: ::sim_periph::model::OutputSlot<#value>,)
        });
        let news = self.outputs.iter().map(|o| {
            let ((slot, _), count) = (o.slot(), o.count());
            quote!(#slot: ::sim_periph::model::OutputSlot::new(#count),)
        });
        quote! {
            /// The values of the model's value outputs, one slot per output.
            #[doc(hidden)]
            #[derive(Debug)]
            pub struct #name {
                #(#slots)*
            }

            impl ::core::default::Default for #name {
                fn default() -> Self {
                    Self { #(#news)* }
                }
            }
        }
    }

    /// The hidden entries of `Model` where a wire takes each value output's value: `__output_<method>()`, or
    /// `__output_<method>(index)` for a port array, a `ModelOutput` with the output's position and its slot.
    fn entries(&self) -> TokenStream {
        let entries = self.outputs.iter().map(|o| {
            let ((slot, entry), value) = (o.slot(), &o.value);
            let output = Literal::u16_unsuffixed(o.position);
            let (param, index) = if o.index.is_some() {
                (quote!(index: usize), quote!(index))
            } else {
                (TokenStream::new(), quote!(0))
            };
            let doc = format!(" Where a wire takes the value of `{}`.", o.method);
            quote! {
                #[doc = #doc]
                #[doc(hidden)]
                #[must_use]
                pub const fn #entry(#param) -> ::sim_periph::model::ModelOutput<Model, #value> {
                    ::sim_periph::model::ModelOutput {
                        output: #output,
                        index: #index,
                        slot: |o| &o.#slot,
                    }
                }
            }
        });
        quote! {
            impl Model {
                #(#entries)*
            }
        }
    }

    /// The first clock output port: the count of the value outputs' ports and of the stream outputs `streams` (the
    /// output ports are one space, `ModelDef::CLOCK_OUTPUTS`).
    pub(super) fn first_clock_port(&self, streams: &Streams) -> TokenStream {
        let counts = self.outputs.iter().map(Output::count);
        let streams = streams.ports();
        quote!((#streams #(+ #counts)*))
    }

    /// The port table's `OutputDef` of each value output, in source order.
    pub(super) fn defs(&self) -> Vec<TokenStream> {
        let name = &self.name;
        let defs = self.outputs.iter().map(|o| {
            let (text, variant, count) = (o.slot().0.to_string(), &o.variant, o.count());
            quote!(::sim_periph::model::OutputDef { name: #text, which: #name::#variant, count: #count })
        });
        defs.collect()
    }

    /// `ModelDef::OUTPUT_PORTS`: the model's output ports in the order of their flat ports, each with its name and
    /// count, the value outputs, the streams `streams`, then the clock outputs `clocks`, which name the outputs of a
    /// profile; nothing without outputs (the default has none).
    pub(super) fn port_list(&self, streams: &Streams, clocks: &[&syn::Ident]) -> TokenStream {
        let p = quote!(::sim_periph);
        let values = self.outputs.iter().map(|o| {
            let (text, count) = (o.slot().0.to_string(), o.count());
            quote!(#p::PortInfo::wired(#text, #count))
        });
        let items = streams.0.iter().map(|s| {
            let (text, ports) = (s.name(), s.ports());
            quote!(#p::PortInfo::wired(#text, #ports))
        });
        let clocks = clocks.iter().map(|c| {
            let text = c.to_string();
            let text = text.trim_start_matches("r#");
            quote!(#p::PortInfo::wired(#text, 1))
        });
        let infos: Vec<TokenStream> = values.chain(items).chain(clocks).collect();
        if infos.is_empty() {
            return TokenStream::new();
        }
        quote!(const OUTPUT_PORTS: #p::PortList = #p::PortList::new(&[#(#infos),*]);)
    }

    /// `ModelDef::resolve_lone_pins` of a model with the inputs `inputs`: each lazy polled pin pair resolves its own
    /// drive at the current instant (nothing without a polled pin pair: the default resolves nothing).
    ///
    /// ```text
    ///  pub io: Pin<Polled<Level>>, pub fn io(&self) -> Drive
    ///    ──► if self.io.is_lazy() { let d = self.io(); self.io.resolve_alone(&d) }
    ///  pub pin: Each<I, Pin<Polled<Level>>>
    ///    ──► the same per index, with `self.pin(port)`
    /// ```
    pub(super) fn resolve_lone_pins(&self, inputs: &[super::ports::Input]) -> TokenStream {
        let resolves: Vec<TokenStream> = (inputs.iter())
            .filter(|i| i.connector == Some(super::ports::Connector::Pin) && !i.sampled)
            .filter_map(|i| {
                let output = self.outputs.iter().find(|o| o.method == i.name);
                output.map(|output| resolve_lone(i, output))
            })
            .collect();
        if resolves.is_empty() {
            return TokenStream::new();
        }
        quote! {
            fn resolve_lone_pins(&mut self) {
                #(#resolves)*
            }
        }
    }

    /// `ModelDef::output`: the call of the output's `pub fn` (with the port of an array), its value or its timeline
    /// handed to the sink with its slot (nothing for a model without value outputs: the default hands nothing).
    pub(super) fn method(&self) -> TokenStream {
        if self.outputs.is_empty() {
            return TokenStream::new();
        }
        let (name, store) = (&self.name, self.store_name());
        let arms = self.outputs.iter().map(|o| {
            let (variant, method, (slot, _)) = (&o.variant, &o.method, o.slot());
            let put = if o.timeline {
                quote!(put_timeline)
            } else {
                quote!(put)
            };
            match &o.index {
                None => quote!(#name::#variant => sink.#put(&mut outputs.#slot, self.#method())),
                Some(i) => quote! {
                    #name::#variant => {
                        if let ::core::option::Option::Some(port) =
                            <#i as ::sim_periph::model::PortIndex>::from_index(index)
                        {
                            sink.#put(&mut outputs.#slot, self.#method(port));
                        }
                    }
                },
            }
        });
        quote! {
            fn output<S: ::sim_periph::model::OutputSink>(
                &self,
                which: #name,
                index: usize,
                outputs: &mut #store,
                sink: &mut S,
            ) {
                let _ = index;
                match which {
                    #(#arms,)*
                }
            }
        }
    }
}

/// The resolution of the polled pin pair `pin` by its own drive `output` if it is lazy
/// ([`Outputs::resolve_lone_pins`]).
fn resolve_lone(pin: &super::ports::Input, output: &Output) -> TokenStream {
    let (name, method) = (&pin.name, &output.method);
    let drive = |call: TokenStream| {
        if output.timeline {
            quote!(::sim_periph::__private::value_now(&#call))
        } else {
            call
        }
    };
    match &output.index {
        None => {
            let drive = drive(quote!(self.#method()));
            quote! {
                if self.#name.is_lazy() {
                    let drive = #drive;
                    self.#name.resolve_alone(&drive);
                }
            }
        }
        Some(i) => {
            let drive = drive(quote!(self.#method(port)));
            quote! {
                for n in 0..<#i as ::sim_periph::model::PortIndex>::COUNT {
                    if let ::core::option::Option::Some(port) =
                        <#i as ::sim_periph::model::PortIndex>::from_index(n)
                        && self.#name.port_mut(n).is_lazy()
                    {
                        let drive = #drive;
                        self.#name.port_mut(n).resolve_alone(&drive);
                    }
                }
            }
        }
    }
}

/// Marks every value output of `impls` as a view whose `&self` the framework fixes: a `Model` is reachable from its
/// module only, so clippy's `unused_self` would ask a constant output to give up its receiver. An `allow`, not an
/// `expect`: whether the body reads `self` is the model's (as for the register accessors, `hooks.rs`).
pub(super) fn mark_views(impls: &mut [ItemImpl]) {
    let views = impls.iter_mut().flat_map(|i| i.items.iter_mut());
    for item in views {
        if let ImplItem::Fn(f) = item
            && is_output(f)
        {
            f.attrs.push(syn::parse_quote!(#[allow(
                clippy::unused_self,
                reason = "a value output is a view of the model: the framework fixes its `&self`"
            )]));
        }
    }
}

/// Whether `f` is a value output: a `pub fn` without an attribute that makes it a reaction (`#[on]`,
/// `#[on_noted]`), a register method, a timeline of the model's own, or a deferred writer's `#[catch_up]`.
fn is_output(f: &ImplItemFn) -> bool {
    let marked = ["on", "on_noted", "read", "write", "continuous", "catch_up"];
    matches!(f.vis, Visibility::Public(_))
        && !f
            .attrs
            .iter()
            .any(|a| marked.iter().any(|m| a.path().is_ident(m)))
}

/// The value output `f` at position `n` among the outputs; an error where it is no view of `&self`, takes more than
/// an index, or returns nothing, or past 65536 outputs.
fn output(f: &ImplItemFn, n: usize) -> syn::Result<Output> {
    let sig = &f.sig;
    let view = matches!(sig.inputs.first(),
        Some(FnArg::Receiver(r)) if matches!(r.kind, syn::ReceiverKind::Reference(_, _, None)));
    if !view {
        return Err(Error::new_spanned(
            sig,
            "a value output (a `pub fn` of `Model`) is a view: it takes `&self`",
        ));
    }
    if sig.inputs.len() > 2 {
        return Err(Error::new_spanned(
            &sig.inputs,
            "a value output takes `&self` and, for a port array, its index",
        ));
    }
    let ReturnType::Type(_, returned) = &sig.output else {
        return Err(Error::new_spanned(
            sig,
            "a value output returns the wire's value",
        ));
    };
    let index = match sig.inputs.iter().nth(1) {
        Some(FnArg::Typed(t)) => Some((*t.ty).clone()),
        _ => None,
    };
    let (value, timeline) = match &**returned {
        Type::ImplTrait(t) => (
            timeline_value(t).ok_or_else(|| {
                Error::new_spanned(
                    returned,
                    "a value output that changes with time returns `impl Timeline<Value = V>`",
                )
            })?,
            true,
        ),
        other => (other.clone(), false),
    };
    super::position(n, sig.ident.span(), "value outputs").map(|position| Output {
        position,
        variant: name_of(&sig.ident),
        method: sig.ident.clone(),
        index,
        value,
        timeline,
    })
}

/// The `V` of a returned `impl Timeline<Value = V>`, `None` for another `impl` type.
fn timeline_value(t: &syn::TypeImplTrait) -> Option<Type> {
    t.bounds.iter().find_map(|bound| match bound {
        TypeParamBound::Trait(b) => b.path.segments.last().and_then(timeline_argument),
        _ => None,
    })
}

/// The `V` of the path segment `Timeline<Value = V>`, `None` for any other segment.
fn timeline_argument(segment: &PathSegment) -> Option<Type> {
    let PathArguments::AngleBracketed(args) = &segment.arguments else {
        return None;
    };
    args.args.iter().find_map(|arg| match arg {
        GenericArgument::AssocType(a) if segment.ident == "Timeline" && a.ident == "Value" => {
            Some(a.ty.clone())
        }
        _ => None,
    })
}

impl StreamField {
    /// The stream of a port in `m`, a `Model`, as an expression to call its methods on: the field, a handshake's
    /// acknowledge stream, or a request group's of the port `i`.
    fn place(&self) -> TokenStream {
        let field = &self.field;
        match (&self.group, self.handshake) {
            (Some(_), _) => quote!(m.#field.acks_at(i)),
            (None, true) => quote!(m.#field.acks()),
            (None, false) => quote!(m.#field),
        }
    }

    /// A reference to the stream of a port in `m`.
    fn reference(&self) -> TokenStream {
        if self.handshake {
            self.place()
        } else {
            let field = &self.field;
            quote!(&m.#field)
        }
    }

    /// The parameter of the port's index in a closure of the stream: `i` for a group, `_` for one stream.
    fn index(&self) -> TokenStream {
        if self.group.is_some() {
            quote!(i)
        } else {
            quote!(_)
        }
    }

    /// The stream's name: its field's, without a raw prefix.
    fn name(&self) -> String {
        let text = self.field.to_string();
        text.trim_start_matches("r#").to_owned()
    }

    /// Its count of ports: 1, or the `PortIndex::COUNT` of a group.
    fn ports(&self) -> TokenStream {
        self.group.as_ref().map_or_else(
            || quote!(1),
            |index| quote!(<#index as ::sim_periph::model::PortIndex>::COUNT),
        )
    }
}

/// The stream outputs of a model (ports.md "Stream outputs"): its `Stream<T>` fields, the acknowledge streams of its
/// `Handshake<R>` fields, and the groups of acknowledge streams of its request groups `Each<I, Handshake<R>>`, each
/// with its field and item type, in declaration order, their position in the port table's streams.
pub(super) struct Streams(pub(super) Vec<StreamField>);

impl Streams {
    /// The port table's `StreamDef` of each stream: its ports, the place of its cell, its count and its release,
    /// through the field (a group's by the port's index).
    pub(super) fn defs(&self) -> Vec<TokenStream> {
        let defs = self.0.iter().map(|s| {
            let (field, place, i) = (&s.field, s.place(), s.index());
            let (text, ports) = (s.name(), s.ports());
            let release = if s.group.is_some() {
                quote!(m.#field.release_at(i, seen))
            } else {
                quote!(m.#field.release(seen))
            };
            quote!(::sim_periph::model::StreamDef {
                name: #text,
                ports: #ports,
                place: |m, #i| #place.place(),
                count: |m, #i| #place.count(),
                release: |m, #i, seen| #release,
            })
        });
        defs.collect()
    }

    /// The count of the stream output ports: 1 per stream, the `PortIndex::COUNT` of each group.
    fn ports(&self) -> TokenStream {
        let single = self.0.iter().filter(|s| s.group.is_none()).count();
        let groups = (self.0.iter().filter_map(|s| s.group.as_ref()))
            .map(|index| quote!(<#index as ::sim_periph::model::PortIndex>::COUNT));
        quote!(#single #(+ #groups)*)
    }

    /// The hidden entries of `Model` where a wire takes each stream: `__stream_<field>()`, a `ModelStreamOutput` with
    /// the stream's position and its field, shared and mutable (`__stream_<field>(index)` for a group; nothing without
    /// streams).
    pub(super) fn entries(&self) -> TokenStream {
        if self.0.is_empty() {
            return TokenStream::new();
        }
        let entries = self.0.iter().map(|s| {
            let (item, place, i) = (&s.item, s.reference(), s.index());
            let name = s.field.to_string();
            let entry = super::hidden("stream", &s.field);
            let stream = Literal::u16_unsuffixed(s.position);
            let doc = format!(" Where a wire takes the stream `{name}`.");
            let (param, index) = if s.group.is_some() {
                (quote!(index: usize), quote!(index))
            } else {
                (TokenStream::new(), quote!(0))
            };
            quote! {
                #[doc = #doc]
                #[doc(hidden)]
                #[must_use]
                pub const fn #entry(#param) -> ::sim_periph::model::ModelStreamOutput<Model, #item> {
                    ::sim_periph::model::ModelStreamOutput {
                        stream: #stream,
                        index: #index,
                        field: |m, #i| #place,
                    }
                }
            }
        });
        quote! {
            impl Model {
                #(#entries)*
            }
        }
    }
}
