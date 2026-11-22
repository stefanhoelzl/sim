//! The port handles of a model module (ports.md "Wiring in the machine description"): one method of the description
//! per port, named after it, that returns the port's handle; `.to` on a handle records a wire.
//!
//! ```text
//!  struct Model { trg: Sampled<Level>, lines: Each<Line, Sampled<bool>> }
//!  impl Model { pub fn irq(&self) -> Level }
//!        │
//!        ▼
//!  impl Lamp {
//!      pub fn trg(&self) -> InputHandle<Lamp, Level>
//!      pub fn lines(&self, port: <Line as PortIndex>::Key) -> InputHandle<Lamp, bool>
//!      pub fn irq(&self) -> OutputHandle<Lamp, Level>
//!  }
//! ```
//! Every handle carries its typed end, the model's hidden entry (`Model::__input_<x>` of [`super::entries`],
//! `Model::__output_<x>`, `Model::__stream_<x>`), so each of its wires delivers. A handle of a port array carries the
//! typed end of the port the index its `PortIndex` gives names, and the number as written (`gpdma.req(25)`, for the
//! build's errors) or the variant (`tim2.event(Event::Update)`). A polled clock input's handle carries its typed end
//! for a clock output's clock net. A connector has a handle with both halves: a `Requester<R>` its
//! acknowledges in and the value output of its name out, a `Handshake<R>` its request in and its acknowledge stream
//! out. A pin pair (`Pin<Sampled<V>>`, `Pin<Polled<V>>`, or an `Each` of polled pins) has a `PinHandle<D, K>` with
//! its level input and its drive output, the value output of its name; `K`, the drive type, goes into the
//! description's `Drives`.
//!
//! The trait implementations of the model module give further handles ([`trait_handles`]): a memory access
//! middleware one per position, `MiddlewareHandle<D, M>`: each a `#[position] pub fn` the model declares
//! ([`Declared`]), or `middleware()` for one position; and a master `port(p)`, a `PortHandle<P>`.

use proc_macro2::TokenStream;
use quote::{ToTokens, format_ident, quote};
use syn::{
    Attribute, Error, Expr, GenericArgument, Ident, ImplItem, ImplItemFn, Item, ItemEnum, ItemImpl,
    Path, PathArguments, Stmt, Type,
};

use super::body::segment;
use super::describe::Description;
use super::entries::{self, Entry};
use super::hidden;
use super::outputs::{Outputs, Streams};
use super::ports::{Connector, Input};

/// How a handle's method builds the handle: the handle type's constructor and the model's entry that makes its typed
/// end (in a port array, a constructor that takes the element's place, `of_at` or `clock_at`, and the entry that
/// makes the end of an element).
struct Make(&'static str, TokenStream);

/// One port handle: its method's name, the handle type, the value type, and where the port sits.
struct Handle<'a> {
    name: &'a Ident,
    kind: &'static str,
    value: TokenStream,
    /// The index type of a port array.
    group: Option<&'a Type>,
    make: Make,
    doc: String,
}

impl Handle<'_> {
    /// The handle's method on the description `d`.
    fn method(&self, d: &Description) -> TokenStream {
        let (name, value, doc) = (self.name, &self.value, &self.doc);
        let (vis, part) = (&d.vis, &d.name);
        let kind = format_ident!("{}", self.kind);
        let Make(make, entry) = &self.make;
        let make = format_ident!("{}", make);
        let (param, body) = self.group.map_or_else(
            || (None, quote!(::sim_periph::#kind::#make(&self.part, #entry))),
            |i| {
                let i = quote!(<#i as ::sim_periph::model::PortIndex>);
                let at = quote!(#i::key_at(port));
                let body = quote!(::sim_periph::#kind::#make(&self.part, #entry, #at));
                (Some(quote!(, port: #i::Key)), body)
            },
        );
        quote! {
            #[doc = #doc]
            #vis fn #name(&self #param) -> ::sim_periph::#kind<#part, #value> {
                #body
            }
        }
    }
}

/// Whether `ty` is a clock (`Clock`), whose input takes no wire of the value handles.
fn is_clock(ty: &Type) -> bool {
    segment(ty).is_some_and(|(name, _)| name == "Clock")
}

/// The handle of input `i` of a model with the value outputs `outputs`: a connector's carries both halves (a
/// `Requester<R>`'s its acknowledges and the value output of its name, a `Handshake<R>`'s its request and its
/// acknowledge stream, a pin pair's its level input and its drive), a plain input's its typed end.
fn input<'a>(i: &'a Input, outputs: &Outputs) -> Handle<'a> {
    let (kind, value, make) = connector(i, outputs).unwrap_or_else(|| plain(i));
    Handle {
        name: &i.name,
        kind,
        value,
        group: i.group.as_ref(),
        make,
        doc: doc(i),
    }
}

/// The handle type, value type, and constructor of the connector or pin pair `i` (of a group by `of_at`, with the
/// ends of the port the index names), `None` for a plain input.
fn connector(i: &Input, outputs: &Outputs) -> Option<(&'static str, TokenStream, Make)> {
    let (input, value) = (entries::name(i), &i.value);
    let both = |output: &Ident| {
        if i.group.is_some() {
            Make(
                "of_at",
                quote!(|__i| (Model::#input(__i), Model::#output(__i))),
            )
        } else {
            Make("of", quote!((Model::#input(), Model::#output())))
        }
    };
    let p = quote!(::sim_periph::model);
    Some(match i.connector? {
        Connector::Handshake => (
            "ConnectorHandle",
            quote!(#p::Handshake<#value>),
            both(&hidden("stream", &i.name)),
        ),
        Connector::Pin => (
            "PinHandle",
            drive(i, outputs),
            both(&hidden("output", &i.name)),
        ),
        Connector::Requester => (
            "ConnectorHandle",
            quote!(#p::Requester<#value>),
            both(&hidden("output", &i.name)),
        ),
    })
}

/// The handle type, value type, and constructor of the plain input `i`: its typed end by its entry, a clock
/// input's for a clock net (of a group by `clock_at`). A stream input is never a group (`body.rs` refuses one).
fn plain(i: &Input) -> (&'static str, TokenStream, Make) {
    let (input, value) = (entries::name(i), &i.value);
    let make = match (entries::of(i), &i.group) {
        (Entry::Stream, _) => Make("stream", quote!(Model::#input())),
        (_, None) if is_clock(value) => Make("clock", quote!(Model::#input())),
        (_, Some(_)) if is_clock(value) => Make("clock_at", quote!(Model::#input)),
        (Entry::Value, None) => Make("of", quote!(Model::#input())),
        (Entry::Value, Some(_)) => Make("of_at", quote!(Model::#input)),
    };
    ("InputHandle", quote!(#value), make)
}

/// The doc line of the handle of input `i`.
fn doc(i: &Input) -> String {
    let name = &i.name;
    match i.connector {
        Some(Connector::Pin) => {
            format!(
                " The pin pair `{name}`: `.to` joins it with a pin or an observer of its level."
            )
        }
        Some(_) => format!(" The connector `{name}`: `.to` joins it with its mirror."),
        None => format!(" The input `{name}`: the end of a wire."),
    }
}

/// The handles of the description `d` of a model with the inputs `inputs`, the value outputs `outputs`, and the
/// stream outputs `streams`, and those the trait implementations among the module's items `items` give
/// with what `traits` holds ([`trait_handles`]); nothing for a model without either.
pub(super) fn generate(
    d: &Description,
    (inputs, items, traits): (&[Input], &[Item], Traits),
    (outputs, streams): (&Outputs, &Streams),
) -> syn::Result<TokenStream> {
    let connectors: Vec<&Ident> = (inputs.iter())
        .filter_map(|i| i.connector.map(|_| &i.name))
        .collect();
    let values = outputs.outputs.iter();
    let values = (values.filter(|o| !connectors.contains(&&o.method))).map(|o| {
        let (value, output) = (&o.value, hidden("output", &o.method));
        Handle {
            name: &o.method,
            kind: "OutputHandle",
            value: quote!(#value),
            group: o.index.as_ref(),
            make: o.index.as_ref().map_or_else(
                || Make("of", quote!(Model::#output())),
                |_| Make("of_at", quote!(Model::#output)),
            ),
            doc: format!(
                " The value output `{}`: `.to` wires it to inputs.",
                o.method
            ),
        }
    });
    let streams = streams.0.iter();
    let streams = streams.filter(|s| !s.handshake).map(|s| {
        let (field, item) = (&s.field, &s.item);
        let stream = hidden("stream", field);
        Handle {
            name: field,
            kind: "OutputHandle",
            value: quote!(::sim_periph::Stream<#item>),
            group: None,
            make: Make("stream", quote!(Model::#stream())),
            doc: format!(" The stream output `{field}`: `.to` wires it to stream inputs."),
        }
    });
    let methods: Vec<TokenStream> = (inputs.iter().map(|i| input(i, outputs)))
        .chain(values)
        .chain(streams)
        .map(|h| h.method(d))
        .chain(trait_handles(d, items, traits)?)
        .collect();
    if methods.is_empty() {
        return Ok(TokenStream::new());
    }
    let name = &d.name;
    Ok(quote! {
        impl #name {
            #(#methods)*
        }
    })
}

/// The drive type of pin pair `i`: what the value output of its name returns (a compile error without one).
fn drive(i: &Input, outputs: &Outputs) -> TokenStream {
    let output = outputs.outputs.iter().find(|o| o.method == i.name);
    output.map_or_else(
        || {
            let message = format!(
                "the pin pair `{}` has a `pub fn {}` that returns its drive",
                i.name, i.name
            );
            quote!(::core::compile_error!(#message))
        },
        |o| o.value.to_token_stream(),
    )
}

/// The description's members of the pin pairs among `inputs`: their drive types, a list `(K, (L, ()))`
/// (`Description::Drives`), and the ends of every pin element, each of a pin array's (`Description::pin_ends`; the
/// default's none without a pin pair).
///
/// ```text
///  pub sda: Pin<Polled<Level>>
///    ──► ends.push(PinEnds::of((Model::__input_sda(), Model::__output_sda())));
///  pub pin: Each<I, Pin<Polled<Level>>>
///    ──► ends.extend((0..<I as PortIndex>::COUNT)
///            .map(|__i| PinEnds::of((Model::__input_pin(__i), ..))));
/// ```
pub(super) fn pin_members(inputs: &[Input], outputs: &Outputs) -> TokenStream {
    let pins: Vec<&Input> = (inputs.iter())
        .filter(|i| i.connector == Some(Connector::Pin))
        .collect();
    let kinds: Vec<TokenStream> = pins.iter().map(|i| drive(i, outputs)).collect();
    let drives = (kinds.iter().rev()).fold(quote!(()), |rest, kind| quote!((#kind, #rest)));
    let ends = pins.iter().map(|i| element_ends(i));
    let list = (!pins.is_empty()).then(|| {
        quote! {
            fn pin_ends() -> ::std::vec::Vec<::sim_periph::describe::PinEnds> {
                let mut ends = ::std::vec::Vec::new();
                #(#ends)*
                ends
            }
        }
    });
    quote! {
        type Drives = #drives;
        #list
    }
}

/// The statement of `Description::pin_ends` that lists the ends of pin pair `i`, of each element of a pin array.
fn element_ends(i: &Input) -> TokenStream {
    let (input, output) = (entries::name(i), hidden("output", &i.name));
    let of = quote!(::sim_periph::describe::PinEnds::of);
    i.group.as_ref().map_or_else(
        || quote!(ends.push(#of((Model::#input(), Model::#output())));),
        |group| {
            let count = quote!(<#group as ::sim_periph::model::PortIndex>::COUNT);
            let each = quote!(|__i| #of((Model::#input(__i), Model::#output(__i))));
            quote!(ends.extend((0..#count).map(#each));)
        },
    )
}

/// The middleware traits whose implementations give position handles.
const MIDDLEWARE: [&str; 2] = ["MemoryAccessMiddleware", "MemoryAccessMiddlewareMut"];

/// The form of a declared position handle, for the refusal of another.
const FORM: &str = "a position handle is `#[position] pub fn <name>(&self) -> <Position> { <Position>::<Variant> }`";

/// A position handle the model declares in an `impl Model` block (memory-access.md "Positions"), as it declares a
/// value output: `#[position] pub fn usart1_bus(&self) -> BusGate { BusGate::Usart1 }`. The expansion takes it off
/// `Model` and gives the description the handle of its name, which places the variant its body names.
pub(super) struct Declared {
    /// Its other attributes, which go onto the handle.
    attrs: Vec<Attribute>,
    /// Its name, the handle's.
    method: Ident,
    /// The position enum it returns.
    enumeration: Ident,
    /// The variant its body names.
    variant: Ident,
}

impl Declared {
    /// Takes every method marked `#[position]` off the `impl Model` blocks `impls`; an error for one that isn't of
    /// the form [`FORM`].
    pub(super) fn take(impls: &mut [ItemImpl]) -> syn::Result<Vec<Self>> {
        let mut declared = Vec::new();
        for i in impls {
            for item in std::mem::take(&mut i.items) {
                match item {
                    ImplItem::Fn(f) if marked(&f) => declared.push(Self::of(&f)?),
                    other => i.items.push(other),
                }
            }
        }
        Ok(declared)
    }

    /// The handle the method `f` declares; an error where `f` isn't of the form [`FORM`].
    fn of(f: &ImplItemFn) -> syn::Result<Self> {
        let shape = || Error::new_spanned(&f.sig.ident, FORM);
        let [Stmt::Expr(Expr::Path(body), None)] = f.block.stmts.as_slice() else {
            return Err(shape());
        };
        let mut segments = body.path.segments.iter().rev().map(|s| &s.ident);
        let (Some(variant), Some(enumeration)) = (segments.next(), segments.next()) else {
            return Err(shape());
        };
        let (method, vis, sig, block) = (&f.sig.ident, &f.vis, &f.sig, &f.block);
        let (position, attrs): (Vec<Attribute>, Vec<Attribute>) =
            (f.attrs.iter().cloned()).partition(|a| a.path().is_ident("position"));
        let written = quote!(#(#position)* #vis #sig #block).to_string();
        let form =
            quote!(#[position] pub fn #method(&self) -> #enumeration { #enumeration::#variant });
        if written != form.to_string() {
            return Err(shape());
        }
        Ok(Self {
            attrs,
            method: method.clone(),
            enumeration: enumeration.clone(),
            variant: variant.clone(),
        })
    }
}

/// Whether the method `f` is marked `#[position]`.
fn marked(f: &ImplItemFn) -> bool {
    f.attrs.iter().any(|a| a.path().is_ident("position"))
}

/// What a model module gives the handles of its trait implementations besides its items.
pub(super) struct Traits {
    /// Whether an item implements `MasterPorts` for `Model` (the one scan for it, [`is_master`]).
    pub(super) master: bool,
    /// Whether an item implements `Selector` for `Model` (the one scan for it, [`is_selector`]).
    pub(super) selector: bool,
    /// The position handles the model declares, taken off `impl Model` ([`Declared::take`]).
    pub(super) declared: Vec<Declared>,
}

/// The handles the trait implementations among the module's items `items` give the description `d`: the handles of
/// the positions of a memory access middleware (memory-access.md "Positions"), the model's declared handles
/// (`traits.declared`) of a position enum, one per variant, or `middleware()` for `type Position = ()`; and `port(p)`
/// of a master (`traits.master`, `MasterPorts`). A declared handle of no middleware's position enum is refused. A
/// position handle named like another handle of the description is a second method of that name, which doesn't
/// compile.
///
/// ```text
///  impl MemoryAccessMiddlewareMut<Ahb> for Model { type Position = GtzcBus; .. }
///  #[position] pub fn apb1(&self) -> GtzcBus { GtzcBus::Apb1 }
///    ──► pub fn apb1(&self) -> MiddlewareHandle<Gtzc, Ahb>
///  impl MasterPorts for Model { type Port = GpdmaPort; }
///    ──► pub fn port(&self, port: P) -> PortHandle<P>, with P = <Model as MasterPorts>::Port
/// ```
fn trait_handles(d: &Description, items: &[Item], traits: Traits) -> syn::Result<Vec<TokenStream>> {
    let Traits {
        master,
        mut declared,
        ..
    } = traits;
    let mut methods = Vec::new();
    for i in items
        .iter()
        .filter_map(|item| model_impl(item, &MIDDLEWARE))
    {
        methods.extend(positions(d, i, items, &mut declared)?);
    }
    if let Some(stray) = declared.first() {
        return Err(Error::new_spanned(
            &stray.method,
            "a `#[position]` fn returns a variant of the position enum of the model's middleware \
             (`type Position = ()` has the handle `x.middleware()`)",
        ));
    }
    methods.extend(master.then(|| master_port(d)));
    Ok(methods)
}

/// Whether `item` implements `MasterPorts` for `Model`: the module's one scan for it, which feeds the handle
/// `port(p)` ([`trait_handles`]) and the list of master ports ([`master_ports`]).
pub(super) fn is_master(item: &Item) -> bool {
    model_impl(item, &["MasterPorts"]).is_some()
}

/// Whether `item` implements `Selector` for `Model`: the module's one scan for it, which wires the selector
/// (`ModelDef::SELECTOR`, `traits.rs`).
pub(super) fn is_selector(item: &Item) -> bool {
    model_impl(item, &["Selector"]).is_some()
}

/// `item` if it implements one of the traits `names` for `Model`, by the last segment of the trait's path.
fn model_impl<'a>(item: &'a Item, names: &[&str]) -> Option<&'a ItemImpl> {
    let Item::Impl(i) = item else {
        return None;
    };
    let names_one =
        |path: &Path| (path.segments.last()).is_some_and(|s| names.iter().any(|n| s.ident == n));
    let on_model = matches!(&*i.self_ty, Type::Path(p) if p.path.is_ident("Model"));
    (on_model && i.trait_.as_ref().is_some_and(|(path, _)| names_one(path))).then_some(i)
}

/// The position handles of the middleware implementation `i`, whose position enum is among `items` and whose
/// declared handles it takes out of `declared`.
fn positions(
    d: &Description,
    i: &ItemImpl,
    items: &[Item],
    declared: &mut Vec<Declared>,
) -> syn::Result<Vec<TokenStream>> {
    let memory = memory_system(i)?;
    let position = associated(i, "Position").ok_or_else(|| {
        Error::new_spanned(
            &i.self_ty,
            "a middleware names its positions: `type Position = ..;`",
        )
    })?;
    let written =
        (i.items.iter()).any(|m| matches!(m, ImplItem::Fn(f) if f.sig.ident == "response"));
    let response = format_ident!("{}", if written { "Written" } else { "Default" });
    let (vis, name) = (&d.vis, &d.name);
    let (generics, _, where_clause) = i.generics.split_for_impl();
    let handles = places(position, items, declared)?.into_iter().map(|place| {
        let Place {
            attrs,
            method,
            value,
            doc,
        } = place;
        let doc = format!(" The middleware at {doc}: `.with` puts it on the access path.");
        quote! {
            #[doc = #doc]
            #(#attrs)*
            #vis fn #method #generics(&self) -> ::sim_periph::MiddlewareHandle<#name, #memory> #where_clause {
                ::sim_periph::MiddlewareHandle::at(
                    &self.part,
                    #value,
                    ::sim_periph::describe::ResponseStep::#response,
                )
            }
        }
    });
    Ok(handles.collect())
}

/// The memory system `M` of the middleware implementation `i`, its trait's one type argument.
fn memory_system(i: &ItemImpl) -> syn::Result<&Type> {
    let segment = (i.trait_.as_ref()).and_then(|(path, _)| path.segments.last());
    let argument = segment.and_then(|s| match &s.arguments {
        PathArguments::AngleBracketed(a) => a.args.first(),
        PathArguments::None | PathArguments::Parenthesized(_) => None,
    });
    match argument {
        Some(GenericArgument::Type(memory)) => Ok(memory),
        _ => Err(Error::new_spanned(
            &i.self_ty,
            "a middleware names its memory system: `MemoryAccessMiddleware<M>`",
        )),
    }
}

/// The type the implementation `i` gives its associated type `name`.
fn associated<'a>(i: &'a ItemImpl, name: &str) -> Option<&'a Type> {
    i.items.iter().find_map(|m| match m {
        ImplItem::Type(t) if t.ident == name => Some(&t.ty),
        _ => None,
    })
}

/// One position handle: the attributes the model gave it, its method's name, the position's value, and the place
/// for its doc line.
struct Place {
    attrs: Vec<Attribute>,
    method: Ident,
    value: TokenStream,
    doc: String,
}

/// The handles of the position type `position`: `middleware` for `()`, and for an enum among `items` the declared
/// handles of its variants, taken out of `declared`; an error for a variant without a handle or with two.
fn places(
    position: &Type,
    items: &[Item],
    declared: &mut Vec<Declared>,
) -> syn::Result<Vec<Place>> {
    if let Type::Tuple(unit) = position
        && unit.elems.is_empty()
    {
        return Ok(vec![Place {
            attrs: Vec::new(),
            method: Ident::new("middleware", unit.paren_token.span.join()),
            value: quote!(()),
            doc: "its one position".to_owned(),
        }]);
    }
    let named = match position {
        Type::Path(p) => p.path.get_ident(),
        _ => None,
    };
    let enumeration = named.and_then(|n| {
        items.iter().find_map(|item| match item {
            Item::Enum(e) if e.ident == *n => Some(e),
            _ => None,
        })
    });
    let e = enumeration.ok_or_else(|| {
        Error::new_spanned(
            position,
            "a position is `()` or a `#[derive(PortIndex)]` enum of the model module",
        )
    })?;
    let mine: Vec<Declared> = declared
        .extract_if(.., |p| p.enumeration == e.ident)
        .collect();
    one_each(e, &mine)?;
    Ok((mine.into_iter())
        .map(|p| {
            let (enumeration, variant) = (p.enumeration, p.variant);
            Place {
                attrs: p.attrs,
                method: p.method,
                value: quote!(#enumeration::#variant),
                doc: format!("position `{variant}`"),
            }
        })
        .collect())
}

/// Checks that each variant of the position enum `e` has exactly one handle among `declared`.
fn one_each(e: &ItemEnum, declared: &[Declared]) -> syn::Result<()> {
    let enumeration = &e.ident;
    for v in &e.variants {
        let variant = &v.ident;
        let mut handles = declared.iter().filter(|p| p.variant == *variant);
        let first = handles.next().ok_or_else(|| {
            let message = format!(
                "the position `{variant}` has its handle: \
                 `#[position] pub fn <name>(&self) -> {enumeration} {{ {enumeration}::{variant} }}`"
            );
            Error::new_spanned(variant, message)
        })?;
        if let Some(second) = handles.next() {
            let message = format!(
                "the position `{variant}` has one handle: `{}` is its first",
                first.method
            );
            return Err(Error::new_spanned(&second.method, message));
        }
    }
    Ok(())
}

/// The handle `port(p)` of a master's port.
fn master_port(d: &Description) -> TokenStream {
    let vis = &d.vis;
    let port = quote!(<Model as ::sim_periph::middleware::MasterPorts>::Port);
    quote! {
        #[doc = " The master port `port`: `m.port(&handle)` gives its `MasterPort` in the built machine."]
        #vis fn port(&self, port: #port) -> ::sim_periph::PortHandle<#port> {
            ::sim_periph::PortHandle::of::<Self>(&self.part, port)
        }
    }
}

/// The `ModelDef` member that lists the master ports of a model whose module implements `MasterPorts` (`master`,
/// [`is_master`]), so the machine build knows every port, attached or not; nothing for a model that is no master.
pub(super) fn master_ports(master: bool) -> TokenStream {
    if !master {
        return TokenStream::new();
    }
    let port = quote!(<Model as ::sim_periph::middleware::MasterPorts>::Port);
    quote! {
        fn master_ports() -> ::std::vec::Vec<&'static str> {
            (0..<#port as ::sim_periph::model::PortIndex>::COUNT)
                .filter_map(<#port as ::sim_periph::model::PortIndex>::from_index)
                .map(::sim_periph::model::PortIndex::name)
                .collect()
        }
    }
}

#[cfg(test)]
#[path = "handles_tests.rs"]
mod tests;
