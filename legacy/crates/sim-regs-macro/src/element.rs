//! `#[derive(Element)]` (memory-access.md "The element derive"): `impl sim_periph::__private::Element` for a path
//! element, its capability set and one shim per question and handler.
//!
//! A concrete type gets its capabilities from the trait probe (`sim_periph::__private::Probe`): every shim names
//! the probe's item, which resolves to the capability trait where the type implements it and to the probe's
//! fallback otherwise; a const check makes a type without any capability a build error. A generic type cannot be
//! probed (the probe does not know the type parameters), so it lists its capabilities, `#[element(guard,
//! timing)]`, and the impl requires the listed traits by bounds; unlisted capabilities are off. The list is
//! refused on a concrete type (the probe finds its capabilities).
//!
//! On the `struct Model` of a `#[model]` module (the name the module gives its model), the derive also makes the
//! module's description the path element (`sim_periph::FrontElement`, sealed): a segment takes the description,
//! and its slot holds the model.

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::punctuated::Punctuated;
use syn::{Attribute, DeriveInput, Error, Ident, Token};

/// The capabilities, in walk order: the `#[element(..)]` name, the trait and the probe's const.
const CAPS: [(&str, &str, &str); 7] = [
    ("translate", "Translate", "TRANSLATE"),
    ("guard", "Guard", "GUARD"),
    ("timing", "Timing", "TIMING"),
    ("reconcile", "Reconcile", "RECONCILE"),
    ("target", "Target", "TARGET"),
    ("shape", "Shape", "SHAPE"),
    ("observe", "Observe", "OBSERVE"),
];

/// `#[derive(Element)]`; errors become `compile_error!`.
pub(crate) fn derive(item: TokenStream) -> TokenStream {
    expand(item).unwrap_or_else(Error::into_compile_error)
}

fn expand(item: TokenStream) -> syn::Result<TokenStream> {
    let input: DeriveInput = syn::parse2(item)?;
    let listed = capability_list(&input.attrs)?;
    let generic = !input.generics.params.is_empty();
    match (generic, listed) {
        (false, None) => Ok(probed(&input)),
        (true, Some((_, listed))) => Ok(listed_impl(&input, &listed)),
        (false, Some((attr, _))) => Err(Error::new_spanned(
            attr,
            "#[element(..)] is for generic elements only: the derive finds the capabilities of a concrete type",
        )),
        (true, None) => Err(Error::new_spanned(
            &input.generics,
            "a generic element lists its capabilities, e.g. #[element(guard, timing)] (the trait probe cannot \
             see through type parameters)",
        )),
    }
}

/// The capability names of `#[element(..)]` with the attribute, `None` without one; an error for a second
/// attribute, an empty list, an unknown or a repeated name.
fn capability_list(attrs: &[Attribute]) -> syn::Result<Option<(&Attribute, Vec<Ident>)>> {
    let mut found = attrs.iter().filter(|a| a.path().is_ident("element"));
    let Some(attr) = found.next() else {
        return Ok(None);
    };
    if let Some(second) = found.next() {
        return Err(Error::new_spanned(
            second,
            "an element lists its capabilities in one #[element(..)]",
        ));
    }
    let names = attr.parse_args_with(Punctuated::<Ident, Token![,]>::parse_terminated)?;
    let mut listed: Vec<Ident> = Vec::new();
    for name in names {
        if !CAPS.iter().any(|(n, _, _)| name == n) {
            return Err(Error::new(
                name.span(),
                "unknown capability; expected translate, guard, timing, reconcile, target, shape or observe",
            ));
        }
        if listed.contains(&name) {
            return Err(Error::new(name.span(), "capability listed twice"));
        }
        listed.push(name);
    }
    if listed.is_empty() {
        return Err(Error::new_spanned(
            attr,
            "an element has at least one capability",
        ));
    }
    Ok(Some((attr, listed)))
}

/// The probe of a capability: through the fallback trait (`fallback`: the capability is off) or by the probe's
/// own item (the capability trait where implemented).
fn probe(fallback: bool) -> TokenStream {
    if fallback {
        quote!(<::sim_periph::__private::Probe<Self> as ::sim_periph::__private::Fallback<Self>>)
    } else {
        quote!(<::sim_periph::__private::Probe<Self>>)
    }
}

/// The `Caps` value and the shims, each capability `n` through `probes[n]`.
fn body(probes: &[TokenStream; 7]) -> TokenStream {
    let fields = CAPS.iter().zip(probes).map(|((name, _, konst), p)| {
        let (name, konst) = (format_ident!("{name}"), format_ident!("{konst}"));
        quote!(#name: #p::#konst)
    });
    let [tr, gu, ti, re, ta, sh, ob] = probes;
    let e = quote!(::sim_periph::element);
    let opt = quote!(::core::option::Option);
    quote! {
        const CAPS: ::sim_periph::__private::Caps = ::sim_periph::__private::Caps { #(#fields),* };
        fn __translate(&self, req: &#e::Req) -> #opt<#e::Cacheable<#e::Rewrite>> { #tr::translate(self, req) }
        fn __guard(&self, req: &#e::Req) -> #opt<#e::Cacheable<#e::Verdict>> { #gu::guard(self, req) }
        fn __guard_refused(&mut self, req: &#e::Request, verdict: #e::Verdict) {
            #gu::guard_refused(self, req, verdict)
        }
        fn __timing(&self, req: &#e::Req) -> #opt<#e::Cacheable<#e::Delay>> { #ti::timing(self, req) }
        fn __reconcile_pending(&self, req: &#e::Req) -> #opt<#e::Cacheable<bool>> {
            #re::reconcile_pending(self, req)
        }
        fn __reconcile(&mut self, req: &#e::Request, bus: &mut dyn ::sim_periph::Bus) {
            #re::reconcile(self, req, bus)
        }
        fn __target(&mut self, req: &#e::Req) -> #opt<#e::Lease<::sim_periph::Response>> {
            #ta::target(self, req)
        }
        fn __shape(&self, req: &#e::Req) -> #opt<#e::Cacheable<#e::Reshape>> { #sh::shape(self, req) }
        fn __observe_interest(&self, req: &#e::Req) -> #opt<#e::Cacheable<bool>> {
            #ob::observe_interest(self, req)
        }
        fn __observe(&self, seen: &#e::Seen, rec: &mut dyn #e::Record) { #ob::observe(self, seen, rec) }
    }
}

/// A concrete element: every capability through the probe, and the check that it has one; for the `Model` of a
/// `#[model]` module, its description is the path element ([`model_front`]).
fn probed(input: &DeriveInput) -> TokenStream {
    let name = &input.ident;
    let body = body(&[(); 7].map(|()| probe(false)));
    let message = format!(
        "`{name}` is an element without a capability: implement at least one of Translate, Guard, Timing, \
         Reconcile, Target, Shape, Observe"
    );
    let front = (name == "Model").then(|| model_front(name));
    quote! {
        const _: () = {
            use ::sim_periph::__private::Fallback as _;
            impl ::sim_periph::__private::Element for #name { #body }
            #front
            // compile-time: the derive cannot see trait impls, and the capability probe is a const
            ::core::assert!(
                <#name as ::sim_periph::__private::Element>::CAPS.any(),
                #message
            );
        };
    }
}

/// The path element of the `struct Model` `name` of a `#[model]` module: its description, named through the model
/// (the derive sees the struct only), whose slot holds the model the description creates.
fn model_front(name: &Ident) -> TokenStream {
    let description = quote!(<#name as ::sim_periph::model::ModelDef>::Description);
    quote! {
        impl ::sim_periph::__private::FrontElementSeal for #description {}

        impl ::sim_periph::FrontElement for #description {
            type Model = #name;

            fn into_model(self) -> #name {
                ::sim_periph::model::Description::create(&self)
            }
        }
    }
}

/// A generic element with its capability list: the listed capabilities, required by bounds; the rest off.
fn listed_impl(input: &DeriveInput, listed: &[Ident]) -> TokenStream {
    let name = &input.ident;
    let (generics, ty_generics, where_clause) = input.generics.split_for_impl();
    let on = CAPS.map(|(n, _, _)| listed.iter().any(|l| l == n));
    let bounds = CAPS
        .iter()
        .zip(on)
        .filter(|(_, on)| *on)
        .map(|((_, t, _), _)| {
            let t = format_ident!("{t}");
            quote!(#name #ty_generics: ::sim_periph::element::#t)
        });
    let existing = where_clause.iter().flat_map(|w| &w.predicates);
    let body = body(&on.map(|on| probe(!on)));
    quote! {
        impl #generics ::sim_periph::__private::Element for #name #ty_generics
        where #(#existing,)* #(#bounds),*
        { #body }
    }
}

#[cfg(test)]
#[path = "element_tests.rs"]
mod tests;
