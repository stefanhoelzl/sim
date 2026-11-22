//! A deferred writer (kept for GPDMA's beat engine until its rewrite): a `Deferral` field of `Model` and its
//! `#[catch_up]` method, `fn catch_up(&mut self, req: CatchUpRequest, bus: &mut dyn Bus)`, which the framework runs
//! to make the deferred accesses up to the catch-up's instant (`light-catch-up`). The two go together; the expansion
//! hands the field to `ModelDef::deferral` and calls the method from `ModelDef::on_catch_up`.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{Error, Ident, ImplItem, ItemImpl};

/// The deferred writer of a model: its `Deferral` field and its `#[catch_up]` method, both or neither.
pub(super) struct Deferred(Option<(Ident, Ident)>);

impl Deferred {
    /// Takes the `#[catch_up]` attribute off its method in `impls` and pairs the method with the `Deferral` field
    /// `field`; an error for a second `#[catch_up]`, or for one of the two without the other.
    pub(super) fn take(impls: &mut [ItemImpl], field: Option<Ident>) -> syn::Result<Self> {
        let mut method: Option<Ident> = None;
        for item in impls.iter_mut().flat_map(|i| i.items.iter_mut()) {
            let ImplItem::Fn(f) = item else { continue };
            let before = f.attrs.len();
            f.attrs.retain(|a| !a.path().is_ident("catch_up"));
            if f.attrs.len() == before {
                continue;
            }
            if method.is_some() {
                return Err(Error::new_spanned(
                    &f.sig.ident,
                    "a model has one `#[catch_up]` method",
                ));
            }
            method = Some(f.sig.ident.clone());
        }
        match (field, method) {
            (Some(field), Some(method)) => Ok(Self(Some((field, method)))),
            (None, None) => Ok(Self(None)),
            (Some(field), None) => Err(Error::new_spanned(
                field,
                "a `Deferral` field goes with a `#[catch_up]` method that makes the deferred accesses",
            )),
            (None, Some(method)) => Err(Error::new_spanned(
                method,
                "a `#[catch_up]` method goes with the `Deferral` field of the accesses it defers",
            )),
        }
    }

    /// `ModelDef::deferral` and `ModelDef::on_catch_up`: the field and the method, or `None` and nothing.
    pub(super) fn generate(&self) -> TokenStream {
        let (deferral, catch_up) = match &self.0 {
            Some((field, method)) => (
                quote!(::core::option::Option::Some(&mut self.#field)),
                quote! {
                    fn on_catch_up(&mut self, req: ::sim_periph::CatchUpRequest, bus: &mut dyn ::sim_periph::Bus) {
                        self.#method(req, bus);
                    }
                },
            ),
            None => (
                quote!(::core::option::Option::None),
                quote! {
                    fn on_catch_up(&mut self, _req: ::sim_periph::CatchUpRequest, _bus: &mut dyn ::sim_periph::Bus) {}
                },
            ),
        };
        quote! {
            fn deferral(&mut self) -> ::core::option::Option<&mut ::sim_periph::Deferral> {
                #deferral
            }

            #catch_up
        }
    }
}
