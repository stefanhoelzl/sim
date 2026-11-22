//! The triggers of a model module (time.md "Triggers on timelines"): an `#[on(<timeline expr>[, when = <expr>])]`
//! method reacts to each change of the timeline the expression builds. `ModelDef::trigger` hands the framework the
//! timeline's next change while the guard holds, and `ModelDef::react` runs the method there:
//!
//! ```text
//!  #[on(self.cnt().wraps(), when = self.preload_pending())] fn apply(&mut self, change: &Change<bool>)
//!        │
//!        ▼
//!  impl Model {
//!      fn __watch_apply(&self, at: Instant) -> Option<Watch> {
//!          (self.preload_pending()).then(|| Watch::of(&self.cnt().wraps(), at)) }
//!      fn __change_apply(&self, at: Instant) -> Change<bool> { change_at(&self.cnt().wraps(), at) }
//!  }
//!  fn trigger(&self, which, at) {
//!      match which { XReaction::Apply => self.__watch_apply(at), .. => None }
//!  }
//!  fn react(..) {
//!      match call.which { XReaction::Apply => self.apply(&self.__change_apply(call.call.due())), .. } }
//! ```
//! The change is the one at the entry's instant (`call.call.due()`), which lies before the action's where the entry
//! runs late. A guard that names `change` is a filter, and the watch applies it: on a `Seek` timeline of a finite
//! value only the changes that pass get an entry, and on any other timeline every change gets one and a change that
//! fails is no change of the watch, so its entry runs no action (ports.md "Details and edge cases"). The action of an
//! entry the open decided runs only where the watch, evaluated again at the entry's instant on the current state,
//! still has a change that passes: an earlier action of the instant may have moved the timeline.
//!
//! ```text
//!  #[on(self.cnt().reaches(5), when = !change.to())] fn left(&mut self)
//!        │
//!        ▼
//!  fn __watch_left(&self, at: Instant) -> Option<Watch> {
//!      use __private::{ChangeFilter as _, SeekFilter as _};
//!      let filtered = Filtered(&self.cnt().reaches(5));
//!      Some((&filtered).watch(at, |passing| { let change = &passing; !change.to() })) }
//!  fn react(..) {
//!      match call.which { XReaction::Left => if passes(self.__watch_left(call.call.due())) { self.left() }, .. } }
//! ```
//! The methods sit in an `impl Model` block, so a register field path in the expression or the guard is a field cell
//! as in any method.

use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, quote};
use syn::{Expr, Ident, Type};

use super::hidden;
use super::ports::{find, named};

/// The timeline of an `#[on(<timeline expr>)]` method, with its `when` guard.
pub(super) struct Trigger {
    timeline: Expr,
    guard: Option<Expr>,
    /// The guard's `change`, if it names it: then it is a filter.
    filter: Option<Ident>,
    /// The type of the method's `change` parameter, if it takes one.
    change: Option<Type>,
}

impl Trigger {
    /// The trigger on `timeline` with the guard `guard`, whose method takes a `change` of type `change`.
    pub(super) fn new(timeline: Expr, guard: Option<Expr>, change: Option<Type>) -> Self {
        let filter = (guard.as_ref()).and_then(|g| named(g, "change"));
        Self {
            timeline,
            guard,
            filter,
            change,
        }
    }

    /// The `GuardKind` of its `ReactionDef`.
    pub(super) fn guard_kind(&self) -> TokenStream {
        match (&self.guard, &self.filter) {
            (None, _) => quote!(None),
            (Some(_), Some(_)) => quote!(Filter),
            (Some(_), None) => quote!(Guard),
        }
    }

    /// The call that hands the method of trigger `method` its `change`, at its entry's instant.
    pub(super) fn change_call(method: &Ident) -> TokenStream {
        let call = hidden("change", method);
        quote!(self.#call(call.call.due()))
    }

    /// The arm of `ModelDef::react` for trigger `method` of variant `variant` in enum `name`, which calls the method
    /// with `args`: for a filter, only where its watch has a passing change at its entry's instant.
    pub(super) fn react_arm(
        &self,
        (name, variant): (&Ident, &Ident),
        method: &Ident,
        args: &[TokenStream],
    ) -> TokenStream {
        let call = quote!(self.#method(#(#args),*));
        if self.filter.is_some() {
            let watch = hidden("watch", method);
            let passes = quote!(::sim_periph::__private::passes(self.#watch(call.call.due())));
            quote!(#name::#variant => if #passes { #call })
        } else {
            quote!(#name::#variant => #call)
        }
    }

    /// The arm of `ModelDef::trigger` for trigger `method` of variant `variant` in enum `name`.
    pub(super) fn trigger_arm((name, variant): (&Ident, &Ident), method: &Ident) -> TokenStream {
        let watch = hidden("watch", method);
        quote!(#name::#variant => self.#watch(at))
    }

    /// The methods of `Model` trigger `method` calls: its watch, and its change if the method takes one. A filter
    /// is the watch's: `Filtered` picks the bounded search where the timeline can seek a finite value, and else
    /// takes every change and decides each one by the filter. Each takes the receiver the expressions name, so they
    /// resolve where the model's module comes through a register list's `macro_rules!` (`self` is hygienic there).
    pub(super) fn methods(&self, method: &Ident) -> TokenStream {
        let timeline = &self.timeline;
        let tokens = quote!(#timeline);
        let this = find(tokens, "self")
            .or_else(|| (self.guard.as_ref()).and_then(|g| find(g.to_token_stream(), "self")))
            .unwrap_or_else(|| Ident::new("self", Span::call_site()));
        let p = quote!(::sim_periph);
        let watch_of = quote!(#p::model::Watch::of(&#timeline, at));
        let watch = match (&self.guard, &self.filter) {
            (None, _) => quote!(::core::option::Option::Some(#watch_of)),
            (Some(guard), None) => quote!((#guard).then(|| #watch_of)),
            (Some(guard), Some(change)) => quote! {
                use #p::__private::{ChangeFilter as _, SeekFilter as _};
                let filtered = #p::__private::Filtered(&#timeline);
                ::core::option::Option::Some((&filtered).watch(at, |passing| {
                    let #change = &passing;
                    #guard
                }))
            },
        };
        let (watch_name, doc) = (
            hidden("watch", method),
            format!(" The timeline of `{method}` at `at`, while its guard holds."),
        );
        let change = self.change.as_ref().map(|ty| {
            let name = hidden("change", method);
            quote! {
                fn #name(&#this, at: #p::Instant) -> #ty {
                    #p::__private::change_at(&#timeline, at)
                }
            }
        });
        quote! {
            #[doc = #doc]
            fn #watch_name(&#this, at: #p::Instant) -> ::core::option::Option<#p::model::Watch> {
                #watch
            }
            #change
        }
    }
}

#[cfg(test)]
#[path = "trigger_tests.rs"]
mod tests;
