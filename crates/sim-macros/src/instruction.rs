//! `#[instruction(isa = I)]` on the `impl` of an instruction's struct: its `#[ir] fn operation(&self, isa: &I)` and
//! its `#[encoding]` functions become the `Instruction` implementation. The record holds the fields the operation
//! reads, in order of first use; each encoding's wrapper extracts the pattern's fields, calls the decode function,
//! and gives the record. An encoding whose pattern or parameters are wrong stays out of the entry: its own
//! `#[encoding]` reports it.

use proc_macro2::{Span, TokenStream};
use quote::{quote, quote_spanned};
use syn::parse::Parser;
use syn::spanned::Spanned;
use syn::{
    Attribute, FnArg, GenericArgument, ImplItem, ImplItemFn, Item, ItemImpl, Meta, PathArguments,
    ReturnType, Type,
};

use crate::pattern::{self, Pattern};
use crate::translate::{Context, Tx, err};

/// The most words of a record (`sim::desc::__private::MAX_ARGS`).
const MAX_ARGS: usize = 8;

const ISA: &str = "`#[instruction]` takes the ISA: `#[instruction(isa = I)]`";

/// The instruction `item` of the ISA `attr` (`isa = I`).
pub(crate) fn expand(attr: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    let isa = isa(attr)?;
    let mut item = inherent_impl(syn::parse2(item)?)?;
    let (operation, encodings, translation) = split(&mut item)?;
    let owner = (*item.self_ty).clone();
    let mut tx = Tx::new(Context::Operation {
        owner: Box::new(owner.clone()),
        isa: Box::new(isa.clone()),
        param: param(&operation, &isa)?,
    });
    tx.unit_block(
        &operation.block,
        "an operation has no value; end it with `;`",
    )?;
    if tx.fields.len() > MAX_ARGS {
        return err(
            operation.sig.ident.span(),
            "an operation reads at most 8 fields: a record holds 8 words",
        );
    }
    let fields = tx.fields.clone();
    let literal = crate::ir::literal(&tx.finish());
    let patterns: Vec<(&ImplItemFn, Pattern)> = encodings
        .iter()
        .filter_map(|f| pattern_of(f).map(|pattern| (f, pattern)))
        .collect();
    let entries: Vec<TokenStream> = patterns
        .iter()
        .map(|(f, pattern)| entry(&owner, f, pattern, &fields))
        .collect();
    let translated = translation
        .map(|t| translated(&owner, &t, &patterns))
        .transpose()?;
    let title = title(&item.attrs).unwrap_or_else(|| quote!(#owner).to_string());
    Ok(quote! {
        #item
        #translated
        impl ::sim::desc::Instruction for #owner {
            type Isa = #isa;
            const OPERATION: ::sim::desc::Ir<#isa, #owner, ()> = #literal;
            const ENTRY: ::sim::desc::InstructionEntry<#isa> = ::sim::desc::InstructionEntry::new(
                #title,
                <#owner as ::sim::desc::Instruction>::OPERATION.erase_input(),
                &[#(#entries),*],
            );
        }
    })
}

/// The `impl` of `item`: an inherent one without generic parameters.
fn inherent_impl(item: Item) -> syn::Result<ItemImpl> {
    let Item::Impl(item) = item else {
        return err(
            item.span(),
            "`#[instruction]` is on the `impl` of an instruction's struct",
        );
    };
    if item.trait_.is_some() {
        return err(
            item.span(),
            "`#[instruction]` is on the `impl` of an instruction's struct",
        );
    }
    if !item.generics.params.is_empty() {
        return err(
            item.generics.span(),
            "an instruction has no generic parameters",
        );
    }
    Ok(item)
}

/// The ISA of `isa = I`.
fn isa(attr: TokenStream) -> syn::Result<Type> {
    let mut isa = None;
    let parsed = syn::meta::parser(|meta| {
        if meta.path.is_ident("isa") && isa.is_none() {
            isa = Some(meta.value()?.parse::<Type>()?);
            Ok(())
        } else {
            Err(meta.error(ISA))
        }
    })
    .parse2(attr);
    match (parsed, isa) {
        (Ok(()), Some(isa)) => Ok(isa),
        _ => err(Span::call_site(), ISA),
    }
}

/// Whether `attrs` hold the attribute `name` (its path's last segment).
fn has(attrs: &[Attribute], name: &str) -> bool {
    attrs
        .iter()
        .any(|a| a.path().segments.last().is_some_and(|s| s.ident == name))
}

/// The names of a translated instruction's functions, which go into its `Translation` implementation.
const TRANSLATION: [&str; 3] = ["emit", "effects", "cost"];

/// A translated instruction's `emit`, `effects`, and `cost`.
struct Translated {
    emit: ImplItemFn,
    effects: ImplItemFn,
    cost: ImplItemFn,
}

/// The operation, taken out of the impl; the encodings, which stay; and the translation's functions, taken out.
fn split(item: &mut ItemImpl) -> syn::Result<(ImplItemFn, Vec<ImplItemFn>, Option<Translated>)> {
    let mut operation = None;
    let mut encodings = Vec::new();
    let mut translation: Vec<ImplItemFn> = Vec::new();
    for i in &item.items {
        match i {
            ImplItem::Fn(f) if f.sig.ident == "operation" => {
                if !has(&f.attrs, "ir") {
                    return err(f.sig.ident.span(), "the operation is an `#[ir]` function");
                }
                operation = Some(f.clone());
            }
            ImplItem::Fn(f) if has(&f.attrs, "encoding") => {
                returns_self(f)?;
                encodings.push(f.clone());
            }
            ImplItem::Fn(f) if TRANSLATION.iter().any(|name| f.sig.ident == name) => {
                translation.push(f.clone());
            }
            other => {
                return err(
                    other.span(),
                    "an instruction's `impl` holds its operation and its `#[encoding]` functions",
                );
            }
        }
    }
    item.items.retain(|i| {
        !matches!(i, ImplItem::Fn(f) if f.sig.ident == "operation" || TRANSLATION.iter().any(|name| f.sig.ident == name))
    });
    let translation = translated_fns(item, &translation)?;
    let Some(operation) = operation else {
        return err(
            item.self_ty.span(),
            "an instruction has an `#[ir] fn operation(&self, isa: &I)`",
        );
    };
    if encodings.is_empty() {
        return err(
            item.self_ty.span(),
            "an instruction has at least one `#[encoding]` function",
        );
    }
    Ok((operation, encodings, translation))
}

/// The three functions of a translated instruction, or none of them.
fn translated_fns(item: &ItemImpl, fns: &[ImplItemFn]) -> syn::Result<Option<Translated>> {
    if fns.is_empty() {
        return Ok(None);
    }
    let take = |name: &str| fns.iter().find(|f| f.sig.ident == name).cloned();
    match (take("emit"), take("effects"), take("cost")) {
        (Some(emit), Some(effects), Some(cost)) if fns.len() == 3 => Ok(Some(Translated {
            emit,
            effects,
            cost,
        })),
        _ => err(
            item.self_ty.span(),
            "a translated instruction has one `emit`, one `effects`, and one `cost`",
        ),
    }
}

/// The type behind the `&mut` of `emit`'s parameter: the ISA's emitter.
fn emitter(f: &ImplItemFn) -> syn::Result<Type> {
    let message = "the emitter is `fn emit(&self, x: &mut Emitter)`";
    match f.sig.inputs.iter().collect::<Vec<_>>().as_slice() {
        [FnArg::Receiver(_), FnArg::Typed(t)] => match &*t.ty {
            Type::Reference(r) if r.mutability.is_some() => Ok((*r.elem).clone()),
            _ => err(f.sig.span(), message),
        },
        _ => err(f.sig.span(), message),
    }
}

/// The return type of `f`, `effects` or `cost`.
fn returned(f: &ImplItemFn) -> syn::Result<Type> {
    match &f.sig.output {
        ReturnType::Type(_, ty) => Ok((**ty).clone()),
        ReturnType::Default => err(
            f.sig.span(),
            "`effects` and `cost` return the ISA's effects and cost class",
        ),
    }
}

/// The `Translation` and `Lowered` implementations of `owner`: its three functions and a lowering per encoding.
fn translated(
    owner: &Type,
    t: &Translated,
    patterns: &[(&ImplItemFn, Pattern)],
) -> syn::Result<TokenStream> {
    let (x, e, c) = (emitter(&t.emit)?, returned(&t.effects)?, returned(&t.cost)?);
    let (emit, effects, cost) = (&t.emit, &t.effects, &t.cost);
    let traits = quote!(#x, #e, #c);
    let lowerings = patterns.iter().map(|(f, pattern)| {
        let name = &f.sig.ident;
        let extracts = extracts(pattern);
        let insn = if pattern.fields.is_empty() {
            quote!(_)
        } else {
            quote!(insn)
        };
        quote! {
            |#insn| #owner::#name(#(#extracts),*).map(|x| {
                ::std::boxed::Box::new(x) as ::std::boxed::Box<dyn ::sim::desc::__private::Translation<#traits>>
            })
        }
    });
    Ok(quote! {
        impl ::sim::desc::__private::Translation<#traits> for #owner {
            #emit
            #effects
            #cost
        }
        impl ::sim::desc::__private::Lowered<#traits> for #owner {
            const LOWERINGS: &'static [::sim::desc::__private::Lowering<#traits>] = &[#(#lowerings),*];
        }
    })
}

/// The expressions that extract `pattern`'s fields from `insn`, in order.
fn extracts(pattern: &Pattern) -> Vec<TokenStream> {
    pattern
        .fields
        .iter()
        .map(|field| {
            let mask = u32::MAX >> (32 - field.width);
            let shift = field.shift;
            if shift == 0 {
                quote!(insn & #mask)
            } else {
                quote!((insn >> #shift) & #mask)
            }
        })
        .collect()
}

/// Checks that the encoding `f` returns `Decoded<Self>`.
fn returns_self(f: &ImplItemFn) -> syn::Result<()> {
    let ok = match &f.sig.output {
        ReturnType::Type(_, ty) => match &**ty {
            Type::Path(p) => p.path.segments.last().is_some_and(|s| {
                s.ident == "Decoded"
                    && matches!(&s.arguments, PathArguments::AngleBracketed(a)
                        if a.args.len() == 1
                            && matches!(&a.args[0], GenericArgument::Type(Type::Path(t)) if t.path.is_ident("Self")))
            }),
            _ => false,
        },
        ReturnType::Default => false,
    };
    if ok {
        Ok(())
    } else {
        err(f.sig.span(), "an encoding returns `Decoded<Self>`")
    }
}

/// The name of the operation's ISA parameter, checking its signature `fn operation(&self, isa: &I)`.
fn param(f: &ImplItemFn, isa: &Type) -> syn::Result<syn::Ident> {
    let message = "the operation is `fn operation(&self, isa: &I)`";
    let inputs: Vec<&FnArg> = f.sig.inputs.iter().collect();
    let ok_receiver = matches!(inputs.first(), Some(FnArg::Receiver(r)) if matches!(r.kind, syn::ReceiverKind::Reference(_, _, None)) && r.mutability.is_none());
    let typed = match inputs.as_slice() {
        [_, FnArg::Typed(t)] => Some(t),
        _ => None,
    };
    let name = typed.and_then(|t| match (&*t.pat, &*t.ty) {
        (syn::Pat::Ident(n), Type::Reference(r))
            if r.mutability.is_none() && same(&r.elem, isa) =>
        {
            Some(n.ident.clone())
        }
        _ => None,
    });
    match (ok_receiver, name, &f.sig.output) {
        (true, Some(name), ReturnType::Default) => Ok(name),
        _ => err(f.sig.span(), message),
    }
}

/// The instruction's name: its doc's first line up to its citation.
fn title(attrs: &[Attribute]) -> Option<String> {
    attrs.iter().find_map(|a| match &a.meta {
        Meta::NameValue(nv) if nv.path.is_ident("doc") => match &nv.value {
            syn::Expr::Lit(syn::ExprLit {
                lit: syn::Lit::Str(s),
                ..
            }) => Some(
                s.value()
                    .split(" [")
                    .next()
                    .unwrap_or_default()
                    .trim()
                    .to_owned(),
            ),
            _ => None,
        },
        _ => None,
    })
}

/// The pattern of the encoding `f`, if it and the parameters are right.
fn pattern_of(f: &ImplItemFn) -> Option<Pattern> {
    let tokens = f.attrs.iter().find_map(|a| match &a.meta {
        Meta::List(list)
            if list
                .path
                .segments
                .last()
                .is_some_and(|s| s.ident == "encoding") =>
        {
            Some(list.tokens.clone())
        }
        _ => None,
    })?;
    let pattern = pattern::parse(tokens, &f.sig.ident).ok()?;
    pattern::check_parameters(&pattern, &f.sig).ok()?;
    Some(pattern)
}

/// The `Encoding` of `f`: its name, its pattern, and its wrapper.
fn entry(owner: &Type, f: &ImplItemFn, pattern: &Pattern, fields: &[syn::Ident]) -> TokenStream {
    let (mask, value, bits) = (
        pattern.mask,
        pattern.value,
        u8::try_from(pattern.bits).unwrap_or(32),
    );
    let extracts = extracts(pattern);
    let mut words: Vec<TokenStream> = fields
        .iter()
        .map(|name| quote_spanned!(name.span()=> ::sim::desc::IrType::to_word(*((|s: &#owner| &s.#name) as fn(&#owner) -> &_)(&x))))
        .collect();
    words.resize(MAX_ARGS, quote!(0));
    let length = pattern.bits / 8;
    let name = &f.sig.ident;
    let label = name.to_string().to_uppercase();
    let x = if fields.is_empty() {
        quote!(_)
    } else {
        quote!(x)
    };
    let insn = if pattern.fields.is_empty() {
        quote!(_)
    } else {
        quote!(insn)
    };
    quote! {
        ::sim::desc::__private::Encoding::new(
            #label,
            ::sim::desc::__private::Pattern::new(#mask, #value, #bits),
            |#insn| #owner::#name(#(#extracts),*).map(|#x| ::sim::desc::__private::Record::new(
                &<#owner as ::sim::desc::Instruction>::ENTRY,
                [#(#words),*],
                #length,
            )),
        )
    }
}

/// Whether two types are written alike.
fn same(a: &Type, b: &Type) -> bool {
    quote!(#a).to_string() == quote!(#b).to_string()
}
