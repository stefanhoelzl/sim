//! The port table of a model module (`ModelDef::PORTS`, ports.md "Inputs" and "Reactions"): each sampled or polled
//! input of `Model` in declaration order, with the sampling of `#[sampled(clock = <expr>, edges = k)]`, and each
//! `#[on]` reaction to an input with its `when` guard; the value outputs and the stream outputs
//! ([`super::outputs`]) take their entries after the inputs.
//!
//! ```text
//!  struct Model { #[sampled(clock = *self.hclk, edges = 2)] trg: Sampled<Level>, vin: Polled<u16> }
//!  #[on(trg, when = *self.cr.en)] fn trigger(&mut self, change: &Change<Level>)
//!        │
//!        ▼
//!  const PORTS = PortTable {
//!      inputs: &[InputDef { name: "trg", count: 1,
//!                           kind: Sampled { clock: Some(Model::__sampling_trg), edges: 2 } },
//!                InputDef { name: "vin", count: 1, kind: Polled }],
//!      outputs: &[..], streams: &[..],
//!      reactions: &[ReactionDef { source: ReactionSource::Input(0), which: XReaction::Trigger,
//!                                 guard: GuardKind::Guard }],
//!  };
//!  impl Model { fn __sampling_trg(&self) -> Anchored<Clock> { *self.hclk }
//!               fn __when_trigger(&self) -> bool { *self.cr.en } }
//! ```
//! The sampling clock and each guard become methods of `Model`, so a register field path in them is a field cell as
//! in any method. A guard that names `change` is a filter (`GuardKind::Filter`): the framework still samples every
//! change and runs the reaction only for those that pass; any other guard unwatches its input while it is false.
//!
//! A noted input is `InputKind::Noted`: its wake clock (`#[sampled(clock = ..)]`, else none), and three methods of
//! `Model`, `__noted_<x>` (whether its store holds changes), `__drain_<x>` (its `#[on_noted]` reaction, once per
//! note), and `__rejoin_<x>` (the store joins its source again).

use proc_macro2::{Literal, Spacing, Span, TokenStream, TokenTree};
use quote::{ToTokens, quote};
use syn::punctuated::Punctuated;
use syn::{Attribute, Error, Expr, Ident, ItemImpl, Lit, Token, Type};

use super::react::Reactions;

/// The sampling of a sampled input, `#[sampled(clock = <expr>, edges = k)]`: the clock (the root clock without one)
/// and the edge after a change that delivers it.
pub(super) struct Sampling {
    clock: Option<Expr>,
    edges: u32,
}

impl Sampling {
    /// The sampling `attr` states; an error for another argument, a repeated one, or `edges` below 1.
    pub(super) fn parse(attr: &Attribute) -> syn::Result<Self> {
        let mut sampling = Self {
            clock: None,
            edges: 1,
        };
        let mut edges = false;
        let args = attr.parse_args_with(Punctuated::<Expr, Token![,]>::parse_terminated)?;
        for arg in args {
            let (key, value) = assignment(&arg).ok_or_else(|| {
                Error::new_spanned(&arg, "`#[sampled]` takes `clock = <expr>` and `edges = k`")
            })?;
            if key == "clock" && sampling.clock.is_none() {
                sampling.clock = Some(value.clone());
            } else if key == "edges" && !edges {
                edges = true;
                sampling.edges = edge_count(value)?;
            } else {
                return Err(Error::new_spanned(
                    &arg,
                    "`#[sampled]` takes `clock = <expr>` and `edges = k`, each once",
                ));
            }
        }
        Ok(sampling)
    }

    /// Whether it is a noted input's wake (`#[sampled(clock = <expr>)]`): a clock, whose next edge wakes the model.
    pub(super) const fn is_wake(&self) -> bool {
        self.clock.is_some() && self.edges == 1
    }
}

/// `key = value` of an attribute argument.
pub(super) fn assignment(arg: &Expr) -> Option<(&Ident, &Expr)> {
    let Expr::Assign(a) = arg else { return None };
    let Expr::Path(p) = &*a.left else { return None };
    p.path.get_ident().map(|key| (key, &*a.right))
}

/// The `k` of `edges = k`: an integer of at least 1.
fn edge_count(value: &Expr) -> syn::Result<u32> {
    let refused = || Error::new_spanned(value, "`edges` is an integer of at least 1");
    let Expr::Lit(lit) = value else {
        return Err(refused());
    };
    let Lit::Int(int) = &lit.lit else {
        return Err(refused());
    };
    match int.base10_parse::<u32>() {
        Ok(k) if k >= 1 => Ok(k),
        _ => Err(refused()),
    }
}

/// A connector field (ports.md "Connectors"), whose input half is an input of the port table. The output half of a
/// `Requester<R>` and of a `Pin<I>` is the value output of the field's name; that of a `Handshake<R>` is the
/// framework's.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Connector {
    /// `Requester<R>`: the acknowledges in, noted in the requester until the handshake rebuild with the DMA beat
    /// engine replaces the noted store.
    Requester,
    /// `Handshake<R>`: the request in, sampled; a request group `Each<I, Handshake<R>>` is noted instead (its field
    /// a `NotedHandshake<I, R>`), until the same rebuild.
    Handshake,
    /// `Pin<Sampled<V>>` or `Pin<Polled<V>>`: the pin's level in, the drive out (the value output of the field's
    /// name).
    Pin,
}

impl Connector {
    /// The accessor of the connector's sampled input half on its field: a pin's level, else a handshake's request
    /// (a requester's half is noted, never sampled).
    pub(super) fn sampled_half(self) -> Ident {
        let name = if self == Self::Pin {
            "input_mut"
        } else {
            "req_mut"
        };
        Ident::new(name, Span::call_site())
    }
}

/// An input of `Model`: a `Sampled<V>` or `Polled<V>` field, an `Each<I, _>` group of either, or the input half of a
/// connector.
pub(super) struct Input {
    /// The input's index in the port table: its position among the inputs in declaration order.
    pub(super) index: u16,
    pub(super) name: Ident,
    /// Whether it is sampled (else polled).
    pub(super) sampled: bool,
    /// Whether it is noted (`#[noted]`, a polled input whose changes its `#[on_noted]` reaction takes, or the
    /// acknowledges of a `Requester<R>`, or the requests of a request group).
    pub(super) noted: bool,
    /// The index type `I` of a group.
    pub(super) group: Option<Type>,
    /// The value type `V`.
    pub(super) value: Type,
    pub(super) sampling: Option<Sampling>,
    /// The reset kinds of `#[survives(kind, ..)]` on the input.
    pub(super) survives: Vec<Ident>,
    /// The connector whose input half it is: a `Requester<R>` (its acknowledges, noted) or a `Handshake<R>` (its
    /// request, sampled; noted in a request group), [`Connector`].
    pub(super) connector: Option<Connector>,
}

/// The `#[on_noted(x)]` reaction of a noted input: `fn f(&mut self, fx: &mut Effects, note: Note<V>)`, each
/// parameter optional, called once per note.
pub(super) struct NotedReaction {
    /// The input's index in the port table.
    pub(super) input: u16,
    pub(super) method: Ident,
    /// Whether it takes the effects (`fx`).
    pub(super) effects: bool,
    /// Whether it takes the note (`note`).
    pub(super) note: bool,
}

impl Input {
    /// The name of the method of its sampling clock.
    fn clock_method(&self) -> Ident {
        super::hidden("sampling", &self.name)
    }

    /// `InputDef` of the input in a model with the reset kinds `kinds`; an error where `#[survives]` names another.
    fn def(&self, kinds: &[Ident]) -> syn::Result<TokenStream> {
        let name = self.name.to_string();
        let name = name.trim_start_matches("r#");
        let count = self.group.as_ref().map_or_else(
            || quote!(1),
            |i| quote!(<#i as ::sim_periph::model::PortIndex>::COUNT),
        );
        let kind = self.kind();
        let survives = (self.survives.iter())
            .map(|k| {
                let index = kinds.iter().position(|v| v == k).ok_or_else(|| {
                    Error::new(k.span(), "`#[survives]` names a kind of the reset enum")
                })?;
                Ok(Literal::usize_unsuffixed(index))
            })
            .collect::<syn::Result<Vec<_>>>()?;
        Ok(quote!(::sim_periph::model::InputDef {
            name: #name, count: #count, kind: #kind, survives: &[#(#survives),*]
        }))
    }

    /// The `InputKind` of the input: sampled with its sampling, noted with its wake clock, or polled.
    fn kind(&self) -> TokenStream {
        let (clock, edges) = match &self.sampling {
            Some(Sampling {
                clock: Some(_),
                edges,
            }) => {
                let method = self.clock_method();
                (quote!(::core::option::Option::Some(Model::#method)), *edges)
            }
            Some(Sampling { clock: None, edges }) => (quote!(::core::option::Option::None), *edges),
            None => (quote!(::core::option::Option::None), 1),
        };
        if self.noted {
            let (noted, drain, rejoin) = self.noted_methods();
            quote!(::sim_periph::model::InputKind::Noted {
                wake: #clock,
                noted: Model::#noted,
                drain: Model::#drain,
                rejoin: Model::#rejoin,
            })
        } else if self.sampled {
            let more = Literal::u32_unsuffixed(edges - 1);
            quote!(::sim_periph::model::InputKind::Sampled {
                clock: #clock,
                edges: ::core::num::NonZeroU32::MIN.saturating_add(#more),
            })
        } else {
            quote!(::sim_periph::model::InputKind::Polled)
        }
    }

    /// The names of a noted input's methods: whether its store holds changes, the drain into its reaction, and
    /// the rejoin of its store at a reset.
    fn noted_methods(&self) -> (Ident, Ident, Ident) {
        (
            super::hidden("noted", &self.name),
            super::hidden("drain", &self.name),
            super::hidden("rejoin", &self.name),
        )
    }

    /// The methods of a noted input whose `#[on_noted]` reaction is `reaction`: whether its store holds changes,
    /// and the drain, which pops one note at a time and calls the reaction with it, so no borrow of the store
    /// outlives a call. A requester without one takes its acknowledges with no call. The rejoin notes the store
    /// again at a reset.
    fn drain(&self, reaction: Option<&NotedReaction>) -> TokenStream {
        let (noted, drain, rejoin) = self.noted_methods();
        let name = &self.name;
        let effects = reaction.is_some_and(|r| r.effects);
        let fx = if effects { quote!(fx) } else { quote!(_fx) };
        let pop = if self.connector == Some(Connector::Requester) {
            quote!(self.#name.acks_mut().pop())
        } else if self.connector == Some(Connector::Handshake) {
            quote!(::sim_periph::model::noted::NotedLines::pop(self.#name.req_mut()))
        } else {
            quote!(::sim_periph::model::noted::NotedLines::pop(&mut self.#name))
        };
        let (pattern, call) = reaction.map_or_else(
            || (quote!(_), TokenStream::new()),
            |r| {
                let method = &r.method;
                let args = [effects.then(|| quote!(fx)), r.note.then(|| quote!(note))];
                let args = args.into_iter().flatten();
                let pattern = if r.note { quote!(note) } else { quote!(_) };
                (pattern, quote!(self.#method(#(#args),*);))
            },
        );
        let (at, renote) = match self.connector {
            Some(Connector::Requester) => (quote!(_at), quote!(self.#name.acks_mut().rejoin())),
            Some(Connector::Handshake) => (quote!(at), quote!(self.#name.req_mut().rejoin(at))),
            Some(Connector::Pin) | None => (quote!(at), quote!(self.#name.rejoin(at))),
        };
        let rejoin_doc =
            format!(" The store of `{name}` joins its source again at a reset at `at`.");
        let noted_doc = format!(" Whether the noted input `{name}` holds changes not taken yet.");
        let drain_doc = format!(" Takes the noted changes of `{name}`, one at a time, in order.");
        quote! {
            #[doc = #noted_doc]
            fn #noted(&self) -> bool {
                self.#name.is_noted()
            }

            #[doc = #drain_doc]
            fn #drain(&mut self, #fx: &mut ::sim_periph::model::Effects<'_>) {
                while let ::core::option::Option::Some(#pattern) = #pop {
                    #call
                }
            }

            #[doc = #rejoin_doc]
            fn #rejoin(&mut self, #at: ::sim_periph::Instant) {
                #renote;
            }
        }
    }

    /// The method of the input's sampling clock, if `#[sampled]` names one.
    fn clock(&self) -> Option<TokenStream> {
        let clock = self.sampling.as_ref()?.clock.as_ref()?;
        let (method, doc) = (
            self.clock_method(),
            format!(" The sampling clock of `{}`.", self.name),
        );
        let this = receiver(clock);
        Some(quote! {
            #[doc = #doc]
            fn #method(&#this) -> ::sim_periph::Anchored<::sim_periph::Clock> {
                #clock
            }
        })
    }
}

/// The receiver `self` of a generated method whose body is `expr`: the `self` the expression names, so it resolves
/// where the model's module comes through a register list's `macro_rules!` (`self` is hygienic there).
pub(super) fn receiver(expr: &Expr) -> Ident {
    find(expr.to_token_stream(), "self").unwrap_or_else(|| Ident::new("self", Span::call_site()))
}

/// The `when` guard of a reaction to an input (ports.md "Watch guards and filters").
pub(super) struct Guard {
    pub(super) expr: Expr,
    /// The index parameter of `#[on(x[n])]`, if the guard names it.
    pub(super) index: Option<Ident>,
    /// The guard's `change`, if it names it: then it is a filter.
    pub(super) change: Option<Ident>,
}

impl Guard {
    /// The guard `expr` of a reaction whose index parameter is `index`.
    pub(super) fn of(expr: Expr, index: Option<&Ident>) -> Self {
        Self {
            index: index.and_then(|n| named(&expr, &n.to_string())),
            change: named(&expr, "change"),
            expr,
        }
    }
}

/// The first bare path `name` in `expr` (`change`, not `self.change` or `x.change()`), at any depth, inside a macro
/// call's tokens too (`matches!(change.to(), ..)`).
pub(super) fn named(expr: &Expr, name: &str) -> Option<Ident> {
    /// The search: the path found, if any.
    struct Named<'a> {
        name: &'a str,
        found: Option<Ident>,
    }
    impl<'ast> syn::visit::Visit<'ast> for Named<'_> {
        fn visit_expr_path(&mut self, path: &'ast syn::ExprPath) {
            let ident = path
                .qself
                .is_none()
                .then(|| path.path.get_ident())
                .flatten();
            if let Some(ident) = ident.filter(|i| *i == self.name && self.found.is_none()) {
                self.found = Some(ident.clone());
            }
        }

        fn visit_macro(&mut self, mac: &'ast syn::Macro) {
            self.found = self
                .found
                .take()
                .or_else(|| bare(mac.tokens.clone(), self.name));
        }
    }
    let mut search = Named { name, found: None };
    syn::visit::Visit::visit_expr(&mut search, expr);
    search.found
}

/// The first bare identifier `name` in the tokens of a macro call, at any depth: not a field or a method (`.name`,
/// but `..name` is a range) and not a segment of a longer path (`a::name`, `name::a`, but `a: name` is a value).
fn bare(tokens: TokenStream, name: &str) -> Option<Ident> {
    let tokens: Vec<TokenTree> = tokens.into_iter().collect();
    // The punctuation `c` at `i`, joint to the token after it where `joint` asks so.
    let punct = |i: Option<usize>, c: char, joint: bool| {
        matches!(i.and_then(|i| tokens.get(i)), Some(TokenTree::Punct(p))
            if p.as_char() == c && (!joint || p.spacing() == Spacing::Joint))
    };
    tokens.iter().enumerate().find_map(|(i, t)| match t {
        TokenTree::Ident(ident) if ident == name => {
            let (before, twice) = (i.checked_sub(1), i.checked_sub(2));
            let field = punct(before, '.', false) && !punct(twice, '.', true);
            let path = (punct(before, ':', false) && punct(twice, ':', true))
                || punct(Some(i + 1), ':', true);
            (!field && !path).then(|| ident.clone())
        }
        TokenTree::Group(g) => bare(g.stream(), name),
        TokenTree::Ident(_) | TokenTree::Punct(_) | TokenTree::Literal(_) => None,
    })
}

/// The first identifier `name` in `tokens`, at any depth.
pub(super) fn find(tokens: TokenStream, name: &str) -> Option<Ident> {
    tokens.into_iter().find_map(|t| match t {
        TokenTree::Ident(i) if i == name => Some(i),
        TokenTree::Group(g) => find(g.stream(), name),
        TokenTree::Ident(_) | TokenTree::Punct(_) | TokenTree::Literal(_) => None,
    })
}

/// A reaction to an input, as the port table and `passes` see it.
pub(super) struct Reacts<'a> {
    /// The reaction's variant of the reaction enum.
    pub(super) variant: &'a Ident,
    /// The reaction's method.
    pub(super) method: &'a Ident,
    pub(super) input: &'a Input,
    pub(super) guard: Option<&'a Guard>,
}

impl Reacts<'_> {
    /// The name of the guard's method.
    fn guard_method(&self) -> Ident {
        super::hidden("when", self.method)
    }

    /// `ReactionDef` of the reaction in the enum `reaction`.
    pub(super) fn def(&self, reaction: &Ident) -> TokenStream {
        let (input, variant) = (Literal::u16_unsuffixed(self.input.index), self.variant);
        let guard = match self.guard {
            None => quote!(None),
            Some(Guard {
                change: Some(_), ..
            }) => quote!(Filter),
            Some(_) => quote!(Guard),
        };
        quote!(::sim_periph::model::ReactionDef {
            source: ::sim_periph::model::ReactionSource::Input(#input),
            which: #reaction::#variant,
            guard: ::sim_periph::model::GuardKind::#guard,
        })
    }

    /// The guard's method, with a parameter for the index and the change where it names them (each the guard's own
    /// identifier, so it resolves in the guard).
    fn guard(&self) -> Option<TokenStream> {
        let guard = self.guard?;
        let (method, expr) = (self.guard_method(), &guard.expr);
        let index = (guard.index.as_ref()).zip(self.input.group.as_ref());
        let index = index.map(|(n, i)| quote!(#n: #i,));
        let value = &self.input.value;
        let held = quote!(<#value as ::sim_periph::model::Sampleable>::Held);
        let change = (guard.change.as_ref())
            .map(|change| quote!(#change: &::sim_periph::time::Change<#held>,));
        let (doc, this) = (
            format!(" The `when` guard of `{}`.", self.method),
            receiver(expr),
        );
        Some(quote! {
            #[doc = #doc]
            fn #method(&#this, #index #change) -> bool {
                #expr
            }
        })
    }

    /// The arm of `passes`: the guard's method with what it names, read from the call.
    fn passes(&self, reaction: &Ident) -> Option<TokenStream> {
        let guard = self.guard?;
        let (variant, method, name) = (self.variant, self.guard_method(), &self.input.name);
        let index = (guard.index.as_ref())
            .map(|_| quote!(call.call.inputs().#name.index(call.call.port()),));
        let change = (guard.change.as_ref())
            .map(|_| quote!(call.call.inputs().#name.change(call.call.port()),));
        Some(quote!(#reaction::#variant => self.#method(#index #change)))
    }
}

/// `ModelDef::PORTS`, `ModelDef::passes`, `ModelDef::pin_resolved` ([`super::entries::pin_resolved`]),
/// `ModelDef::pin_level` ([`super::entries::pin_level`]), `ModelDef::pin_lazy` ([`super::entries::pin_lazy`]), and
/// `ModelDef::resolve_lone_pins` ([`super::outputs::Outputs::resolve_lone_pins`]) of a model with the inputs
/// `inputs` and the reactions to them `reacts` among its reactions `reactions` (every one in source order in the
/// table), the reset kinds `kinds`, and the table entries of the value outputs and the stream outputs
/// `outputs` (nothing without ports: the table's default is empty, every reaction passes, and no input has a cell of
/// a pin's resolution).
pub(super) fn generate(
    inputs: &[Input],
    reacts: &[Reacts<'_>],
    reactions: &Reactions,
    kinds: &[Ident],
    (outputs, streams): (&super::outputs::Outputs, &[TokenStream]),
) -> syn::Result<TokenStream> {
    let (lone, outputs) = (outputs.resolve_lone_pins(inputs), outputs.defs());
    let table = reactions.table(inputs);
    if inputs.is_empty() && outputs.is_empty() && streams.is_empty() && table.is_empty() {
        return Ok(TokenStream::new());
    }
    let defs = (inputs.iter())
        .map(|i| i.def(kinds))
        .collect::<syn::Result<Vec<_>>>()?;
    let (defs, table) = (slice(defs), slice(table));
    let (outputs, streams) = (
        slice(outputs.iter().cloned()),
        slice(streams.iter().cloned()),
    );
    let passes = passes(reacts, (reactions.name(), &reactions.variants()));
    let pin_resolved = super::entries::pin_resolved(inputs);
    let pin_level = super::entries::pin_level(inputs);
    let pin_lazy = super::entries::pin_lazy(inputs);
    Ok(quote! {
        const PORTS: ::sim_periph::model::PortTable<Self> = ::sim_periph::model::PortTable {
            inputs: #defs,
            outputs: #outputs,
            streams: #streams,
            reactions: #table,
        };

        #passes
        #pin_resolved
        #pin_level
        #pin_lazy
        #lone
    })
}

/// The slice `&[a, b, ..]` of the items `items` in a port table.
fn slice(items: impl IntoIterator<Item = TokenStream>) -> TokenStream {
    let items = items.into_iter();
    quote!(&[#(#items),*])
}

/// `ModelDef::passes` of the reactions `reacts` of the reaction enum `reaction` with the variants `variants`: each
/// guard's method, `true` for a reaction without one (none without a guard: the default passes everything).
fn passes(reacts: &[Reacts<'_>], (reaction, variants): (&Ident, &[&Ident])) -> Option<TokenStream> {
    reacts.iter().any(|r| r.guard.is_some()).then(|| {
        let arms = variants.iter().map(|v| {
            let r = reacts.iter().find(|r| r.variant == *v);
            r.and_then(|r| r.passes(reaction))
                .unwrap_or_else(|| quote!(#reaction::#v => true))
        });
        quote! {
            fn passes<C: ::sim_periph::model::ReactionInputs<Self>>(
                &self,
                call: &::sim_periph::model::Dispatch<'_, Self::Reaction, C>,
            ) -> bool {
                match call.which {
                    #(#arms,)*
                }
            }
        }
    })
}

/// The methods of `Model` the port table names: each sampling clock, each guard, and each noted input's three.
pub(super) fn methods(
    inputs: &[Input],
    reacts: &[Reacts<'_>],
    noted: &[NotedReaction],
) -> Option<ItemImpl> {
    let clocks = inputs.iter().filter_map(Input::clock);
    let guards = reacts.iter().filter_map(Reacts::guard);
    let drains = (inputs.iter().filter(|i| i.noted))
        .map(|i| i.drain(noted.iter().find(|r| r.input == i.index)));
    let methods: Vec<TokenStream> = clocks.chain(guards).chain(drains).collect();
    (!methods.is_empty()).then(|| syn::parse_quote!(impl Model { #(#methods)* }))
}

#[cfg(test)]
#[path = "ports_tests.rs"]
mod tests;
