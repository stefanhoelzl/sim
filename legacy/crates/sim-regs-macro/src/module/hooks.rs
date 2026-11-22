//! The read and write methods of a model (model.md "Read and write methods") and the register accessors (model.md
//! "Register accessors").
//!
//! `#[read(REG.FIELD)]`, `#[read(REG)]`, `#[write(..)]` (an array as `REG[n]`, a field array as `REG.FIELD[n]`) mark
//! the methods the bus calls. They move into the hidden trait `__hooks::Hooks`, which no model code has in scope,
//! so `self.txe()` doesn't compile; the generated code calls them as `<Model as __hooks::Hooks>::txe(self)`. A
//! field with a read method has no cell. A register that isn't an array, has at least one read method, and whose read
//! methods are all field read methods (no register read method, no field array) and take only `&self` (no `fx`, no
//! request), gets an accessor `self.isr()` whose view has one method per such field. A `&self` read method may take
//! `fx` to warn, only to warn (model.md "Effects"): any use of `fx` in it but
//! `fx.warn(..)` doesn't compile.

use proc_macro2::{Delimiter, TokenStream, TokenTree};
use quote::{ToTokens, format_ident, quote};
use syn::parse::{Parse, ParseStream};
use syn::{Attribute, Error, FnArg, Ident, ImplItem, ImplItemFn, ItemImpl, Token};

use super::check::Rules;
use super::describe::Description;
use super::fields::{Regs, lower, segment};

/// The target of a read or write method: `REG`, `REG[n]`, `REG.FIELD`, `REG[n].FIELD`, or `REG.FIELD[n]`.
pub(super) struct Target {
    pub(super) reg: Ident,
    /// The index name of a register array (`n` of `REG[n]`).
    pub(super) reg_index: Option<Ident>,
    pub(super) field: Option<Ident>,
    /// The index name of a field array (`n` of `FIELD[n]`).
    pub(super) field_index: Option<Ident>,
}

/// An optional `[n]`: the index name.
fn placeholder(input: ParseStream<'_>) -> syn::Result<Option<Ident>> {
    if !input.peek(syn::token::Bracket) {
        return Ok(None);
    }
    let inner;
    syn::bracketed!(inner in input);
    inner.parse().map(Some)
}

impl Parse for Target {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let reg = input.parse()?;
        let reg_index = placeholder(input)?;
        let (field, field_index) = if input.parse::<Token![.]>().is_ok() {
            (Some(input.parse()?), placeholder(input)?)
        } else {
            (None, None)
        };
        Ok(Self {
            reg,
            reg_index,
            field,
            field_index,
        })
    }
}

/// Which way the bus calls a method.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Way {
    Read,
    Write,
}

/// One read or write method.
pub(super) struct Method {
    pub(super) way: Way,
    pub(super) target: Target,
    pub(super) item: ImplItemFn,
}

impl Method {
    /// Whether the method takes `&mut self`.
    pub(super) fn mutates(&self) -> bool {
        mutable_receiver(&self.item.sig) == Some(true)
    }

    /// The name of the method's `fx: &mut Effects` parameter, if it takes one.
    fn effects(&self) -> Option<&syn::Pat> {
        self.item.sig.inputs.iter().find_map(|input| match input {
            FnArg::Typed(arg) if super::bus::is_effects(&arg.ty) => Some(&*arg.pat),
            _ => None,
        })
    }

    /// Whether the method takes `fx: &mut Effects`: an action, or a view that warns (model.md "Effects").
    pub(super) fn takes_effects(&self) -> bool {
        self.effects().is_some()
    }
}

/// An error where the view `m` (a `&self` read method) uses its `fx` other than in `fx.warn(..)`: a view takes `fx`
/// to warn only, so a read of it may be memoized (model.md "Effects"). A read of a value (`fx.value(..)`,
/// `Effects::value(fx, ..)`), a rebinding (`let e = fx;`), or a hand-over to a helper (`helper(fx)`) is refused, so
/// no path reaches the time.
fn view_reads_no_value(m: &Method) -> syn::Result<()> {
    let Some(syn::Pat::Ident(fx)) = m.effects().filter(|_| !m.mutates()) else {
        return Ok(());
    };
    match other_use(m.item.block.to_token_stream(), &fx.ident) {
        Some(span) => Err(Error::new(
            span,
            "a view takes `fx` to warn only, as `fx.warn(..)`: a view that depends on time returns a timeline",
        )),
        None => Ok(()),
    }
}

/// The span of the first use of `fx` in `tokens` that isn't the receiver of `fx.warn(..)`, `fx` being the name `fx`.
fn other_use(tokens: TokenStream, fx: &Ident) -> Option<proc_macro2::Span> {
    let tokens: Vec<TokenTree> = tokens.into_iter().collect();
    tokens.iter().enumerate().find_map(|(i, t)| match t {
        TokenTree::Group(g) => other_use(g.stream(), fx),
        TokenTree::Ident(name) if name == fx => {
            let warns = matches!(
                (tokens.get(i + 1), tokens.get(i + 2), tokens.get(i + 3)),
                (Some(TokenTree::Punct(dot)), Some(TokenTree::Ident(warn)), Some(TokenTree::Group(args)))
                    if dot.as_char() == '.' && warn == "warn" && args.delimiter() == Delimiter::Parenthesis
            );
            (!warns).then(|| name.span())
        }
        _ => None,
    })
}

/// The methods of a model: the `impl Model` blocks without their read and write methods, those methods, and the
/// access rules.
pub(super) struct Hooks {
    impls: Vec<ItemImpl>,
    methods: Vec<Method>,
    rules: Rules,
}

impl Hooks {
    /// Takes the access rules' attributes off their methods ([`Rules::take`]); takes the read and write methods out
    /// of `impls`, checks their targets against `regs`, and takes the cells of the fields with read methods away;
    /// gives `regs` the reset methods (`#[reset(REG)]`), which read the parameters of `description`; then rewrites
    /// the field paths of every method.
    pub(super) fn take(
        mut impls: Vec<ItemImpl>,
        regs: &mut Regs,
        description: &Description,
    ) -> syn::Result<Self> {
        let rules = Rules::take(&mut impls, regs)?;
        let mut methods = Vec::new();
        for imp in &mut impls {
            let items = std::mem::take(&mut imp.items);
            for item in items {
                match item {
                    ImplItem::Fn(mut f) => match reset_target(&mut f)? {
                        Some(target) => regs.reset_method(&target, f, description)?,
                        None => match method(f)? {
                            Ok(m) => methods.push(m),
                            Err(f) => imp.items.push(ImplItem::Fn(f)),
                        },
                    },
                    other => imp.items.push(other),
                }
            }
        }
        for (n, m) in methods.iter().enumerate() {
            check(m, regs)?;
            once(m, &methods[..n])?;
            view_reads_no_value(m)?;
            if m.way == Way::Read {
                // A field read method takes its field's cell away, a register read method every field's (`None`).
                regs.methods
                    .push((lower(&m.target.reg), m.target.field.as_ref().map(lower)));
            }
        }
        let whole: Vec<String> = methods
            .iter()
            .filter(|m| m.target.field.is_none())
            .map(|m| lower(&m.target.reg))
            .collect();
        rules.refuse_partial(&whole)?;
        regs.check_served()?;
        let kept = impls.iter_mut().flat_map(|i| i.items.iter_mut());
        for f in kept.filter_map(|item| match item {
            ImplItem::Fn(f) => Some(f),
            _ => None,
        }) {
            regs.rewrite(&mut f.block);
        }
        for m in &mut methods {
            regs.rewrite(&mut m.item.block);
        }
        Ok(Self {
            impls,
            methods,
            rules,
        })
    }

    /// The read and write methods.
    pub(super) fn methods(&self) -> &[Method] {
        &self.methods
    }

    /// The access rules.
    pub(super) const fn rules(&self) -> &Rules {
        &self.rules
    }

    pub(super) fn generate(&self, regs: &Regs) -> TokenStream {
        let impls = &self.impls;
        let sigs = self.methods.iter().map(|m| {
            let sig = &m.item.sig;
            quote!(#sig;)
        });
        let bodies = self.methods.iter().map(|m| {
            let ImplItemFn {
                attrs, sig, block, ..
            } = &m.item;
            quote!(#(#attrs)* #sig #block)
        });
        let accessors = self.accessors(regs);
        quote! {
            #(#impls)*

            /// The read and write methods, which only the bus calls.
            mod __hooks {
                use super::*;

                pub(super) trait Hooks {
                    #(#sigs)*
                }

                impl Hooks for Model {
                    #(#bodies)*
                }
            }

            #accessors
        }
    }

    /// The register accessors and their views.
    fn accessors(&self, regs: &Regs) -> TokenStream {
        let mut out = TokenStream::new();
        for reg in regs.names() {
            let of_reg: Vec<&Method> = self
                .methods
                .iter()
                .filter(|m| m.way == Way::Read && lower(&m.target.reg) == reg)
                .collect();
            let viewable = !of_reg.is_empty()
                && of_reg.iter().all(|m| {
                    m.target.field.is_some() && m.target.field_index.is_none() && !m.mutates()
                })
                && of_reg.iter().all(|m| m.item.sig.inputs.len() == 1)
                && !regs.is_array(&reg);
            if viewable {
                out.extend(view(&reg, &of_reg));
            }
        }
        out
    }
}

/// The accessor `fn reg(&self)` and its view, with one method per field read method of `methods`.
fn view(reg: &str, methods: &[&Method]) -> TokenStream {
    let accessor = segment(reg, proc_macro2::Span::call_site());
    let ty = format_ident!(
        "__{}View",
        super::describe::name_of(&Ident::new(reg, accessor.span()))
    );
    let fields = methods.iter().map(|m| {
        let field = m
            .target
            .field
            .as_ref()
            .map(|f| segment(&lower(f), f.span()));
        let method = &m.item.sig.ident;
        let output = &m.item.sig.output;
        let doc = format!(
            " The value of the field `{}` its read method gives.",
            m.item.sig.ident
        );
        quote! {
            #[doc = #doc]
            pub fn #field(&self) #output {
                <Model as __hooks::Hooks>::#method(self.0)
            }
        }
    });
    let doc = format!(" The register `{reg}`: its fields that have read methods.");
    quote! {
        #[doc = #doc]
        pub struct #ty<'a>(&'a Model);

        impl ::core::fmt::Debug for #ty<'_> {
            fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                f.write_str(#reg)
            }
        }

        impl #ty<'_> {
            #(#fields)*
        }

        impl Model {
            // An `allow`, not an `expect`: whether model code reads the accessor is up to the model, which the
            // macro can't see (as for the request types, fields.rs).
            #[allow(dead_code, reason = "a register accessor that model code may not read")]
            fn #accessor(&self) -> #ty<'_> {
                #ty(self)
            }
        }
    }
}

/// The target of `f`'s `#[reset(REG)]`, which marks a register's reset method, its attribute taken off; `None`
/// without one.
fn reset_target(f: &mut ImplItemFn) -> syn::Result<Option<Target>> {
    let Some(at) = f.attrs.iter().position(|a| a.path().is_ident("reset")) else {
        return Ok(None);
    };
    f.attrs.remove(at).parse_args().map(Some)
}

/// `f` as a read or write method (its `#[read]` or `#[write]` attribute taken off), or `f` back.
fn method(mut f: ImplItemFn) -> syn::Result<Result<Method, ImplItemFn>> {
    let (ours, kept): (Vec<Attribute>, Vec<Attribute>) = std::mem::take(&mut f.attrs)
        .into_iter()
        .partition(|a| a.path().is_ident("read") || a.path().is_ident("write"));
    f.attrs = kept;
    let mut ours = ours.into_iter();
    let Some(attr) = ours.next() else {
        return Ok(Err(f));
    };
    if let Some(second) = ours.next() {
        return Err(Error::new_spanned(
            second,
            "a method has one `#[read]` or `#[write]`",
        ));
    }
    let way = if attr.path().is_ident("read") {
        Way::Read
    } else {
        Way::Write
    };
    f.vis = syn::Visibility::Inherited;
    Ok(Ok(Method {
        way,
        target: attr.parse_args()?,
        item: f,
    }))
}

/// The target of `m` names a register of `regs` (and a field of it), either name in any case, with `[n]` exactly
/// where it is an array, and a write method's register is writable.
fn check(m: &Method, regs: &Regs) -> syn::Result<()> {
    let t = &m.target;
    let (reg, _) = regs
        .reg(&lower(&t.reg))
        .ok_or_else(|| Error::new(t.reg.span(), "no such register in the register list"))?;
    if reg.array.is_some() != t.reg_index.is_some() {
        return Err(Error::new(
            t.reg.span(),
            "a register array is named `REG[n]`, a register `REG`",
        ));
    }
    let writable = match &t.field {
        None => reg.fields.iter().any(|f| f.mode.writable()),
        Some(name) => {
            let field = reg
                .fields
                .iter()
                .find(|f| lower(&f.name) == lower(name))
                .ok_or_else(|| Error::new(name.span(), "no such field in the register"))?;
            if field.array.is_some() != t.field_index.is_some() {
                return Err(Error::new(
                    name.span(),
                    "a field array is named `FIELD[n]`, a field `FIELD`",
                ));
            }
            field.mode.writable()
        }
    };
    if m.way == Way::Write && !writable {
        return Err(Error::new(
            t.reg.span(),
            "`#[write]` on a target without bus-writable bits",
        ));
    }
    Ok(())
}

/// `m` is the only method of its way on its target among the methods `before` it: a register or a field has one
/// read method, a target one write method, so one method decides what the bus sees.
fn once(m: &Method, before: &[Method]) -> syn::Result<()> {
    let target = |m: &Method| (lower(&m.target.reg), m.target.field.as_ref().map(lower));
    if !before
        .iter()
        .any(|b| b.way == m.way && target(b) == target(m))
    {
        return Ok(());
    }
    let reg = &m.target.reg;
    let name = (m.target.field.as_ref()).map_or_else(|| reg.to_string(), |f| format!("{reg}.{f}"));
    let way = if m.way == Way::Read { "read" } else { "write" };
    let message = format!(
        "a second `#[{way}]` method of `{name}`: a register or a field has one read method, a target one write method"
    );
    Err(Error::new(reg.span(), message))
}

/// Whether the receiver is `&mut self` (`Some(false)` for `&self`, `None` for other receivers).
pub(super) fn mutable_receiver(sig: &syn::Signature) -> Option<bool> {
    match sig.inputs.first() {
        Some(FnArg::Receiver(syn::Receiver {
            kind: syn::ReceiverKind::Reference(_, _, mutability),
            ..
        })) => Some(mutability.is_some()),
        _ => None,
    }
}

#[cfg(test)]
#[path = "hooks_tests.rs"]
mod tests;
