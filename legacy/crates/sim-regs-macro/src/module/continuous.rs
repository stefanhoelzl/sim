//! The `#[continuous]` methods of a model module (time.md "Anchor continuity with `#[continuous]`"): the framework
//! owns each method's anchor, in a slot of the hidden field `__anchors`; the method's body becomes
//! `__continuous_<name>`, and `name(&self) -> Anchored<R>` serves the anchored form:
//!
//! ```text
//!  #[continuous] pub fn clk(&self) -> Clock { Clock::root().divide(*self.div) }
//!        │
//!        ▼
//!  struct __OscAnchors {
//!      clk: AnchorSlot<<Clock as Continuous>::Carried, <Clock as Anchorable>::Pending>,
//!  }
//!  impl Model {
//!      fn __continuous_clk(&self) -> Clock { .. }
//!      pub fn clk(&self) -> Anchored<Clock> {
//!          anchored(&self.__anchors.clk, 0, || self.__continuous_clk())
//!      }
//!      pub fn clk_mut(&mut self) -> AnchorMut<'_, ..> { anchor_mut(&mut self.__anchors.clk) }
//!  }
//!  ModelDef: type Anchors = __OscAnchors; CONTINUOUS = 1; commit_anchors;
//!            CLOCK_OUTPUTS = [Some(<port>)]
//! ```
//! A `pub` method that returns a `Clock` is a clock output: its port follows the value outputs' and the streams' in
//! the output port space. The visits of the cells end with `v.anchors(&mut self.__anchors)` ([`super::body`]).
//! `visit_clocks` visits the clock inputs (`Polled<Clock>` and `Sampled<Clock>` fields) with their input indices.
//! `#[survives(kind, ..)]` on a method keeps its anchor across a reset of those kinds; `restart_anchors(kind)`
//! restarts every other method's.

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote, quote_spanned};
use syn::{
    Attribute, Error, GenericArgument, Ident, ImplItem, ItemImpl, PathArguments, ReturnType, Type,
    Visibility,
};

use super::body::segment;
use super::describe::Description;
use super::hooks::mutable_receiver;
use super::outputs::{Outputs, Streams};
use super::ports::Input;

/// A `#[continuous] [pub] fn name(&self) -> R` method.
struct Method {
    name: Ident,
    vis: Visibility,
    docs: Vec<Attribute>,
    /// The form it returns, as written.
    form: Type,
    /// The reset kinds of `#[survives(kind, ..)]` on it.
    survives: Vec<Ident>,
}

impl Method {
    /// Whether it is a clock output: `pub`, returning a `Clock`.
    fn is_clock_output(&self) -> bool {
        matches!(self.vis, Visibility::Public(_))
            && segment(&self.form).is_some_and(|(name, _)| name == "Clock")
    }
}

/// The `#[continuous]` methods of a model, in method order, and the name of its slots struct.
pub(super) struct Continuous {
    methods: Vec<Method>,
    slots: Ident,
    /// The model's reset enum, `None` for a model with one reset kind.
    reset: Option<Ident>,
}

impl Continuous {
    /// Takes the `#[continuous]` methods out of `impls` (each stays as `__continuous_<name>`, private, without its
    /// docs) for the model of the description `description` with the reset enum `reset`; an error for another
    /// signature than `fn(&self) -> R`, or for `#[survives]` in a model with one reset kind.
    pub(super) fn take(
        impls: &mut [ItemImpl],
        description: &Ident,
        reset: Option<&Ident>,
    ) -> syn::Result<Self> {
        let mut methods = Vec::new();
        for item in impls.iter_mut().flat_map(|i| i.items.iter_mut()) {
            let ImplItem::Fn(f) = item else { continue };
            let Some(at) = (f.attrs.iter()).position(|a| a.path().is_ident("continuous")) else {
                continue;
            };
            f.attrs[at].meta.require_path_only()?;
            f.attrs.remove(at);
            let ReturnType::Type(_, form) = &f.sig.output else {
                return Err(signature(&f.sig.ident));
            };
            let by_ref = mutable_receiver(&f.sig) == Some(false);
            if !by_ref || f.sig.inputs.len() != 1 {
                return Err(signature(&f.sig.ident));
            }
            let (docs, kept) = std::mem::take(&mut f.attrs)
                .into_iter()
                .partition(|a| a.path().is_ident("doc"));
            f.attrs = kept;
            let survives = take_survives(&mut f.attrs, reset.is_some())?;
            methods.push(Method {
                name: f.sig.ident.clone(),
                vis: std::mem::replace(&mut f.vis, Visibility::Inherited),
                docs,
                form: (**form).clone(),
                survives,
            });
            f.sig.ident = body(&f.sig.ident);
            // The framework fixes the signature `fn(&self) -> R`, also for a form that reads no cell (a constant
            // clock). An `allow`, not an `expect`: whether the lint fires depends on the body, which the macro can't
            // see (as for the register accessors, hooks.rs).
            f.attrs.push(syn::parse_quote!(#[allow(
                clippy::unused_self,
                reason = "a #[continuous] method's signature is the framework's"
            )]));
        }
        Ok(Self {
            methods,
            slots: format_ident!("__{}Anchors", description),
            reset: reset.cloned(),
        })
    }

    /// The slots type of the field `__anchors`, `None` without a `#[continuous]` method.
    pub(super) fn field(&self) -> Option<&Ident> {
        (!self.methods.is_empty()).then_some(&self.slots)
    }

    /// The struct of the slots, one field per method, with its visit.
    fn slots_struct(&self) -> TokenStream {
        let slots = &self.slots;
        let types = self.methods.iter().map(slot_type);
        let names = self.methods.iter().map(|m| &m.name);
        let visits = names.clone();
        let p = quote!(::sim_periph::__private);
        quote! {
            /// The anchors of the model's `#[continuous]` methods (framework side).
            #[doc(hidden)]
            #[derive(Debug, Default, #p::serde::Serialize, #p::serde::Deserialize)]
            #[serde(crate = "::sim_periph::__private::serde")]
            pub struct #slots {
                #(#names: #types,)*
            }

            impl #p::AnchorSlots for #slots {
                fn visit(&mut self, v: &mut ::sim_periph::CellVisitor<'_>) {
                    #(::sim_periph::Cells::visit_cells(&mut self.#visits, v);)*
                }
            }
        }
    }

    /// The slots struct, the accessors, and the handles (nothing without a `#[continuous]` method).
    pub(super) fn generate(&self) -> TokenStream {
        if self.methods.is_empty() {
            return TokenStream::new();
        }
        let slots = self.slots_struct();
        let names: Vec<&Ident> = self.methods.iter().map(|m| &m.name).collect();
        let accessors = (self.methods.iter().enumerate()).map(|(i, m)| accessor(m, i));
        let handles = names.iter().map(|n| format_ident!("{}_mut", n));
        quote! {
            #slots

            impl Model {
                #(#accessors)*
            }

            // An accessor or a handle the model never calls is no dead code: the framework calls the accessors,
            // and every `#[continuous]` method gets its handle, whether or not an action uses it.
            const _: () = { #(let _ = Model::#names; let _ = Model::#handles;)* };
        }
    }

    /// The port handles of the clock outputs on the description `d` whose first clock output port is `first`: one
    /// method per clock output, named after it, that returns an `OutputHandle<D, Clock>` with the output's typed end
    /// (nothing without a clock output).
    pub(super) fn clock_handles(&self, d: &Description, first: &TokenStream) -> TokenStream {
        let outputs = self.methods.iter().filter(|m| m.is_clock_output());
        let methods: Vec<TokenStream> = (outputs.enumerate())
            .map(|(k, m)| {
                let (vis, part, name) = (&d.vis, &d.name, &m.name);
                let doc = format!(" The clock output `{name}`: `.to` wires it to clock inputs.");
                quote! {
                    #[doc = #doc]
                    #vis fn #name(&self) -> ::sim_periph::OutputHandle<#part, ::sim_periph::Clock> {
                        let port = #first + #k;
                        ::sim_periph::OutputHandle::clock(
                            &self.part,
                            ::sim_periph::describe::ModelClockOutput::new(port),
                        )
                    }
                }
            })
            .collect();
        if methods.is_empty() {
            return TokenStream::new();
        }
        let part = &d.name;
        quote! {
            impl #part {
                #(#methods)*
            }
        }
    }

    /// The names of the clock outputs, in method order: the order of their ports.
    fn clock_outputs(&self) -> Vec<&Ident> {
        (self.methods.iter())
            .filter(|m| m.is_clock_output())
            .map(|m| &m.name)
            .collect()
    }

    /// The members of `ModelDef` for the anchors and the clocks of a model whose clock inputs are among `inputs`
    /// and whose first clock output port is `first` (the count of the value and the stream output ports), and its
    /// output list, which ends with the clock outputs after the value outputs `values` and the streams `streams`
    /// (`ModelDef::OUTPUT_PORTS`, [`Outputs::port_list`]).
    pub(super) fn model_items(
        &self,
        inputs: &[Input],
        first: &TokenStream,
        (values, streams): (&Outputs, &Streams),
    ) -> TokenStream {
        let list = values.port_list(streams, &self.clock_outputs());
        let count = self.methods.len();
        let ty = self.field().map_or_else(|| quote!(()), |s| quote!(#s));
        let commit = self.commit();
        let restart = self.restart();
        let mut port = 0usize;
        let outputs = self.methods.iter().map(|m| {
            if m.is_clock_output() {
                port += 1;
                let k = port - 1;
                quote!(::core::option::Option::Some(#first + #k))
            } else {
                quote!(::core::option::Option::None)
            }
        });
        let outputs: Vec<TokenStream> = outputs.collect();
        let clock = self.continuous_clock();
        let clocks = visit_clocks(inputs);
        quote! {
            type Anchors = #ty;
            const CONTINUOUS: usize = #count;
            #commit
            #restart
            const CLOCK_OUTPUTS: &'static [::core::option::Option<usize>] = &[#(#outputs),*];
            #clock
            #clocks
            #list
        }
    }

    /// `restart_anchors(kind)`: the anchor of every method not marked to survive `kind` restarts (nothing, the
    /// default, without a `#[continuous]` method).
    fn restart(&self) -> TokenStream {
        if self.methods.is_empty() {
            return TokenStream::new();
        }
        let p = quote!(::sim_periph::__private);
        let restarts = self.methods.iter().map(|m| {
            let name = &m.name;
            let restart = quote!(#p::restart_anchor(&mut self.__anchors.#name););
            match (&self.reset, m.survives.as_slice()) {
                (Some(ty), kinds) if !kinds.is_empty() => {
                    quote!(if !::core::matches!(kind, #(#ty::#kinds)|*) { #restart })
                }
                _ => restart,
            }
        });
        let reads = self.methods.iter().any(|m| !m.survives.is_empty());
        let kind = if reads { quote!(kind) } else { quote!(_kind) };
        let ty = self
            .reset
            .as_ref()
            .map_or_else(|| quote!(()), |t| quote!(#t));
        quote! {
            fn restart_anchors(&mut self, #kind: #ty) {
                #(#restarts)*
            }
        }
    }

    /// `commit_anchors`: every red method evaluated as its memo before any is stored.
    fn commit(&self) -> TokenStream {
        let p = quote!(::sim_periph::__private);
        if self.methods.is_empty() {
            return quote!(fn commit_anchors(&mut self, _commit: &mut #p::AnchorCommit<'_>) {});
        }
        let value = |i: usize| format_ident!("carried_{}", i);
        let evaluations = self.methods.iter().enumerate().map(|(i, m)| {
            let (name, value) = (&m.name, value(i));
            quote!(let #value = commit.evaluate(#i, || self.#name());)
        });
        let stores = self.methods.iter().enumerate().map(|(i, m)| {
            let (name, value) = (&m.name, value(i));
            quote!(commit.store(#i, &mut self.__anchors.#name, #value);)
        });
        quote! {
            fn commit_anchors(&mut self, commit: &mut #p::AnchorCommit<'_>) {
                #(#evaluations)*
                #(#stores)*
            }
        }
    }

    /// `continuous_clock(index)`: the anchored clock of each clock output, by its method's index.
    fn continuous_clock(&self) -> TokenStream {
        let arms: Vec<TokenStream> = (self.methods.iter().enumerate())
            .filter(|(_, m)| m.is_clock_output())
            .map(|(i, m)| {
                let name = &m.name;
                quote!(#i => ::core::option::Option::Some(self.#name()),)
            })
            .collect();
        let index = if arms.is_empty() {
            quote!(_index)
        } else {
            quote!(index)
        };
        let body = if arms.is_empty() {
            quote!(::core::option::Option::None)
        } else {
            quote!(match index { #(#arms)* _ => ::core::option::Option::None })
        };
        quote! {
            fn continuous_clock(
                &self,
                #index: usize,
            ) -> ::core::option::Option<::sim_periph::Anchored<::sim_periph::Clock>> {
                #body
            }
        }
    }
}

/// `visit_clocks`: each clock input of `inputs` (a polled or a sampled `Clock` port) with its input index, in index
/// order.
fn visit_clocks(inputs: &[Input]) -> TokenStream {
    let visits: Vec<TokenStream> = (inputs.iter())
        .filter(|i| !i.noted && i.group.is_none() && i.connector.is_none())
        .filter(|i| segment(&i.value).is_some_and(|(name, _)| name == "Clock"))
        .map(|i| {
            let (index, name) = (usize::from(i.index), &i.name);
            quote!(visit(#index, &self.#name);)
        })
        .collect();
    let visit = if visits.is_empty() {
        quote!(_visit)
    } else {
        quote!(mut visit)
    };
    quote! {
        fn visit_clocks(
            &self,
            #visit: impl ::core::ops::FnMut(usize, &::sim_periph::Anchored<::sim_periph::Clock>),
        ) {
            #(#visits)*
        }
    }
}

/// Takes the `#[survives(kind, ..)]` attributes out of `attrs`: their kinds; an error where the model has one reset
/// kind (`kinds` false), as on a cell.
fn take_survives(attrs: &mut Vec<Attribute>, kinds: bool) -> syn::Result<Vec<Ident>> {
    let (survives, kept): (Vec<Attribute>, Vec<Attribute>) = std::mem::take(attrs)
        .into_iter()
        .partition(|a| a.path().is_ident("survives"));
    *attrs = kept;
    let mut all = Vec::new();
    for attr in &survives {
        all.extend(super::body::survives(attr, kinds)?);
    }
    Ok(all)
}

/// The name of the body of `#[continuous]` method `name`.
fn body(name: &Ident) -> Ident {
    super::hidden("continuous", name)
}

/// The error for a `#[continuous]` method `name` of another signature.
fn signature(name: &Ident) -> Error {
    Error::new(
        name.span(),
        "a `#[continuous]` method is `fn(&self) -> R`, `R` a `Clock`, a `Counter`, or a `Latch`",
    )
}

/// The type of the slot of method `m`: the carried part and the queued action of its form.
fn slot_type(m: &Method) -> TokenStream {
    let form = unnamed(&m.form);
    let p = quote!(::sim_periph::__private);
    quote_spanned! {m.name.span()=>
        #p::AnchorSlot<
            <#form as ::sim_periph::time::Continuous>::Carried,
            <#form as #p::Anchorable>::Pending,
        >
    }
}

/// The accessor `name(&self) -> Anchored<R>` and the handle `name_mut(&mut self)` of method `m`, at `index`.
fn accessor(m: &Method, index: usize) -> TokenStream {
    let (name, vis, docs, form) = (&m.name, &m.vis, &m.docs, &m.form);
    let (body, handle, pending) = (body(name), format_ident!("{}_mut", name), unnamed(form));
    let p = quote!(::sim_periph::__private);
    let this = Ident::new("self", Span::call_site());
    let handle_doc = format!(
        " The handle of [`Self::{name}`] for actions: a load of a counter or a restart of a clock at the action's \
         instant; a latch's handle offers no method."
    );
    quote! {
        #(#docs)*
        #[must_use]
        #vis fn #name(&#this) -> ::sim_periph::time::Anchored<#form> {
            #p::anchored(&#this.__anchors.#name, #index, || #this.#body())
        }

        #[doc = #handle_doc]
        #vis fn #handle(&mut #this) -> ::sim_periph::time::AnchorMut<'_, <#pending as #p::Anchorable>::Pending> {
            #p::anchor_mut(&mut #this.__anchors.#name)
        }
    }
}

/// `ty` with every `impl Trait` replaced by the framework's `Unnamed` source: the type a `#[continuous]` method's
/// slot is named by (a latch's carried part doesn't depend on its source).
fn unnamed(ty: &Type) -> Type {
    let mut ty = ty.clone();
    replace_impl(&mut ty);
    ty
}

fn replace_impl(ty: &mut Type) {
    match ty {
        Type::ImplTrait(_) => *ty = syn::parse_quote!(::sim_periph::__private::Unnamed),
        Type::Path(p) => {
            let args =
                (p.path.segments.iter_mut()).filter_map(|segment| match &mut segment.arguments {
                    PathArguments::AngleBracketed(args) => Some(args.args.iter_mut()),
                    _ => None,
                });
            for arg in args.flatten() {
                if let GenericArgument::Type(t) = arg {
                    replace_impl(t);
                }
            }
        }
        Type::Paren(p) => replace_impl(&mut p.elem),
        Type::Group(g) => replace_impl(&mut g.elem),
        _ => {}
    }
}

#[cfg(test)]
#[path = "continuous_tests.rs"]
mod tests;
