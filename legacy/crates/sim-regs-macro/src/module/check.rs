//! The access rules of a model's window (model.md "Access rules"), and the keys of the register-policy layer
//! (`DV3-model-check`): `check = <path>`, the model's access check, `unmapped = <variant>`, what an offset without a
//! register answers, and the register constants the check compares with.
//!
//! `#[access(REG.FIELD, REG, REG[n].FIELD, ..)] fn ..(&self, attrs: &NeutralAttrs) -> RegisterAccess<E>` marks an
//! access rule over the named fields (`REG` names all of a register's fields, `FIELD` all elements of a field
//! array). A rule that takes a third parameter gets the element of the register array the access goes to, typed by
//! the array's index type; its targets are register arrays only. A rule decides from the attributes and the model's
//! state. A rule over some fields of a register with a register read or write method is refused: the method is the
//! method of every field. The rule stays a method of `Model`; the generated
//! `RegisterMethods::RULES` runs, for the register an access goes to, each rule over its fields in source order
//! (`sim_periph::__private::rule`): the first `Refuse` ends the access, and a `Hide` hides the rule's fields.
//!
//! The check is a `&self` method `fn(&self, Option<RegId>, Attrs, AccessDir) -> Result<(), BusError>`; the
//! generated code converts the framework's form of it (`sim_periph::__private::access_check`). The register list
//! gets one constant per register in a module named after the list (`ppb_regs::STIR`): the `RegId` of a register,
//! the `RegArray` of a register array.
//!
//! ```text
//!  #[model(regs = ppb_regs, check = Model::check)]
//!        │
//!        ├─► mod ppb_regs { const STIR: RegId, .. }        (the register constants)
//!        └─► RegisterMethods::CHECK = Some(|m, at, attrs, write| access_check(Model::check, ..))
//!
//!  #[access(SECCFGR.SEC)] fn secure_only(..)
//!        └─► RegisterMethods::RULES: index 3 => rule(&mut hidden, SEC's bits, Model::secure_only(model, attrs))?
//! ```

use std::collections::BTreeMap;

use proc_macro2::{Literal, TokenStream};
use quote::{format_ident, quote};
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::{Error, Ident, ImplItem, ImplItemFn, ItemImpl, Path, Token, parse_quote};

use super::fields::{Regs, lower};
use super::hooks::{Target, mutable_receiver};
use super::{Options, private};

/// One register a rule covers: the register's first element index and element count, the bits of its named fields,
/// and the rule.
struct Covered {
    first: u32,
    count: u32,
    mask: u32,
    /// The bits of all the register's fields.
    all: u32,
    /// The register as the rule's first target names it.
    reg: Ident,
    rule: Ident,
    /// The index type of the register array, `usize` where the list names none, if the rule takes the element.
    element: Option<TokenStream>,
}

/// The access rules of a model, by the registers they cover.
#[derive(Default)]
pub(super) struct Rules(Vec<Covered>);

impl Rules {
    /// Takes the `#[access(..)]` attributes off the methods of `impls`, which stay methods of `Model`, and checks
    /// each rule's signature and its targets against `regs`.
    pub(super) fn take(impls: &mut [ItemImpl], regs: &Regs) -> syn::Result<Self> {
        let mut rules = Self::default();
        for f in impls.iter_mut().flat_map(|i| &mut i.items) {
            if let ImplItem::Fn(f) = f {
                rules.take_rule(f, regs)?;
            }
        }
        Ok(rules)
    }

    /// Takes the `#[access(..)]` attribute off `f`, if it has one, and adds the registers it covers.
    fn take_rule(&mut self, f: &mut ImplItemFn, regs: &Regs) -> syn::Result<()> {
        let Some(at) = f.attrs.iter().position(|a| a.path().is_ident("access")) else {
            return Ok(());
        };
        let attr = f.attrs.remove(at);
        let targets = Punctuated::<Target, Token![,]>::parse_terminated
            .parse2(attr.meta.require_list()?.tokens.clone())?;
        let indexed = signature(f)?;
        for target in &targets {
            self.add(covered(target, regs, f, indexed)?);
        }
        // An `allow`, not an `expect`: whether a rule reads `self`, and whether its memory system's attributes are
        // small and `Copy`, is up to the model, which the macro can't see; the signature is the one `#[access]`
        // takes.
        f.attrs.push(parse_quote! {
            #[allow(
                clippy::unused_self,
                clippy::trivially_copy_pass_by_ref,
                reason = "the signature `#[access]` takes"
            )]
        });
        Ok(())
    }

    /// An error where a rule covers only some fields of a register named in `whole`, the registers with a register
    /// read or write method (lower case): such a method is the method of every field, so a rule covers all of them.
    pub(super) fn refuse_partial(&self, whole: &[String]) -> syn::Result<()> {
        let partial = |c: &&Covered| c.mask & c.all != c.all;
        match self
            .0
            .iter()
            .filter(partial)
            .find(|c| whole.contains(&lower(&c.reg)))
        {
            None => Ok(()),
            Some(c) => Err(Error::new(
                c.reg.span(),
                "a rule over some fields of a register with a register read or write method: it covers the whole \
                 register, or the methods move to the fields",
            )),
        }
    }

    /// Adds the register `c` covers: to the bits of the same rule on the same register if it has some, so a rule
    /// runs once per access.
    fn add(&mut self, c: Covered) {
        match self
            .0
            .iter_mut()
            .find(|had| had.rule == c.rule && had.first == c.first)
        {
            Some(had) => had.mask |= c.mask,
            None => self.0.push(c),
        }
    }

    /// Whether a rule covers element `index`.
    pub(super) fn covers(&self, index: u32) -> bool {
        self.0
            .iter()
            .any(|c| (c.first..c.first + c.count).contains(&index))
    }

    /// `RegisterMethods::RULES` of the rules: per covered register, its rules in source order, and `None` for a
    /// register no rule covers; nothing without a rule (the trait's default, `None`, hides nothing and compiles every
    /// step of hiding out).
    pub(super) fn generate(&self) -> TokenStream {
        if self.0.is_empty() {
            return TokenStream::new();
        }
        let mut arms: BTreeMap<(u32, u32), Vec<TokenStream>> = BTreeMap::new();
        for c in &self.0 {
            arms.entry((c.first, c.count)).or_default().push(apply(c));
        }
        let arms = arms.iter().map(|(&(first, count), calls)| {
            let (lo, hi) = (
                Literal::usize_unsuffixed(first as usize),
                Literal::usize_unsuffixed((first + count - 1) as usize),
            );
            let range = if count == 1 {
                quote!(#lo)
            } else {
                quote!(#lo..=#hi)
            };
            quote!(#range => { #(#calls)* })
        });
        // One tail for every arm: a refusal breaks out of the block, an uncovered register returns `None` at once.
        quote! {
            const RULES: ::core::option::Option<
                fn(
                    &Self,
                    usize,
                    &::sim_periph::access::NeutralAttrs,
                ) -> ::core::option::Option<::core::result::Result<u32, ::sim_periph::BusError>>,
            > = ::core::option::Option::Some(|model, index, attrs| {
                let mut hidden = 0;
                let verdict = 'rules: {
                    match index {
                        #(#arms)*
                        _ => return ::core::option::Option::None,
                    }
                    ::core::result::Result::Ok(hidden)
                };
                ::core::option::Option::Some(verdict)
            });
        }
    }
}

/// The call of the rule of `c` and its effect on `hidden`, in the arm of `c`'s register.
fn apply(c: &Covered) -> TokenStream {
    // A rule over every field of a register covers the whole register, its reserved bits too: its mask is all bits,
    // so a `Hide` hides every addressed bit and no register method runs.
    let mask = if c.mask & c.all == c.all {
        u32::MAX
    } else {
        c.mask
    };
    let (p, rule, mask) = (private(), &c.rule, Literal::u32_unsuffixed(mask));
    // The element's type is the array's index type, as for the register methods (bus.rs), so a rule whose element
    // is another array's index type doesn't compile.
    let call = if let Some(ty) = &c.element {
        let element = if c.first == 0 {
            quote!(index)
        } else {
            let first = Literal::usize_unsuffixed(c.first as usize);
            quote!(index - #first)
        };
        quote!(Model::#rule(model, attrs, <#ty as #p::ElementIndex>::from_element(#element)))
    } else {
        quote!(Model::#rule(model, attrs))
    };
    quote! {
        if let ::core::result::Result::Err(e) = #p::rule(&mut hidden, #mask, #call) {
            break 'rules ::core::result::Result::Err(e);
        }
    }
}

/// Whether the rule `f` takes the element of a register array: `&self`, the attributes, and the element. An error
/// for another signature.
fn signature(f: &ImplItemFn) -> syn::Result<bool> {
    match (mutable_receiver(&f.sig), f.sig.inputs.len()) {
        (Some(false), 2) => Ok(false),
        (Some(false), 3) => Ok(true),
        _ => Err(Error::new_spanned(
            &f.sig,
            "an access rule takes `&self`, the attributes, and the element of a register array, nothing else",
        )),
    }
}

/// The register that `target` of the rule `f` (`indexed`: it takes the element) covers, checked against `regs`.
fn covered(target: &Target, regs: &Regs, f: &ImplItemFn, indexed: bool) -> syn::Result<Covered> {
    let (reg, first) = regs
        .reg(&lower(&target.reg))
        .ok_or_else(|| Error::new(target.reg.span(), "no such register in the register list"))?;
    if reg.array.is_some() != target.reg_index.is_some() {
        return Err(Error::new(
            target.reg.span(),
            "a register array is named `REG[n]`, a register `REG`",
        ));
    }
    let element = match (indexed, &reg.array) {
        (false, _) => None,
        (true, None) => {
            return Err(Error::new(
                target.reg.span(),
                "a rule that takes the element covers register arrays only",
            ));
        }
        (true, Some((dim, _))) => Some(
            dim.index
                .as_ref()
                .map_or_else(|| quote!(usize), |ty| quote!(#ty)),
        ),
    };
    let mask = match &target.field {
        None => u32::MAX,
        Some(name) => {
            if let Some(index) = &target.field_index {
                return Err(Error::new(
                    index.span(),
                    "a rule covers a field array whole: `FIELD`",
                ));
            }
            let field = reg
                .fields
                .iter()
                .find(|field| lower(&field.name) == lower(name))
                .ok_or_else(|| Error::new(name.span(), "no such field in the register"))?;
            (0..field.count()).fold(0, |mask, n| mask | field.mask(n))
        }
    };
    let all = reg.fields.iter().fold(0, |all, field| {
        (0..field.count()).fold(all, |all, n| all | field.mask(n))
    });
    Ok(Covered {
        first,
        count: reg.array.as_ref().map_or(1, |(dim, _)| dim.count),
        mask,
        all,
        reg: target.reg.clone(),
        rule: f.sig.ident.clone(),
        element,
    })
}

/// The `RegisterMethods` constants of the model options `options`: `UNMAPPED` and `CHECK`, where given.
pub(super) fn consts(options: &Options) -> TokenStream {
    let unmapped = options.unmapped.as_ref().map(|variant| {
        quote!(const UNMAPPED: ::sim_periph::regs::Unmapped = ::sim_periph::regs::Unmapped::#variant;)
    });
    let check = options.check.as_ref().map(|path| {
        let p = private();
        // The path keeps its span: a method of the wrong signature is an error there.
        quote! {
            const CHECK: ::core::option::Option<
                fn(
                    &Self,
                    ::core::option::Option<::sim_periph::regs::Access>,
                    ::sim_periph::Attrs,
                    bool,
                ) -> ::core::result::Result<(), ::sim_periph::BusError>,
            > = ::core::option::Option::Some(|model, at, attrs, write| {
                #p::access_check(#path, model, at, attrs, write)
            });
        }
    });
    quote!(#unmapped #check)
}

/// The image allowance `allow` of a register under the model options `options`, `ruled` if an access rule covers it:
/// under a check or a rule, only its view slot apart, so every access reaches the check and the rules.
pub(super) fn allowance(options: &Options, ruled: bool, allow: &TokenStream) -> TokenStream {
    if options.check.is_none() && !ruled {
        return allow.clone();
    }
    let p = private();
    quote!(#p::checked_allowance(#allow))
}

/// The register block of the registers `regs` ([`Regs::generate`]) and the module of their constants, named after
/// the list's macro `list`.
pub(super) fn block(list: Option<&Path>, regs: &Regs) -> TokenStream {
    let (block, ids) = (regs.generate(), ids(list, regs));
    quote!(#block #ids)
}

/// The module of the register constants of the registers `regs`, named after the list's macro `list` (its last
/// segment); nothing without a list.
fn ids(list: Option<&Path>, regs: &Regs) -> TokenStream {
    let Some(module) = list.and_then(|p| p.segments.last()) else {
        return TokenStream::new();
    };
    let module = &module.ident;
    let block = regs.block_name();
    let consts = regs.entries().map(|(reg, _)| {
        let name = &reg.name;
        let ty = match reg.array {
            None => format_ident!("RegId"),
            Some(_) => format_ident!("RegArray"),
        };
        quote!(pub(super) const #name: ::sim_periph::regs::#ty = super::#block::#name;)
    });
    let doc = format!(" The registers of `{module}`, for the model's access check.");
    quote! {
        #[doc = #doc]
        // An `allow`, not an `expect`: which constants the check names is up to the model (as for the register
        // accessors, hooks.rs).
        #[allow(
            dead_code,
            reason = "a register constant the model may not name"
        )]
        mod #module {
            #(#consts)*
        }
    }
}

#[cfg(test)]
#[path = "check_tests.rs"]
mod tests;
