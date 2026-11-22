//! Alias registers (model.md "Read and write methods"): `#[alias(REG, offset = <expr>)]` on `struct
//! Model` makes an access to `REG` the same access to the register at the offset `expr` gives, such as TIM's
//! `DMAR` at `DCR.DBA` x 4. The framework forwards the access; the target's own methods and field modes serve it, as
//! for a bus access there. The alias register has no methods of its own and its storage is never read.
//!
//! ```text
//!  #[alias(DMAR, offset = u32::from(*self.dcr.dba) * 4)]
//!        │
//!        ▼
//!  fn alias(&self, index) -> Option<u32> {
//!      match index { 21 => Some({ u32::from(*field(..)) * 4 }), _ => None }
//!  }
//! ```
//!
//! The offset expression reads the model's cells, like a view: its field paths become field cells.

use proc_macro2::{Literal, TokenStream};
use quote::quote;
use syn::parse::{Parse, ParseStream};
use syn::{Attribute, Error, Expr, Ident, ItemStruct, Token};

use super::fields::{Regs, lower};
use super::hooks::Method;
use super::ports::receiver;

/// One `#[alias(REG, offset = <expr>)]`.
pub(super) struct Alias {
    reg: Ident,
    offset: Expr,
}

/// The refusal of a malformed alias.
const FORM: &str =
    "expected `#[alias(REG, offset = <expr>)]`: the alias register and the offset of its target";

impl Parse for Alias {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let reg: Ident = input.parse()?;
        input.parse::<Token![,]>()?;
        let key: Ident = input.parse()?;
        if key != "offset" {
            return Err(Error::new(key.span(), "expected `offset`"));
        }
        input.parse::<Token![=]>()?;
        let offset = input.parse()?;
        if !input.is_empty() {
            return Err(input.error("unexpected token after the offset"));
        }
        Ok(Self { reg, offset })
    }
}

/// The aliases of a model.
#[derive(Default)]
pub(super) struct Aliases(Vec<Alias>);

impl Aliases {
    /// Takes the `#[alias(..)]` attributes off `model`.
    pub(super) fn take(model: &mut ItemStruct) -> syn::Result<Self> {
        let (aliases, rest): (Vec<Attribute>, Vec<Attribute>) = std::mem::take(&mut model.attrs)
            .into_iter()
            .partition(|a| a.path().is_ident("alias"));
        model.attrs = rest;
        let parsed = aliases.iter().map(|a| {
            a.parse_args::<Alias>()
                .map_err(|e| Error::new(e.span(), format!("{e}; {FORM}")))
        });
        parsed.collect::<syn::Result<Vec<_>>>().map(Self)
    }

    /// The storage index of each alias register in `regs`; an error for a name no register has, an array, an
    /// `unmodeled` register, a register named twice, or one with read or write methods of its own (`methods`).
    pub(super) fn indices(&self, regs: &Regs, methods: &[Method]) -> syn::Result<Vec<u32>> {
        let mut indices = Vec::new();
        for alias in &self.0 {
            let name = lower(&alias.reg);
            let Some((reg, index)) = regs.reg(&name) else {
                return Err(Error::new(
                    alias.reg.span(),
                    "an alias names a register of the model's register list",
                ));
            };
            if reg.array.is_some() {
                return Err(Error::new(
                    alias.reg.span(),
                    "an alias register is no array",
                ));
            }
            if reg.unmodeled {
                return Err(Error::new(
                    alias.reg.span(),
                    "an alias register is no `unmodeled` register: the framework serves that one as storage",
                ));
            }
            if methods.iter().any(|m| lower(&m.target.reg) == name) {
                return Err(Error::new(
                    alias.reg.span(),
                    "an alias register has no read or write method: its target's serve it",
                ));
            }
            if indices.contains(&index) {
                return Err(Error::new(alias.reg.span(), "a register is aliased once"));
            }
            indices.push(index);
        }
        Ok(indices)
    }

    /// The body of `RegisterMethods::alias`: per alias register, its target's offset by the expression, the field
    /// paths in it rewritten for `regs`.
    pub(super) fn generate(&self, regs: &Regs, indices: &[u32]) -> TokenStream {
        let arms = self.0.iter().zip(indices).map(|(alias, index)| {
            let offset = &alias.offset;
            let mut block: syn::Block = syn::parse_quote!({ #offset });
            regs.rewrite(&mut block);
            let index = Literal::u32_unsuffixed(*index);
            quote!(#index => ::core::option::Option::Some(#block),)
        });
        // The `self` the expressions name: it resolves where the module comes through a register list's `macro_rules!`.
        let this = self.0.first().map_or_else(
            || quote!(self),
            |a| {
                let this = receiver(&a.offset);
                quote!(#this)
            },
        );
        quote! {
            fn alias(&#this, index: usize) -> ::core::option::Option<u32> {
                match index {
                    #(#arms)*
                    _ => ::core::option::Option::None,
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "alias_tests.rs"]
mod tests;
