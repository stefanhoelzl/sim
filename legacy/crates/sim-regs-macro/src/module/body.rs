//! `Model`'s struct, constructor, and reset (model.md "Cells" and "Reset").
//!
//! The parameters become read-only fields (`Param<T>`), each cell keeps its field with its attributes taken off,
//! and the register block joins as the hidden field `__regs`. `#[default(expr)]` on a cell gives its reset value,
//! where `expr` reads a parameter as `*self.<param>`; without it the reset value is `T::default()`. The generated
//! `__reset_cells(kind)` writes each cell not marked `#[survives(kind)]` to its reset value through the tracked
//! path, and the register fields through the block (their survivals come from the register list); `self.reset()`
//! (one kind) or `self.reset(kind)` calls it. The first-access marks of the `unmodeled` registers' elements are the
//! hidden array cell `__unmodeled` ([`super::bus`]): the visit and the snapshot hold it, and no reset writes it, so a
//! register already warned about stays warned, as a Default Stub's (peripheral-model.md "Default stub"). A port is
//! a `pub` field in the source (ports.md "Ports at a glance"), and a port without `pub` doesn't compile; the
//! expanded `Model` lies in the hidden module `__model` with `pub(super)` fields, so only the model's module reaches
//! them, and the description's handles reach the ports ([`super::handles`]). An input's cell (the delivered value of
//! a `Sampled`, the source's value of a `Polled`) is visited with the cells; its `#[sampled(..)]` goes to the port
//! table ([`super::ports`]).
//!
//! A noted input (`#[noted]` on a `Polled<V>` or an `Each<I, Polled<V>>`, hidden until the handshake rebuild and
//! the agreed polled change reads replace it) becomes its noted store, `NotedLines<V>` with one line per port,
//! visited whole; `#[sampled(clock = <expr>)]` on it names the clock whose next edge wakes the model. The type the
//! source wrote stays named in an unnamed constant, so its imports (`Each`, `Polled`) stay in use.

use proc_macro2::TokenStream;
use quote::{ToTokens, quote};
use syn::punctuated::Punctuated;
use syn::visit_mut::VisitMut;
use syn::{
    Attribute, Error, Expr, Fields, GenericArgument, Ident, ItemStruct, PathArguments, Token, Type,
};

use super::describe::Description;
use super::fields::Regs;
use super::list::List;
use super::ports::{Connector, Input, Sampling};
use super::private;

/// What a field of `Model` is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// `State<T>` (`Some` value type) or `Each<I, State<T>>`: a cell with a reset value.
    State,
    /// `Stamp`: a cell whose reset clears it.
    Stamp,
    /// A port, or the kept framework field `Deferral`: the runtime resets it.
    Port,
}

/// The last segment of a type's path and its generic arguments.
pub(super) fn segment(ty: &Type) -> Option<(&Ident, Vec<&Type>)> {
    let Type::Path(p) = ty else { return None };
    // A type path has a segment.
    let last = &p.path.segments[p.path.segments.len() - 1];
    let args = match &last.arguments {
        PathArguments::AngleBracketed(a) => a
            .args
            .iter()
            .filter_map(|g| match g {
                GenericArgument::Type(t) => Some(t),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };
    Some((&last.ident, args))
}

/// The port types, which `Model` holds as they are (ports.md "Ports at a glance").
const PORTS: [&str; 6] = [
    "Sampled",
    "Polled",
    "Stream",
    "Requester",
    "Handshake",
    "Pin",
];

/// The kept framework fields, which `Model` holds as they are and which are no ports: a deferred writer's
/// `Deferral`.
const KEPT: [&str; 1] = ["Deferral"];

/// Whether the port type `name` is an input the port table lists: `Sampled` or `Polled`.
fn is_input(name: &Ident) -> bool {
    name == "Sampled" || name == "Polled"
}

/// Whether a field whose type's last segment is `name` with the arguments `args` is a port (ports.md "Ports at a
/// glance"): an input, a stream output, a connector, a pin, or an `Each` of them; a kept framework field
/// ([`KEPT`]) is none.
fn is_port(name: &Ident, args: &[&Type]) -> bool {
    let port = match args {
        [_, port] if name == "Each" => segment(port).map(|(inner, _)| inner),
        _ => Some(name),
    };
    port.is_some_and(|p| PORTS.iter().any(|k| p == k))
}

/// The visit of cell `c` through `&mut self` where `mutable` (the visit), else `&self` (the save): an array cell by
/// its own form, an `Each` of cells element by element in index order, an input by its cell, a stream output whole,
/// a deferred writer's `Deferral` field as its own visit; none for another port.
fn visit_of(c: &Cell, mutable: bool) -> Option<TokenStream> {
    let name = &c.name;
    let this = if mutable {
        quote!(&mut self)
    } else {
        quote!(&self)
    };
    let place = quote!(#this.#name);
    match c.kind {
        Kind::Port if c.input.as_ref().is_some_and(InputShape::is_handshake_group) => {
            let visit = if mutable { quote!(visit) } else { quote!(read) };
            Some(quote!(self.#name.#visit(v);))
        }
        Kind::Port if c.noted => Some(quote!(v.noted(#place);)),
        Kind::Port if is_stream(&c.ty) => Some(quote!(v.stream(#place);)),
        Kind::Port if is_deferral(&c.ty) => Some(quote!(v.deferral(#place);)),
        Kind::Port => input_visit(c, mutable),
        Kind::Stamp => Some(quote!(v.stamp(#place);)),
        Kind::State => {
            if let Some((outer, args)) = segment(&c.ty)
                && outer == "Each"
                && let [index, cell] = args.as_slice()
            {
                let visit = cell_visit(cell, &quote!(#place[__i]));
                let index = quote!(<#index as ::sim_periph::model::PortIndex>);
                return Some(quote! {
                    for __i in (0..#index::COUNT).filter_map(#index::from_index) { #visit }
                });
            }
            Some(cell_visit(&c.ty, &place))
        }
    }
}

/// Whether `ty` is a stream output, `Stream<T>`.
fn is_stream(ty: &Type) -> bool {
    segment(ty).is_some_and(|(name, _)| name == "Stream")
}

/// Whether `ty` is a deferred writer's field, `Deferral`.
fn is_deferral(ty: &Type) -> bool {
    segment(ty).is_some_and(|(name, _)| name == "Deferral")
}

/// The visit of the cell of input `c` (each port's of a group, in index order), where `mutable` (the visit) through
/// `v.sampled(..)` for a sampled port (the placement gives it its identity) and `cell()` for a polled one, and
/// through `cell_ref()` else (the save): the delivered value of a sampled port, the source's value of a polled one, a
/// requester's acknowledges whole, a handshake's sampled request and acknowledge stream (a connector's own `visit`
/// and `read`); none for any other port.
fn input_visit(c: &Cell, mutable: bool) -> Option<TokenStream> {
    let name = &c.name;
    let input = c.input.as_ref()?;
    let sampled = input.sampled;
    match (&input.group, input.connector) {
        (_, Some(Connector::Requester)) if mutable => Some(quote!(self.#name.acks_mut().visit(v);)),
        (_, Some(Connector::Handshake)) if mutable => Some(quote!(self.#name.visit(v);)),
        (group, Some(Connector::Pin)) => Some(pin_visit(name, group.as_ref(), (mutable, sampled))),
        (_, Some(_)) => Some(quote!(self.#name.read(v);)),
        (Some(index), _) => {
            let index = quote!(<#index as ::sim_periph::model::PortIndex>);
            let port = port_visit(&quote!(self.#name[__i]), (mutable, sampled));
            Some(quote! {
                for __i in (0..#index::COUNT).filter_map(#index::from_index) {
                    #port
                }
            })
        }
        (None, _) => Some(port_visit(&quote!(self.#name), (mutable, sampled))),
    }
}

/// The visit of the cell of the input port at `place`, as [`input_visit`] says: `(mutable, sampled)`.
fn port_visit(place: &TokenStream, (mutable, sampled): (bool, bool)) -> TokenStream {
    match (mutable, sampled) {
        (true, true) => quote!(v.sampled(&mut #place);),
        (true, false) => quote!(v.cell(#place.cell());),
        (false, _) => quote!(v.cell(#place.cell_ref());),
    }
}

/// The visit of the level cell and the cell of the resolution of pin pair `name` (each port's of a group `group`, in
/// index order): where `mutable`, its input half through `v.sampled(input_mut())` if `sampled`, else
/// `input_mut().cell()`, and `resolved_mut()`; else `input().cell_ref()` and `resolved_ref()`.
fn pin_visit(name: &Ident, group: Option<&Type>, (mutable, sampled): (bool, bool)) -> TokenStream {
    let visit = |place: TokenStream| {
        let half = match (mutable, sampled) {
            (true, true) => quote!(v.sampled(#place.input_mut());),
            (true, false) => quote!(v.cell(#place.input_mut().cell());),
            (false, _) => quote!(v.cell(#place.input().cell_ref());),
        };
        let resolved = if mutable {
            quote!(v.cell(#place.resolved_mut());)
        } else {
            quote!(v.cell(#place.resolved_ref());)
        };
        quote!(#half #resolved)
    };
    group.map_or_else(
        || visit(quote!(self.#name)),
        |index| {
            let index = quote!(<#index as ::sim_periph::model::PortIndex>);
            let port = visit(quote!(self.#name[__i]));
            quote! {
                for __i in (0..#index::COUNT).filter_map(#index::from_index) {
                    #port
                }
            }
        },
    )
}

/// The visit of the `State` cell of type `ty` at `place`: an array cell (`State<[T; N]>`) by its own form.
fn cell_visit(ty: &Type, place: &TokenStream) -> TokenStream {
    if segment(ty).is_some_and(|(_, args)| matches!(args.first(), Some(Type::Array(_)))) {
        quote!(v.array(#place);)
    } else {
        quote!(v.cell(#place);)
    }
}

fn kind(ty: &Type) -> Option<Kind> {
    let (name, args) = segment(ty)?;
    match name.to_string().as_str() {
        "State" => Some(Kind::State),
        "Stamp" => Some(Kind::Stamp),
        "Each" => match args.get(1).and_then(|t| segment(t)) {
            Some((inner, _)) if inner == "State" => Some(Kind::State),
            Some((inner, _)) if PORTS.iter().any(|k| inner == k) => Some(Kind::Port),
            _ => None,
        },
        other if PORTS.contains(&other) || KEPT.contains(&other) => Some(Kind::Port),
        _ => None,
    }
}

/// One field of `Model`.
struct Cell {
    attrs: Vec<Attribute>,
    name: Ident,
    ty: Type,
    kind: Kind,
    default: Option<Expr>,
    survives: Vec<Ident>,
    /// The shape of an input.
    input: Option<InputShape>,
    /// A noted input (`#[noted]`): its field is the input's noted store.
    noted: bool,
    /// The `#[sampled(..)]` of a sampled input, until the port table takes it.
    sampling: Option<Sampling>,
}

impl Cell {
    /// The type of a noted input's store (`NotedLines<V>`, one line per port) and the store at its start, every line
    /// at `V`'s default; `None` for any other field.
    fn noted_store(&self) -> Option<(TokenStream, TokenStream)> {
        let input = self.input.as_ref().filter(|_| self.noted)?;
        let value = &input.value;
        if let (Some(index), true) = (&input.group, input.is_handshake_group()) {
            return Some((
                quote!(::sim_periph::model::NotedHandshake<#index, #value>),
                quote!(::core::default::Default::default()),
            ));
        }
        let lines = input.group.as_ref().map_or_else(
            || quote!(1),
            |i| quote!(<#i as ::sim_periph::model::PortIndex>::COUNT),
        );
        let store = quote!(::sim_periph::model::noted::NotedLines);
        Some((
            quote!(#store<#value>),
            quote!(#store::new(#lines, &::core::default::Default::default())),
        ))
    }
}

/// A stream output of `Model`: its position among the streams, the field, the item type, whether it is the
/// acknowledge stream of a `Handshake<R>` field (else a `Stream<T>` field), and the index type `I` of a request
/// group `Each<I, Handshake<R>>`, whose acknowledges are a group of streams, one port per index.
pub(super) struct StreamField {
    pub(super) position: u16,
    pub(super) field: Ident,
    pub(super) item: Type,
    pub(super) handshake: bool,
    pub(super) group: Option<Type>,
}

/// What the port table needs of an input field's type.
#[derive(Clone)]
struct InputShape {
    /// `Sampled` (else `Polled`).
    sampled: bool,
    /// The index type `I` of an `Each<I, _>`.
    group: Option<Type>,
    /// The value type `V`.
    value: Type,
    /// The connector whose input half the input is (`Requester<R>`, `Handshake<R>`).
    connector: Option<Connector>,
}

impl InputShape {
    /// Whether it is the request half of a DMA's request group, `Each<I, Handshake<R>>`: noted, not sampled
    /// (until the handshake rebuild), its field a `NotedHandshake<I, R>`.
    fn is_handshake_group(&self) -> bool {
        self.connector == Some(Connector::Handshake) && self.group.is_some()
    }

    /// Whether the connector half is noted without `#[noted]`: a requester's acknowledges or a request group.
    fn noted_connector(&self) -> bool {
        self.connector == Some(Connector::Requester) || self.is_handshake_group()
    }
}

/// `Model`, with the description it is created from and its registers.
pub(super) struct Model<'a> {
    attrs: &'a [Attribute],
    description: &'a Description,
    reset: Option<&'a Ident>,
    cells: Vec<Cell>,
    pub(super) regs: Regs,
    /// The slots type of the hidden field `__anchors` of a model with `#[continuous]` methods.
    pub(super) anchors: Option<Ident>,
}

impl<'a> Model<'a> {
    /// `Model` of the struct `item`, the description `description`, the reset-kind enum `reset`, and the register
    /// list `list`, with its inputs for the port table ([`Model::inputs`]) and its stream outputs
    /// ([`Model::streams`]).
    pub(super) fn of(
        item: &'a ItemStruct,
        description: &'a Description,
        reset: Option<&'a Ident>,
        list: &List,
    ) -> syn::Result<(Self, Vec<Input>, Vec<StreamField>)> {
        if !item.generics.params.is_empty() {
            return Err(Error::new_spanned(
                &item.generics,
                "`Model` has no generics",
            ));
        }
        let fields = match &item.fields {
            Fields::Named(named) => named
                .named
                .iter()
                .filter_map(|f| f.ident.clone().map(|name| (name, f)))
                .collect(),
            Fields::Unit => Vec::new(),
            Fields::Unnamed(_) => {
                return Err(Error::new_spanned(&item.fields, "`Model` has named fields"));
            }
        };
        let cells = fields
            .into_iter()
            .map(|f| cell(f, reset.is_some()))
            .collect::<syn::Result<Vec<_>>>()?;
        if let Some(clash) = cells
            .iter()
            .find(|c| description.params.iter().any(|p| p.name == c.name))
        {
            return Err(Error::new(
                clash.name.span(),
                "a field of `Model` has the name of a parameter",
            ));
        }
        let mut model = Self {
            attrs: &item.attrs,
            description,
            reset,
            cells,
            regs: Regs::of(list, description, reset.is_some())?,
            anchors: None,
        };
        let inputs = model.inputs();
        let streams = model.streams();
        inputs.and_then(|inputs| streams.map(|streams| (model, inputs, streams)))
    }

    /// The sampled inputs among the inputs of `Model`: each with its index in the port table, its name, the type of
    /// its sampled field (a `Handshake<R>`'s and a `Pin<Sampled<V>>`'s is `Sampled<V>`), and the accessor of a
    /// connector's sampled half (`req_mut`, `input_mut`).
    pub(super) fn sampled(&self) -> Vec<(usize, &Ident, Type, Option<Ident>)> {
        let inputs = (self.cells.iter())
            .filter_map(|c| Some((c, c.input.as_ref()?)))
            .enumerate();
        let sampled = inputs
            .filter(|(_, (_, i))| i.sampled)
            .map(|(index, (c, i))| {
                let half = i.connector.map(Connector::sampled_half);
                let value = &i.value;
                let ty = if half.is_some() {
                    syn::parse_quote!(::sim_periph::Sampled<#value>)
                } else {
                    c.ty.clone()
                };
                (index, &c.name, ty, half)
            });
        sampled.collect()
    }

    /// The `Deferral` field of a deferred writer, if `Model` has one.
    pub(super) fn deferral(&self) -> Option<Ident> {
        (self.cells.iter())
            .find(|c| is_deferral(&c.ty))
            .map(|c| c.name.clone())
    }

    /// The stream outputs of `Model` in declaration order: its `Stream<T>` fields, each with its item type, and the
    /// acknowledge stream of each `Handshake<R>`, the connector's output half, and the acknowledges of each request
    /// group `Each<I, Handshake<R>>`, a group of `Stream<Ack>`; an error past 65536 streams.
    fn streams(&self) -> syn::Result<Vec<StreamField>> {
        let ack = || syn::parse_quote!(::sim_periph::model::Ack);
        let streams = self.cells.iter().filter_map(|c| {
            if let Some(index) = (c.input.as_ref())
                .filter(|i| i.is_handshake_group())
                .and_then(|i| i.group.clone())
            {
                return Some((c, ack(), true, Some(index)));
            }
            match segment(&c.ty) {
                Some((outer, args)) if outer == "Stream" => {
                    args.first().map(|item| (c, (*item).clone(), false, None))
                }
                Some((outer, _)) if outer == "Handshake" => Some((c, ack(), true, None)),
                _ => None,
            }
        });
        let fields = streams.enumerate().map(|(n, (c, item, handshake, group))| {
            super::position(n, c.name.span(), "streams").map(|position| StreamField {
                position,
                field: c.name.clone(),
                item,
                handshake,
                group,
            })
        });
        fields.collect()
    }

    /// The inputs of `Model` for the port table, in declaration order, each with its sampling (taken from the
    /// fields); an error past 65536 inputs.
    fn inputs(&mut self) -> syn::Result<Vec<Input>> {
        let cells = (self.cells.iter_mut()).filter_map(|c| Some((c.input.clone()?, c)));
        let inputs = cells.enumerate().map(|(n, (shape, c))| {
            super::position(n, c.name.span(), "inputs").map(|index| Input {
                index,
                name: c.name.clone(),
                sampled: shape.sampled,
                noted: c.noted || shape.connector == Some(Connector::Requester),
                group: shape.group,
                value: shape.value,
                sampling: c.sampling.take(),
                survives: c.survives.clone(),
                connector: shape.connector,
            })
        });
        inputs.collect()
    }

    pub(super) fn generate(&self) -> TokenStream {
        let p = private();
        let attrs = self.attrs;
        let params = self.description.params.iter().map(|q| {
            let (name, ty) = (&q.name, &q.ty);
            quote!(pub(super) #name: #p::Param<#ty>,)
        });
        let cells = self.cells.iter().map(|c| {
            let Cell {
                attrs, name, ty, ..
            } = c;
            let ty = c
                .noted_store()
                .map_or_else(|| quote!(#ty), |(store, _)| store);
            quote!(#(#attrs)* pub(super) #name: #ty,)
        });
        let block = self.regs.block_name();
        let create = self.create();
        let reset = self.reset();
        let visit = self.visit();
        let anchors = (self.anchors.as_ref()).map(|slots| quote!(pub(super) __anchors: #slots,));
        let marks = self.regs.unmodeled();
        let unmodeled = (marks > 0)
            .then(|| quote!(pub(super) __unmodeled: ::sim_periph::State<[bool; #marks]>,));
        let doc = (!attrs.iter().any(|a| a.path().is_ident("doc")))
            .then(|| quote!(#[doc = " The model, created by the framework from its description."]));
        let written = self.cells.iter().filter(|c| c.noted).map(|c| {
            let ty = &c.ty;
            quote!(const _: ::core::marker::PhantomData<#ty> = ::core::marker::PhantomData;)
        });
        // The model in a module of its own (model.md "The model module"): its description names it as its associated
        // type, so the type is `pub`, but the module is private and the module of the model imports it privately, so
        // `Model` and its cells are reachable only from the model's module and its children.
        quote! {
            #[doc(hidden)]
            mod __model {
                use super::*;

                #(#attrs)*
                #doc
                pub struct Model {
                    #(#params)*
                    #(#cells)*
                    pub(super) __regs: #block,
                    pub(super) __reset: ::sim_periph::model::ResetRequest,
                    #anchors
                    #unmodeled
                }
            }
            use __model::Model;

            #(#written)*

            impl ::core::fmt::Debug for Model {
                fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                    f.debug_struct("Model").finish_non_exhaustive()
                }
            }

            #create
            #reset
            #visit
        }
    }

    /// `__visit_cells(v)` and `__save_cells(v)`: each cell in declaration order (an array cell by its own form),
    /// then the register fields; one list, so a save and a restore visit the same cells in the same order.
    fn visit(&self) -> TokenStream {
        let visits = |mutable: bool| {
            let cells: Vec<TokenStream> = self
                .cells
                .iter()
                .filter_map(|c| visit_of(c, mutable))
                .collect();
            let this = if mutable {
                quote!(&mut self)
            } else {
                quote!(&self)
            };
            let fields = (!self.regs.is_empty()).then(|| quote!(v.fields(#this.__regs);));
            let marks = (self.regs.unmodeled() > 0).then(|| quote!(v.array(#this.__unmodeled);));
            let anchors = (self.anchors.is_some()).then(|| quote!(v.anchors(#this.__anchors);));
            quote!(#(#cells)* #marks #fields #anchors)
        };
        let (visit, save) = (visits(true), visits(false));
        quote! {
            impl Model {
                /// Visits every cell in declaration order, then the register fields, then the anchors.
                #[doc(hidden)]
                fn __visit_cells<V: ::sim_periph::model::ModelCellVisitor>(&mut self, v: &mut V) {
                    let _ = &v;
                    #visit
                }

                /// Reads every cell in the order of `__visit_cells`.
                #[doc(hidden)]
                fn __save_cells<V: ::sim_periph::model::CellReader>(&self, v: &mut V) {
                    let _ = &v;
                    #save
                }
            }
        }
    }

    /// `Model::__create(params)`: the parameters copied, every cell at its reset value.
    fn create(&self) -> TokenStream {
        let p = private();
        let params_ty = self.description.params_name();
        let names: Vec<&Ident> = self.description.params.iter().map(|q| &q.name).collect();
        let cells = self.cells.iter().map(|c| {
            let name = &c.name;
            let value = self.value(c, &|q| quote!(&#q));
            if let Some((_, store)) = c.noted_store() {
                quote!(let #name = #store;)
            } else if c.kind == Kind::Port {
                quote!(let #name = ::core::default::Default::default();)
            } else {
                quote!(let #name = #p::CellInit::init(#value);)
            }
        });
        let all = names
            .iter()
            .copied()
            .chain(self.cells.iter().map(|c| &c.name));
        let block = self.regs.block_name();
        let anchors = (self.anchors.is_some())
            .then(|| quote!(, __anchors: ::core::default::Default::default()));
        let marks = self.regs.unmodeled();
        let unmodeled =
            (marks > 0).then(|| quote!(, __unmodeled: ::sim_periph::State::new([false; #marks])));
        let reset = quote!(::core::default::Default::default());
        let model =
            quote!(Self { #(#all,)* __regs: #block::new(), __reset: #reset #anchors #unmodeled });
        let absent = self.regs.init_words(&quote!(model));
        let model = if absent.is_empty() {
            model
        } else {
            quote!({
                let mut model = #model;
                #absent
                model
            })
        };
        quote! {
            impl Model {
                /// The model of the description with the parameters `params`, every cell at its reset value and
                /// the fields its parameters rule out 0.
                #[doc(hidden)]
                fn __create(params: &#params_ty) -> Self {
                    #(let #names = #p::Param::new(::core::clone::Clone::clone(&params.#names));)*
                    #(#cells)*
                    #model
                }
            }
        }
    }

    /// The reset value of cell `c`, its parameters read through `param` (`&name` in the constructor).
    fn value(&self, c: &Cell, param: &dyn Fn(&Ident) -> TokenStream) -> TokenStream {
        if c.kind == Kind::Stamp {
            return quote!(());
        }
        let Some(expr) = &c.default else {
            return quote!(::core::default::Default::default());
        };
        let mut expr = expr.clone();
        let mut reads = ParamReads::new(self.description);
        reads.visit_expr_mut(&mut expr);
        let binds = reads.read.iter().map(|name| {
            let read = param(name);
            quote!(let #name = #read;)
        });
        quote!({ #(#binds)* #expr })
    }

    /// `__reset_cells(kind)` and the public `reset`.
    fn reset(&self) -> TokenStream {
        let p = private();
        let kind_ty = self
            .reset
            .map_or_else(|| quote!(()), ToTokens::to_token_stream);
        let cells = self.cells.iter().filter(|c| c.kind != Kind::Port).map(|c| {
            let name = &c.name;
            let value = self.value(c, &|q| quote!(&self.#q));
            let write = quote!(#p::CellInit::reset(&mut self.#name, #value););
            match (self.reset, c.survives.as_slice()) {
                (Some(ty), kinds) if !kinds.is_empty() => {
                    quote!(if !::core::matches!(kind, #(#ty::#kinds)|*) { #write })
                }
                _ => write,
            }
        });
        let regs = self.regs.reset(self.reset);
        let reads_kind = (self.cells.iter())
            .any(|c| c.kind != Kind::Port && !c.survives.is_empty())
            || self.regs.survives();
        let kind = if reads_kind {
            quote!(kind)
        } else {
            quote!(_kind)
        };
        let public = match self.reset {
            None => quote! {
                /// Resets the model: every cell to its reset value and every `#[continuous]` method restarted, at
                /// once; after the action every input joins its source again. A lazy pin is resolved first, so it
                /// keeps the drive before the reset as its last resolution.
                pub fn reset(&mut self) {
                    #p::resolve_lone_pins(self);
                    self.__reset_cells(());
                    #p::restart_anchors(self, ());
                    self.__reset.request(());
                }
            },
            Some(ty) => quote! {
                /// Resets the model for the reset kind `kind`: every cell and `#[continuous]` method not marked to
                /// survive it to its reset value or restarted, at once; after the action every input not marked
                /// to survive it joins its source again. A lazy pin is resolved first, so it keeps the drive before
                /// the reset as its last resolution.
                pub fn reset(&mut self, kind: #ty) {
                    #p::resolve_lone_pins(self);
                    self.__reset_cells(kind);
                    #p::restart_anchors(self, kind);
                    self.__reset.request(kind);
                }
            },
        };
        quote! {
            impl Model {
                /// Writes every cell not marked to survive `kind` to its reset value, through the tracked path.
                #[doc(hidden)]
                fn __reset_cells(&mut self, #kind: #kind_ty) {
                    #(#cells)*
                    #regs
                }

                #public
            }
        }
    }
}

/// Where `#[sampled(..)]` goes.
const SAMPLED_PLACE: &str = "`#[sampled(..)]` goes on a sampled input (`Sampled<T>`, `Each<I, Sampled<T>>`, \
     `Handshake<R>`), or as the wake clock `#[sampled(clock = <expr>)]` on a noted one or a `Requester<R>`";

/// The error where a `survives` names a reset kind in a model with one kind only: on a cell, a `#[continuous]`
/// method, or in the register list.
pub(super) const ONE_KIND_ONLY: &str =
    "`survives` names a reset kind: the model has one kind only (no `#[derive(ResetKind)]` enum)";

/// The kinds of `#[survives(kind, ..)]` `attr`, in a model with reset kinds where `kinds`; an error without them.
pub(super) fn survives(attr: &Attribute, kinds: bool) -> syn::Result<Vec<Ident>> {
    if !kinds {
        return Err(Error::new_spanned(attr, ONE_KIND_ONLY));
    }
    let list = attr.parse_args_with(Punctuated::<Ident, Token![,]>::parse_terminated)?;
    Ok(list.into_iter().collect())
}

/// The framework's attributes on a field of `Model`, taken off; the others stay.
#[derive(Default)]
struct FieldAttrs<'a> {
    default: Option<Expr>,
    survives: Vec<Ident>,
    sampling: Option<(&'a Attribute, Sampling)>,
    noted: Option<&'a Attribute>,
    kept: Vec<Attribute>,
}

impl<'a> FieldAttrs<'a> {
    /// The attributes of `field`, in a model with reset kinds where `kinds`; an error for one that is repeated,
    /// malformed, or `#[survives]` without reset kinds.
    fn of(field: &'a syn::Field, kinds: bool) -> syn::Result<Self> {
        let mut attrs = Self::default();
        for attr in &field.attrs {
            attrs.take(attr, kinds)?;
        }
        Ok(attrs)
    }

    /// Takes `attr`: a framework attribute into its place, any other into the kept ones.
    fn take(&mut self, attr: &'a Attribute, kinds: bool) -> syn::Result<()> {
        let once = |taken: bool, what: &str| {
            let repeated = || Error::new_spanned(attr, format!("a field has one `#[{what}]`"));
            (!taken).then_some(()).ok_or_else(repeated)
        };
        if attr.path().is_ident("sampled") {
            once(self.sampling.is_some(), "sampled")?;
            self.sampling = Some((attr, Sampling::parse(attr)?));
        } else if attr.path().is_ident("noted") {
            once(self.noted.is_some(), "noted")?;
            attr.meta.require_path_only()?;
            self.noted = Some(attr);
        } else if attr.path().is_ident("default") {
            once(self.default.is_some(), "default")?;
            self.default = Some(attr.parse_args::<Expr>()?);
        } else if attr.path().is_ident("survives") {
            self.survives.extend(survives(attr, kinds)?);
        } else {
            self.kept.push(attr.clone());
        }
        Ok(())
    }

    /// An error where an attribute doesn't fit the field of kind `kind` with the input shape `input`: `#[noted]` off
    /// a polled input, `#[sampled]` off a sampled input or a noted one's wake clock, `#[survives]` on a port that is
    /// no input, `#[default]` off a `State` cell.
    fn check(&self, kind: Kind, input: Option<&InputShape>, ty: &Type) -> syn::Result<()> {
        if let Some(noted) = self.noted
            && input.is_none_or(|i| i.sampled || i.connector.is_some())
        {
            return Err(Error::new_spanned(
                noted,
                "`#[noted]` goes on a polled input (`Polled<T>`, `Each<I, Polled<T>>`)",
            ));
        }
        if let Some((attr, sampling)) = &self.sampling {
            let noted = input.is_some_and(InputShape::noted_connector);
            let fits = if self.noted.is_some() || noted {
                sampling.is_wake()
            } else {
                input.is_some_and(|i| i.sampled)
            };
            if !fits {
                return Err(Error::new_spanned(attr, SAMPLED_PLACE));
            }
        }
        if !self.survives.is_empty() && kind == Kind::Port && input.is_none() {
            return Err(Error::new_spanned(
                ty,
                "`#[survives]` on a port goes on an input (`Sampled`, `Polled`, or an `Each` of either)",
            ));
        }
        if self.default.is_some() && kind != Kind::State {
            return Err(Error::new_spanned(
                ty,
                "`#[default]` gives a `State` cell its reset value",
            ));
        }
        Ok(())
    }
}

/// A field of `Model` as a cell: the framework's attributes taken off; an error for a port that isn't `pub`.
fn cell((name, field): (Ident, &syn::Field), kinds: bool) -> syn::Result<Cell> {
    let kind = kind(&field.ty).ok_or_else(|| {
        Error::new_spanned(
            &field.ty,
            "a field of `Model` is a cell (`State<T>`, `Stamp`, `Each<I, State<T>>`) or a port",
        )
    })?;
    let port = segment(&field.ty).is_some_and(|(name, args)| is_port(name, &args));
    if port && !matches!(field.vis, syn::Visibility::Public(_)) {
        return Err(Error::new(
            name.span(),
            "a port is a `pub` field of `Model`: write `pub` before its name",
        ));
    }
    let input = segment(&field.ty).and_then(|(outer, args)| input_shape(outer, &args));
    no_port_array(&field.ty, input.as_ref())?;
    let attrs = FieldAttrs::of(field, kinds)?;
    attrs.check(kind, input.as_ref(), &field.ty)?;
    Ok(Cell {
        attrs: attrs.kept,
        name,
        ty: field.ty.clone(),
        kind,
        default: attrs.default,
        survives: attrs.survives,
        noted: attrs.noted.is_some() || input.as_ref().is_some_and(InputShape::is_handshake_group),
        input,
        sampling: attrs.sampling.map(|(_, s)| s),
    })
}

/// The shape of an input field whose type's last segment is `outer` with the arguments `args` (`Sampled<V>`,
/// `Polled<V>`, a connector `Requester<R>` or `Handshake<R>`, or an `Each<I, _>` of one), `None` for any other field.
fn input_shape(outer: &Ident, args: &[&Type]) -> Option<InputShape> {
    let inner = args.get(1).and_then(|port| segment(port));
    let (group, (kind, args)) = match (args, inner) {
        ([index, _], Some(inner)) if outer == "Each" => (Some((*index).clone()), inner),
        _ => (None, (outer, args.to_vec())),
    };
    let (connector, (kind, args)) = if kind == "Pin" {
        (Some(Connector::Pin), segment(args.first()?)?)
    } else {
        (connector(kind), (kind, args))
    };
    let half = connector.is_some_and(|c| c != Connector::Pin);
    let value = args.first().filter(|_| is_input(kind) || half)?;
    Some(InputShape {
        sampled: kind == "Sampled" || (connector == Some(Connector::Handshake) && group.is_none()),
        group,
        value: (*value).clone(),
        connector,
    })
}

/// An error for a port array (`Each<I, _>` of type `ty`, the input `input`) of a kind that has none: of stream
/// outputs, of stream inputs, or of connectors.
fn no_port_array(ty: &Type, input: Option<&InputShape>) -> syn::Result<()> {
    let of_streams = segment(ty).is_some_and(|(outer, args)| {
        outer == "Each" && args.get(1).is_some_and(|port| is_stream(port))
    });
    if of_streams {
        return Err(Error::new_spanned(
            ty,
            "a stream output is one `Stream<T>` field: a port array of streams isn't built",
        ));
    }
    if input.is_some_and(|i| i.connector.is_none() && i.group.is_some() && is_stream(&i.value)) {
        return Err(Error::new_spanned(
            ty,
            "a stream input is one `Sampled<Stream<T>>` field: a port array of streams isn't built",
        ));
    }
    if input.is_some_and(|i| i.connector == Some(Connector::Pin) && i.group.is_some() && i.sampled)
    {
        return Err(Error::new_spanned(
            ty,
            "a pin array is `Each<I, Pin<Polled<V>>>`: a port array of sampled pins isn't built",
        ));
    }
    if input.is_some_and(|i| i.connector == Some(Connector::Requester) && i.group.is_some()) {
        return Err(Error::new_spanned(
            ty,
            "a requester is one `Requester<R>` field: a port array of requesters isn't built",
        ));
    }
    Ok(())
}

/// The connector a port type named `kind` is, `None` for any other.
fn connector(kind: &Ident) -> Option<Connector> {
    if kind == "Requester" {
        Some(Connector::Requester)
    } else if kind == "Handshake" {
        Some(Connector::Handshake)
    } else {
        None
    }
}

/// Rewrites `self.<param>` in a default expression or a register's reset method to the local `<param>`, and records
/// the parameters it read.
pub(super) struct ParamReads<'a> {
    description: &'a Description,
    pub(super) read: Vec<Ident>,
}

impl<'a> ParamReads<'a> {
    pub(super) const fn new(description: &'a Description) -> Self {
        Self {
            description,
            read: Vec::new(),
        }
    }
}

impl VisitMut for ParamReads<'_> {
    fn visit_expr_mut(&mut self, expr: &mut Expr) {
        if let Expr::Field(f) = expr
            && matches!(&*f.base, Expr::Path(p) if p.path.is_ident("self"))
            && let syn::Member::Named(name) = &f.member
            && self.description.params.iter().any(|q| q.name == *name)
        {
            let name = name.clone();
            if !self.read.contains(&name) {
                self.read.push(name.clone());
            }
            *expr = syn::parse_quote!((*#name));
            return;
        }
        syn::visit_mut::visit_expr_mut(self, expr);
    }
}
