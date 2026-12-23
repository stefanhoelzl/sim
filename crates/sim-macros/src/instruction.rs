//! `#[instruction(isa = I)]` on the `impl` of an instruction's struct: its `#[encoding]` decode functions become the
//! `Instruction` implementation, its entry of the ISA's decode tables; its `emit`, `effects`, and `cost`, and its
//! `facts` where it states them, the translator's `Translation` of an instance, with a lowering per encoding. Each
//! encoding's wrapper gives each of the pattern's fields its type's value of its bits, joined in pattern order, and
//! calls the decode function; the entry lists the fields, each its name, its parts, and its type's kind, and gives a
//! word's facts through a second wrapper, which decodes the word again, off the lowerings. An encoding whose pattern or
//! parameters are wrong stays out of the entry: its own `#[encoding]` reports it.

use proc_macro2::{Literal, Span, TokenStream};
use quote::quote;
use syn::parse::Parser;
use syn::spanned::Spanned;
use syn::{
    Attribute, FnArg, GenericArgument, ImplItem, ImplItemFn, Item, ItemImpl, Meta, PathArguments,
    ReturnType, Type,
};

use crate::err;
use crate::pattern::{self, Field, Pattern};

const ISA: &str = "`#[instruction]` takes the ISA: `#[instruction(isa = I)]`";

/// The instruction `item` of the ISA `attr` (`isa = I`).
pub(crate) fn expand(attr: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    let isa = isa(attr)?;
    let mut item = inherent_impl(syn::parse2(item)?)?;
    let (encodings, translation) = split(&mut item)?;
    let owner = (*item.self_ty).clone();
    let patterns: Vec<(&ImplItemFn, Pattern)> = encodings
        .iter()
        .filter_map(|f| pattern_of(f).map(|pattern| (f, pattern)))
        .collect();
    let traits = traits(&translation)?;
    let entries: Vec<TokenStream> = patterns
        .iter()
        .map(|(f, pattern)| entry((&owner, &isa, &traits), f, pattern))
        .collect();
    let translated = translated((&owner, &isa, &traits), &translation, &patterns);
    let title = title(&item.attrs).unwrap_or_else(|| quote!(#owner).to_string());
    Ok(quote! {
        #item
        #translated
        impl ::sim::desc::Instruction for #owner {
            type Isa = #isa;
            const ENTRY: ::sim::desc::InstructionEntry<#isa> =
                ::sim::desc::InstructionEntry::new(#title, &[#(#entries),*]);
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

/// The names of an instruction's functions, which go into its `Translation` implementation.
const TRANSLATION: [&str; 4] = ["emit", "effects", "cost", "facts"];

/// An instruction's `emit`, `effects`, and `cost`, and its `facts` if it states them.
struct Translated {
    emit: ImplItemFn,
    effects: ImplItemFn,
    cost: ImplItemFn,
    facts: Option<ImplItemFn>,
}

/// The encodings, which stay in the impl, and the translation's functions, taken out.
fn split(item: &mut ItemImpl) -> syn::Result<(Vec<ImplItemFn>, Translated)> {
    let mut encodings = Vec::new();
    let mut translation: Vec<ImplItemFn> = Vec::new();
    for i in &item.items {
        match i {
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
                    "an instruction's `impl` holds its `emit`, `effects`, `cost`, `facts`, and `#[encoding]` functions",
                );
            }
        }
    }
    item.items.retain(
        |i| !matches!(i, ImplItem::Fn(f) if TRANSLATION.iter().any(|name| f.sig.ident == name)),
    );
    let translation = translated_fns(item, &translation)?;
    if encodings.is_empty() {
        return err(
            item.self_ty.span(),
            "an instruction has at least one `#[encoding]` function",
        );
    }
    Ok((encodings, translation))
}

/// The three functions of an instruction, and its `facts` if it states them.
fn translated_fns(item: &ItemImpl, fns: &[ImplItemFn]) -> syn::Result<Translated> {
    let take = |name: &str| fns.iter().find(|f| f.sig.ident == name).cloned();
    let facts = take("facts");
    match (take("emit"), take("effects"), take("cost")) {
        (Some(emit), Some(effects), Some(cost))
            if fns.len() == 3 + usize::from(facts.is_some()) =>
        {
            Ok(Translated {
                emit,
                effects,
                cost,
                facts,
            })
        }
        _ => err(
            item.self_ty.span(),
            "an instruction has one `emit`, one `effects`, and one `cost`, and at most one `facts`",
        ),
    }
}

/// The type behind the `&mut` of `emit`'s parameter: the architecture's emitter.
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

/// The types of an instruction's translation: its emitter, its effects, and its cost class.
struct Traits {
    x: Type,
    e: Type,
    c: Type,
}

/// The types of `t`'s functions.
fn traits(t: &Translated) -> syn::Result<Traits> {
    Ok(Traits {
        x: emitter(&t.emit)?,
        e: returned(&t.effects)?,
        c: returned(&t.cost)?,
    })
}

/// The path of `owner`'s `Translation` of `traits`.
fn translation_of(owner: &Type, Traits { x, e, c }: &Traits) -> TokenStream {
    quote!(<#owner as ::sim::desc::__private::Translation<#x, #e, #c>>)
}

/// The `Translation` and `Lowered` implementations of `owner` of `isa`: its functions and a lowering per encoding.
fn translated(
    (owner, isa, traits): (&Type, &Type, &Traits),
    t: &Translated,
    patterns: &[(&ImplItemFn, Pattern)],
) -> TokenStream {
    let Traits { x, e, c } = traits;
    let (emit, effects, cost, facts) = (&t.emit, &t.effects, &t.cost, &t.facts);
    let translation = translation_of(owner, traits);
    let lowerings = patterns.iter().map(|(f, pattern)| {
        let name = &f.sig.ident;
        let extracts = extracts(pattern, isa);
        let insn = word(pattern);
        // The word decodes again where the instance is written, into a value on the stack: no allocation; it decoded
        // before, to the instance (redecode-succeeds).
        quote! {{
            const DECODE: fn(u32) -> ::sim::desc::Decoded<#owner> = |#insn| #owner::#name(#(#extracts),*);
            const EMIT: fn(u32, &mut #x) = |insn, x| {
                #[expect(
                    clippy::expect_used,
                    reason = "invariant-not-enforced: redecode-succeeds (the word decoded to the instance before)"
                )]
                let decoded = DECODE(insn).expect("the word decodes again");
                #translation::emit(&decoded, x);
            };
            |insn| DECODE(insn).map(|decoded| ::sim::desc::__private::Instance::new(
                insn,
                #translation::effects(&decoded),
                #translation::cost(&decoded),
                EMIT,
            ))
        }}
    });
    let lowered = quote!(fn(u32, &mut #x), #e, #c);
    quote! {
        impl ::sim::desc::__private::Translation<#x, #e, #c> for #owner {
            #emit
            #effects
            #cost
            #facts
        }
        impl ::sim::desc::__private::Lowered<#lowered> for #owner {
            const LOWERINGS: &'static [::sim::desc::__private::Lowering<#lowered>] = &[#(#lowerings),*];
        }
    }
}

/// The expressions that give `pattern`'s fields from `insn`, in order: each its type's value of its bits, the ISA
/// `isa`'s `Field` of the field's width.
fn extracts(pattern: &Pattern, isa: &Type) -> Vec<TokenStream> {
    pattern
        .fields
        .iter()
        .map(|field| {
            let (ty, bits) = (&field.ty, bits(field));
            let width = Literal::u32_unsuffixed(field.width());
            quote!(<#ty as ::sim::desc::Field<#isa, #width>>::from_bits(#bits))
        })
        .collect()
}

/// The bits of `field` in `insn`: its parts joined in pattern order, the first highest.
fn bits(field: &Field) -> TokenStream {
    let mut below = field.width();
    let parts = field.parts.iter().map(|&(shift, width)| {
        below -= width;
        let mask = u32::MAX >> (32 - width);
        let part = if shift == 0 {
            quote!(insn & #mask)
        } else {
            quote!((insn >> #shift) & #mask)
        };
        if below == 0 {
            part
        } else {
            quote!((#part) << #below)
        }
    });
    quote!(#(#parts)|*)
}

/// The fields of `pattern` as `Encoding::fields` gives them: each its name, its parts, and its type's kind.
fn fields(pattern: &Pattern, isa: &Type) -> Vec<TokenStream> {
    pattern
        .fields
        .iter()
        .map(|field| {
            let (ty, name) = (&field.ty, field.name.to_string());
            let width = Literal::u32_unsuffixed(field.width());
            let parts = field
                .parts
                .iter()
                .map(|(shift, width)| quote!((#shift, #width)));
            quote!(::sim::desc::__private::EncodingField::new(
                #name,
                &[#(#parts),*],
                <#ty as ::sim::desc::Field<#isa, #width>>::KIND,
            ))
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

/// The `Encoding` of `f` of the instruction `owner` of `isa` translated by `traits`: its name, its pattern, its
/// fields, its wrapper, and the wrapper of its facts.
fn entry(
    (owner, isa, traits): (&Type, &Type, &Traits),
    f: &ImplItemFn,
    pattern: &Pattern,
) -> TokenStream {
    let (extracts, fields) = (extracts(pattern, isa), fields(pattern, isa));
    let length = pattern.bits / 8;
    let name = &f.sig.ident;
    let label = name.to_string().to_uppercase();
    let insn = word(pattern);
    let translation = translation_of(owner, traits);
    let pattern_tokens = pattern_tokens(pattern);
    quote! {
        ::sim::desc::__private::Encoding::new(
            #label,
            #pattern_tokens,
            &[#(#fields),*],
            |#insn| #owner::#name(#(#extracts),*).map(|_| ::sim::desc::__private::Record::new(
                &<#owner as ::sim::desc::Instruction>::ENTRY,
                #length,
            )),
            |#insn| #owner::#name(#(#extracts),*).map(|decoded| #translation::facts(&decoded)),
        )
    }
}

/// The `Pattern` of `pattern`: its fixed bits, its width, and its SEE where it has one.
fn pattern_tokens(pattern: &Pattern) -> TokenStream {
    let (mask, value, bits) = (
        pattern.mask,
        pattern.value,
        u8::try_from(pattern.bits).unwrap_or(32),
    );
    let new = quote!(::sim::desc::__private::Pattern::new(#mask, #value, #bits));
    match pattern.see {
        Some((see_mask, see_value)) => quote!(#new.see(#see_mask, #see_value)),
        None => new,
    }
}

/// The parameter of a wrapper of `pattern`'s encoding: the word, or `_` where the pattern has no field to extract.
fn word(pattern: &Pattern) -> TokenStream {
    if pattern.fields.is_empty() {
        quote!(_)
    } else {
        quote!(insn)
    }
}
