//! The reactions of a model module (model.md "Reactions", ports.md "Reactions"): each `#[on(..)]` method of `Model`
//! is a variant of the generated reaction enum, in source order, so a variant's position among the `#[on]` methods
//! is the one the framework orders an instant's reactions by. `ModelDef::react` runs the method of the variant it's
//! handed:
//!
//! ```text
//!  #[on(lines[n], when = self.selected(n))]
//!  fn line(&mut self, fx: &mut Effects, n: Line, change: &Change<Level>)
//!        │
//!        ▼
//!  enum BlinkReaction { Line, .. }
//!  fn react(&mut self, call: Dispatch<'_, BlinkReaction, C>, fx: &mut Effects<'_>) {
//!      match call.which {
//!          BlinkReaction::Line => self.line(fx, call.call.inputs().lines.index(call.call.port()),
//!                                           call.call.inputs().lines.change(call.call.port())), ..
//!      }
//!  }
//! ```
//! `#[on(x)]` names a sampled input of `Model` (`#[on(x[n])]` a group's, with its index parameter `n`), or any other
//! expression a timeline of the model's own ([`super::trigger`]). The framework passes the parameters by name, each
//! one optional, in this order: `fx` (the reaction's effects), the index, `change` (the change its input's sampling
//! kept, or the timeline's change at the action's instant), `items` (a stream's items), and the hidden `bus: &mut dyn
//! Bus` last (a model whose reaction names it masters the bus). Each comes from the call (`ReactionCall`), its type
//! checked by the method's own. The method stays where it stands in its `impl Model` block; the `when` guard of a
//! reaction to an input belongs to the port table ([`super::ports`]), that of a trigger to its watch.
//!
//! `#[on_noted(x)]` (hidden, until the handshake rebuild and the agreed polled change reads replace it) names a
//! noted input, which has exactly one such method and no `#[on]` one: `fn f(&mut self, fx: &mut Effects, note:
//! Note<V>)`, each parameter optional. It is no variant of the enum: the input's generated drain pops the store's
//! notes one at a time (`NotedLines::pop`) and calls the method once per note, so no borrow of the store spans a
//! call. A `Requester<R>`'s acknowledges are noted until the handshake rebuild: `#[on_noted(x)]` on it is optional,
//! and without it the drain takes them with no call.

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote, quote_spanned};
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::{Error, Expr, FnArg, Ident, ImplItem, ImplItemFn, ItemImpl, Pat, Token, Type};

use super::describe::name_of;
use super::ports::{Connector, Guard, Input, NotedReaction, Reacts, assignment};
use super::trigger::Trigger;

/// What a reaction reacts to: an input of the port table (its index there), or a timeline.
enum Source {
    Input { input: u16 },
    Timeline(Box<Trigger>),
}

/// One `#[on(..)]` method: its variant, its name, the call's arguments in parameter order, and its source.
struct Reaction {
    variant: Ident,
    method: Ident,
    args: Vec<TokenStream>,
    /// Whether an argument is the reaction's effects.
    effects: bool,
    /// Whether an argument is the hidden bus.
    bus: bool,
    source: Source,
    guard: Option<Guard>,
}

impl Reaction {
    /// The reaction as a reaction to input `input` of `inputs`, as the port table sees it.
    fn to_input<'a>(&'a self, input: u16, inputs: &'a [Input]) -> Reacts<'a> {
        Reacts {
            variant: &self.variant,
            method: &self.method,
            input: &inputs[usize::from(input)],
            guard: self.guard.as_ref(),
        }
    }
}

/// The reactions of a model, in source order.
pub(super) struct Reactions {
    /// The reaction enum, `<Description>Reaction`.
    name: Ident,
    /// The `#[on(..)]` reactions, in source order.
    on: Vec<Reaction>,
    /// The `#[on_noted(x)]` reactions, one per noted input.
    noted: Vec<NotedReaction>,
}

/// A parameter of a reaction: its place in the order and what the call hands it.
struct Param {
    rank: u8,
    arg: TokenStream,
    /// The parameter's name, where an error points.
    at: Span,
}

impl Reactions {
    /// Takes the `#[on(..)]` attribute off each method of `impls` (the method stays), in source order, for a model
    /// with the inputs `inputs`; an error where a method has two, is also a read or write method, or names what the
    /// model has no such input for.
    pub(super) fn take(
        impls: &mut [ItemImpl],
        description: &Ident,
        inputs: &[Input],
    ) -> syn::Result<Self> {
        let (mut reactions, mut noted) = (Vec::new(), Vec::new());
        let methods = impls.iter_mut().flat_map(|i| i.items.iter_mut());
        for f in methods.filter_map(|item| match item {
            ImplItem::Fn(f) => Some(f),
            _ => None,
        }) {
            if let Some(reaction) = noted_reaction(f, inputs)? {
                noted.push(reaction);
            } else if let Some(reaction) = reaction(f, inputs)? {
                reactions.push(reaction);
            }
        }
        one_per_noted_input(&noted, inputs)?;
        Ok(Self {
            name: format_ident!("{}Reaction", description),
            on: reactions,
            noted,
        })
    }

    /// The `#[on_noted]` reactions, one per noted input.
    pub(super) fn noted(&self) -> &[NotedReaction] {
        &self.noted
    }

    /// Whether a reaction takes the hidden bus: `ModelDef::BUS_MASTER`.
    pub(super) fn masters(&self) -> bool {
        self.on.iter().any(|r| r.bus)
    }

    /// The reaction enum's name, `ModelDef::Reaction`.
    pub(super) fn name(&self) -> &Ident {
        &self.name
    }

    /// Every variant, in source order.
    pub(super) fn variants(&self) -> Vec<&Ident> {
        self.on.iter().map(|r| &r.variant).collect()
    }

    /// The reactions to inputs of `inputs`, for the port table.
    pub(super) fn to_inputs<'a>(&'a self, inputs: &'a [Input]) -> Vec<Reacts<'a>> {
        let reacts = self.on.iter().filter_map(|r| match r.source {
            Source::Input { input } => Some(r.to_input(input, inputs)),
            Source::Timeline(_) => None,
        });
        reacts.collect()
    }

    /// The `ReactionDef` of every reaction, in source order, for a model with the inputs `inputs`.
    pub(super) fn table(&self, inputs: &[Input]) -> Vec<TokenStream> {
        let name = &self.name;
        let defs = self.on.iter().map(|r| match &r.source {
            Source::Input { input } => r.to_input(*input, inputs).def(name),
            Source::Timeline(t) => {
                let (variant, guard) = (&r.variant, t.guard_kind());
                quote!(::sim_periph::model::ReactionDef {
                    source: ::sim_periph::model::ReactionSource::Timeline,
                    which: #name::#variant,
                    guard: ::sim_periph::model::GuardKind::#guard,
                })
            }
        });
        defs.collect()
    }

    /// `ModelDef::trigger`: the watch of each trigger, `None` for a reaction to an input; nothing without a
    /// trigger (the default watches nothing).
    pub(super) fn trigger(&self) -> Option<TokenStream> {
        let name = &self.name;
        let triggers = (self.on.iter()).any(|r| matches!(r.source, Source::Timeline(_)));
        triggers.then(|| {
            let arms = self.on.iter().map(|r| {
                let variant = &r.variant;
                match r.source {
                    Source::Timeline(_) => Trigger::trigger_arm((name, variant), &r.method),
                    Source::Input { .. } => quote!(#name::#variant => ::core::option::Option::None),
                }
            });
            quote! {
                fn trigger(
                    &self,
                    which: Self::Reaction,
                    at: ::sim_periph::Instant,
                ) -> ::core::option::Option<::sim_periph::model::Watch> {
                    match which {
                        #(#arms,)*
                    }
                }
            }
        })
    }

    /// The methods of `Model` the triggers call ([`Trigger::methods`]), `None` without a trigger.
    pub(super) fn methods(&self) -> Option<ItemImpl> {
        let methods: Vec<TokenStream> = (self.on.iter())
            .filter_map(|r| match &r.source {
                Source::Timeline(t) => Some(t.methods(&r.method)),
                Source::Input { .. } => None,
            })
            .collect();
        (!methods.is_empty()).then(|| syn::parse_quote!(impl Model { #(#methods)* }))
    }

    /// The reaction enum, one variant per `#[on]` method in source order.
    pub(super) fn generate(&self) -> TokenStream {
        let name = &self.name;
        let variants = self.on.iter().map(|r| {
            let (variant, doc) = (&r.variant, format!(" The reaction `{}`.", r.method));
            quote!(#[doc = #doc] #variant)
        });
        quote! {
            /// The model's reactions, one per `#[on]` method in source order.
            #[doc(hidden)]
            #[derive(Clone, Copy, PartialEq, Eq, Debug)]
            pub enum #name {
                #(#variants,)*
            }
        }
    }

    /// `ModelDef::react`: the method of `call.which`, called with what `call` hands it (a trigger's filter checked
    /// at the action's instant first).
    pub(super) fn react(&self) -> TokenStream {
        let name = &self.name;
        let arms = self.on.iter().map(|r| {
            let (variant, method, args) = (&r.variant, &r.method, &r.args);
            match &r.source {
                Source::Timeline(t) => t.react_arm((name, variant), method, args),
                Source::Input { .. } => quote!(#name::#variant => self.#method(#(#args),*)),
            }
        });
        let fx = if self.on.iter().any(|r| r.effects) {
            quote!(fx)
        } else {
            quote!(_fx)
        };
        quote! {
            fn react<C: ::sim_periph::model::ReactionCall<Self>>(
                &mut self,
                call: ::sim_periph::model::Dispatch<'_, Self::Reaction, C>,
                #fx: &mut ::sim_periph::model::Effects<'_>,
            ) {
                match call.which {
                    #(#arms,)*
                }
            }
        }
    }
}

/// The noted reaction of method `f` if it has `#[on_noted(x)]`, which is taken off; an error where it has two, is
/// also an `#[on]`, read, or write method, names no noted input of `inputs`, or takes another parameter than `fx`
/// and `note` (by name, in that order).
fn noted_reaction(f: &mut ImplItemFn, inputs: &[Input]) -> syn::Result<Option<NotedReaction>> {
    let (on, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut f.attrs)
        .into_iter()
        .partition(|a| a.path().is_ident("on_noted"));
    f.attrs = kept;
    let mut on = on.into_iter();
    let Some(attr) = on.next() else {
        return Ok(None);
    };
    if let Some(second) = on.next() {
        return Err(Error::new_spanned(
            second,
            "a method has one `#[on_noted(..)]`",
        ));
    }
    if let Some(other) =
        (f.attrs.iter()).find(|a| ["on", "read", "write"].iter().any(|k| a.path().is_ident(k)))
    {
        return Err(Error::new_spanned(
            other,
            "an `#[on_noted(..)]` method is no `#[on]`, read, or write method",
        ));
    }
    let name: Ident = attr.parse_args()?;
    let input = (inputs.iter())
        .find(|i| i.noted && i.name == name)
        .ok_or_else(|| {
            Error::new_spanned(
                &name,
                "`#[on_noted(x)]` names a noted input of `Model` (`#[noted]`)",
            )
        })?;
    let mut ranks = Vec::new();
    for arg in &f.sig.inputs {
        let FnArg::Typed(t) = arg else { continue };
        let rank = match &*t.pat {
            Pat::Ident(p) if p.ident == "fx" => 0,
            Pat::Ident(p) if p.ident == "note" => 1,
            _ => 2,
        };
        if rank == 2 || ranks.last().is_some_and(|&last| last >= rank) {
            return Err(Error::new_spanned(
                t,
                "a noted reaction takes `fx` and `note`, by name, in this order",
            ));
        }
        ranks.push(rank);
    }
    Ok(Some(NotedReaction {
        input: input.index,
        method: f.sig.ident.clone(),
        effects: ranks.contains(&0),
        note: ranks.contains(&1),
    }))
}

/// An error where a noted input of `inputs` has no `#[on_noted]` reaction among `noted` (a requester may have none:
/// its acknowledges are taken with no call), or more than one.
fn one_per_noted_input(noted: &[NotedReaction], inputs: &[Input]) -> syn::Result<()> {
    for input in inputs.iter().filter(|i| i.noted) {
        let mut of = noted.iter().filter(|r| r.input == input.index);
        if of.next().is_none() && input.connector != Some(Connector::Requester) {
            return Err(Error::new_spanned(
                &input.name,
                "a noted input has one `#[on_noted(x)]` reaction, which takes its changes",
            ));
        }
        if let Some(second) = of.next() {
            return Err(Error::new_spanned(
                &second.method,
                "a noted input has one `#[on_noted(x)]` reaction",
            ));
        }
    }
    Ok(())
}

/// The reaction of method `f` if it has `#[on(..)]`, which is taken off; an error where it has two, is also a read
/// or write method, or names what the model's `inputs` hold no such input for.
fn reaction(f: &mut ImplItemFn, inputs: &[Input]) -> syn::Result<Option<Reaction>> {
    let (on, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut f.attrs)
        .into_iter()
        .partition(|a| a.path().is_ident("on"));
    f.attrs = kept;
    let mut on = on.into_iter();
    let Some(attr) = on.next() else {
        return Ok(None);
    };
    if let Some(second) = on.next() {
        return Err(Error::new_spanned(second, "a method has one `#[on(..)]`"));
    }
    attr.meta.require_list()?;
    if let Some(hook) = f
        .attrs
        .iter()
        .find(|a| a.path().is_ident("read") || a.path().is_ident("write"))
    {
        return Err(Error::new_spanned(
            hook,
            "an `#[on(..)]` method is no read or write method",
        ));
    }
    let (target, guard) = source_of(&attr, inputs)?;
    let method = &f.sig.ident;
    let (from, source, guard) = match target {
        Target::Input { input, index } => {
            let guard = guard.map(|g| Guard::of(g, index.as_ref()));
            let from = Fed::Input(&inputs[usize::from(input)].name, index);
            (from, Source::Input { input }, guard)
        }
        Target::Timeline(timeline) => {
            let trigger = Trigger::new(timeline, guard, change_type(f));
            let from = Fed::Timeline(Trigger::change_call(method));
            (from, Source::Timeline(Box::new(trigger)), None)
        }
    };
    let params = (f.sig.inputs.iter())
        .filter_map(|a| param(a, &from))
        .collect::<syn::Result<Vec<_>>>()?;
    if let Some(w) = params.windows(2).find(|w| w[0].rank >= w[1].rank) {
        return Err(Error::new(
            w[1].at,
            "a reaction's parameters come in the order `fx`, the index, `change`, `items`",
        ));
    }
    if params.iter().any(|p| p.rank == 2) {
        // An `allow`, not an `expect`: whether the change is small enough to copy is up to its value type, which the
        // macro can't see (as for the register accessors, `hooks.rs`).
        f.attrs.push(syn::parse_quote!(#[allow(
            clippy::trivially_copy_pass_by_ref,
            reason = "a reaction takes its change by reference, whatever its size"
        )]));
    }
    Ok(Some(Reaction {
        variant: name_of(&f.sig.ident),
        method: f.sig.ident.clone(),
        effects: params.iter().any(|p| p.rank == 0),
        bus: params.iter().any(|p| p.rank == 4),
        args: params.into_iter().map(|p| p.arg).collect(),
        source,
        guard,
    }))
}

/// What `#[on(..)]` names, with its `when` guard: the input `x` of `#[on(x)]` (with the index `n` of `#[on(x[n])]`),
/// which is a sampled input of `inputs`, or a timeline (any other expression).
fn source_of(attr: &syn::Attribute, inputs: &[Input]) -> syn::Result<(Target, Option<Expr>)> {
    let args = attr.parse_args_with(Punctuated::<Expr, Token![,]>::parse_terminated)?;
    let mut args = args.into_iter();
    let Some(first) = args.next() else {
        return Err(Error::new_spanned(
            attr,
            "`#[on(..)]` names an input or a timeline",
        ));
    };
    let mut guard = None;
    for arg in args {
        match assignment(&arg) {
            Some((key, expr)) if key == "when" && guard.is_none() => guard = Some(expr.clone()),
            _ => {
                return Err(Error::new_spanned(
                    &arg,
                    "`#[on(..)]` takes its input and one `when = <expr>`",
                ));
            }
        }
    }
    let (source, index) = match &first {
        Expr::Index(i) => (&*i.expr, Some(&*i.index)),
        other => (other, None),
    };
    let Some(name) = ident_of(source) else {
        return Ok((Target::Timeline(first), guard));
    };
    let input = reacting(inputs, name, source)?;
    let index = match (index, &input.group) {
        (None, _) => None,
        (Some(n), Some(_)) => Some(ident_of(n).cloned().ok_or_else(|| {
            Error::new_spanned(n, "the index of `#[on(x[n])]` is a parameter name")
        })?),
        (Some(n), None) => {
            return Err(Error::new_spanned(
                n,
                "`#[on(x[n])]` names a port group (`Each`): this input is one port",
            ));
        }
    };
    let input = input.index;
    Ok((Target::Input { input, index }, guard))
}

/// What `#[on(..)]` names: an input (its index in the port table, and the index parameter of `#[on(x[n])]`), or the
/// expression of a timeline.
enum Target {
    Input { input: u16, index: Option<Ident> },
    Timeline(Expr),
}

/// What feeds a reaction's parameters: the input it reacts to (the input's name and the index parameter of
/// `#[on(x[n])]`), or a timeline (the call that hands its change).
enum Fed<'a> {
    Input(&'a Ident, Option<Ident>),
    Timeline(TokenStream),
}

/// The type of the change method `f` takes by reference, `T` of `change: &T`, if it takes one (one by value is
/// refused with its parameter, [`param`]).
fn change_type(f: &ImplItemFn) -> Option<Type> {
    f.sig.inputs.iter().find_map(|arg| match arg {
        FnArg::Typed(t) if matches!(&*t.pat, Pat::Ident(p) if p.ident == "change") => {
            Some(referent(&t.ty).clone())
        }
        _ => None,
    })
}

/// `T` of a shared reference `&T`, else `ty` itself.
fn referent(ty: &Type) -> &Type {
    match ty {
        Type::Reference(r) if r.mutability.is_none() => &r.elem,
        _ => ty,
    }
}

/// The input `name` of `inputs` that `#[on(..)]` names at `source`; an error where `Model` has no such input, or
/// it is polled or noted.
fn reacting<'a>(inputs: &'a [Input], name: &Ident, source: &Expr) -> syn::Result<&'a Input> {
    let input = (inputs.iter())
        .find(|i| i.name == *name)
        .ok_or_else(|| Error::new_spanned(source, "`#[on(x)]` names an input of `Model`"))?;
    if input.noted {
        return Err(Error::new_spanned(
            source,
            "a noted input's changes go to its `#[on_noted(x)]` reaction, not to `#[on(x)]`",
        ));
    }
    if !input.sampled {
        return Err(Error::new_spanned(
            source,
            "a polled input causes no reaction: `#[on(x)]` names a sampled input",
        ));
    }
    Ok(input)
}

/// The identifier `expr` is, if it is a plain path of one.
fn ident_of(expr: &Expr) -> Option<&Ident> {
    match expr {
        Expr::Path(p) if p.qself.is_none() => p.path.get_ident(),
        _ => None,
    }
}

/// What the call hands parameter `arg` of a reaction fed by `fed` (nothing for the receiver), by its name: a
/// change, a port index, and a stream's items come from the input's kept slot; a reaction to a timeline takes only
/// the timeline's change, from its trigger's generated method.
fn param(arg: &FnArg, fed: &Fed<'_>) -> Option<syn::Result<Param>> {
    let FnArg::Typed(t) = arg else { return None };
    let span = t.ty.span();
    // The call is the generated `react`'s parameter: its own identifier, not the span's (a register list's
    // `macro_rules!` keeps the call site's hygiene apart from the method's).
    let call = Ident::new("call", Span::call_site());
    let (input, index) = match fed {
        Fed::Input(x, n) => (Some(*x), n.as_ref()),
        Fed::Timeline(_) => (None, None),
    };
    let kept = |what: TokenStream| match input {
        Some(x) => Ok(quote_spanned!(span=> #call.call.inputs().#x.#what)),
        None => Err(Error::new_spanned(
            t,
            "a reaction to a timeline takes no port index and no items",
        )),
    };
    let refused = || {
        Error::new_spanned(
            t,
            "a reaction takes `fx`, the index of `#[on(x[n])]`, `change`, and `items`, by name",
        )
    };
    let Pat::Ident(p) = &*t.pat else {
        return Some(Err(refused()));
    };
    let name = &p.ident;
    let (rank, arg) = if name == "fx" {
        (0, Ok(quote!(fx)))
    } else if index.is_some_and(|n| n == name) {
        (1, kept(quote!(index(#call.call.port()))))
    } else if name == "change" {
        if !matches!(&*t.ty, Type::Reference(r) if r.mutability.is_none()) {
            return Some(Err(Error::new_spanned(
                t,
                "a reaction takes its change by reference: `change: &Change<T>`",
            )));
        }
        let change = match fed {
            Fed::Timeline(change) => Ok(quote!(&#change)),
            Fed::Input(..) => kept(quote!(change(#call.call.port()))),
        };
        (2, change)
    } else if name == "items" {
        (3, kept(quote!(items())))
    } else if name == "bus" && is_bus(&t.ty) {
        (4, Ok(quote_spanned!(span=> #call.call.bus())))
    } else {
        return Some(Err(refused()));
    };
    Some(arg.map(|arg| Param {
        rank,
        arg,
        at: name.span(),
    }))
}

/// Whether `ty` is `&mut dyn Bus` (with or without its path).
fn is_bus(ty: &Type) -> bool {
    let Type::Reference(r) = ty else { return false };
    let Type::TraitObject(object) = &*r.elem else {
        return false;
    };
    r.mutability.is_some()
        && matches!(object.bounds.first(), Some(syn::TypeParamBound::Trait(t))
            if t.path.segments.last().is_some_and(|s| s.ident == "Bus"))
}
