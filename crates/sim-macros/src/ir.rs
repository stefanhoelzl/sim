//! `#[ir]`: a function or method whose body becomes IR. The ISA's `step` and `reset` are roots, the constants
//! `STEP` and `RESET`; every other function is a helper, a `const fn` that adds its ops to its caller's builder.

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use syn::spanned::Spanned;
use syn::{FnArg, Ident, Item, ItemFn, Pat, ReceiverKind, ReturnType, Type};

use crate::translate::{Context, Tx, builder, err};

/// The function `item` as IR; `attr` is empty.
pub(crate) fn expand(attr: &TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    if !attr.is_empty() {
        return err(attr.span(), "`#[ir]` takes no arguments");
    }
    let item: Item = syn::parse2(item)?;
    let Item::Fn(f) = item else {
        return err(item.span(), "`#[ir]` is on a function or a method");
    };
    if !f.sig.generics.params.is_empty() {
        return err(
            f.sig.generics.span(),
            "an IR function has no generic parameters",
        );
    }
    let method = receiver(&f)?;
    if f.sig.ident == "step" || f.sig.ident == "reset" {
        root(&f, method)
    } else {
        helper(&f, method)
    }
}

/// Whether `f` is a method; its receiver is `&self`.
fn receiver(f: &ItemFn) -> syn::Result<bool> {
    match f.sig.inputs.first() {
        Some(FnArg::Receiver(r)) => match r.kind {
            ReceiverKind::Reference(_, _, None) if r.mutability.is_none() => Ok(true),
            _ => err(r.span(), "an IR method takes `&self`"),
        },
        _ => Ok(false),
    }
}

/// The value parameters of `f`: their names and types.
pub(crate) fn parameters(f: &syn::Signature) -> syn::Result<Vec<(Ident, Type)>> {
    let mut out = Vec::new();
    for input in &f.inputs {
        let FnArg::Typed(t) = input else { continue };
        let Pat::Ident(name) = &*t.pat else {
            return err(t.pat.span(), "a parameter is an identifier");
        };
        if matches!(&*t.ty, Type::Reference(_)) {
            return err(
                t.ty.span(),
                "a parameter is a value of the IR, not a reference",
            );
        }
        out.push((name.ident.clone(), (*t.ty).clone()));
    }
    Ok(out)
}

/// The number of values of a function's result of type `ty`.
fn arity(ty: &Type) -> usize {
    match ty {
        Type::Tuple(t) => t.elems.len(),
        _ => 1,
    }
}

/// The IR type of a result: `T` becomes `V<T>`, a tuple a tuple of them.
fn handle(ty: &Type) -> TokenStream {
    match ty {
        Type::Tuple(t) => {
            let elems = t.elems.iter().map(handle);
            quote!((#(#elems),*))
        }
        ty => quote!(::sim::desc::__private::V<#ty>),
    }
}

fn helper(f: &ItemFn, method: bool) -> syn::Result<TokenStream> {
    let mut tx = Tx::new(if method { Context::Isa } else { Context::Free });
    let params = parameters(&f.sig)?;
    let mut inputs = Vec::new();
    for (name, ty) in &params {
        tx.value(name);
        inputs.push(quote!(#name: ::sim::desc::__private::V<#ty>));
    }
    let (output, value) = result(&mut tx, f)?;
    let (attrs, vis, name) = (&f.attrs, &f.vis, &f.sig.ident);
    let b = builder();
    let body = tx.finish();
    Ok(quote! {
        #(#attrs)*
        #vis const fn #name(#b: &mut ::sim::desc::__private::Builder, #(#inputs),*) #output {
            #(#body)*
            #value
        }
    })
}

/// The result type of the helper `f` and the tokens of its value, its body translated by `tx`.
fn result(tx: &mut Tx, f: &ItemFn) -> syn::Result<(TokenStream, TokenStream)> {
    let ReturnType::Type(_, ty) = &f.sig.output else {
        tx.unit_block(&f.block, "the function has no value; end it with `;`")?;
        return Ok((quote!(), quote!()));
    };
    let Some(tail) = tx.stmts(&f.block)? else {
        return err(f.sig.output.span(), "the function ends with its value");
    };
    let values = tx.values(tail, arity(ty))?;
    let value = if values.len() == 1 {
        quote!(#(#values)*)
    } else {
        quote!((#(#values),*))
    };
    let h = handle(ty);
    Ok((quote!(-> #h), value))
}

/// Whether `ty` is an IR argument, `Ir<..>`.
fn is_argument(ty: &Type) -> bool {
    matches!(ty, Type::Path(p) if p.path.segments.last().is_some_and(|s| s.ident == "Ir"))
}

fn root(f: &ItemFn, method: bool) -> syn::Result<TokenStream> {
    let name = &f.sig.ident;
    if !method {
        return err(
            name.span(),
            format!("a root is a method of the ISA: `fn {name}(&self)`"),
        );
    }
    if !matches!(f.sig.output, ReturnType::Default) {
        return err(f.sig.output.span(), "a root has no value");
    }
    let mut tx = Tx::new(Context::Isa);
    let (mut arguments, mut inputs) = (0u8, 0u8);
    let mut types = Vec::new();
    let mut prelude = Vec::new();
    let b = builder();
    for (param, ty) in parameters(&f.sig)? {
        if is_argument(&ty) {
            tx.argument(&param, arguments);
            arguments += 1;
        } else {
            prelude.push(quote!(let #param = ::sim::desc::__private::ops::input(#b, #inputs);));
            tx.value(&param);
            inputs += 1;
        }
        types.push(ty);
    }
    tx.unit_block(&f.block, "a root has no value; end it with `;`")?;
    let mut body = prelude;
    body.extend(tx.finish());
    let constant = format_ident!("{}", name.to_string().to_uppercase(), span = name.span());
    let literal = literal(&body);
    let attrs = &f.attrs;
    Ok(quote! {
        #(#attrs)*
        const #constant: ::sim::desc::Ir<Self, (#(#types,)*), ()> = #literal;
    })
}

/// The `Ir` of a root whose builder runs `body`: its nodes built at compile time, its builder kept for a build at
/// run time. The struct literal keeps the shrunk nodes in a static; the body runs once for the length and once for
/// the nodes.
pub(crate) fn literal(body: &[TokenStream]) -> TokenStream {
    let b = builder();
    let root = Ident::new("__root", Span::call_site());
    let built = quote! {
        {
            let mut #root = ::sim::desc::__private::Builder::new();
            {
                let #b = &mut #root;
                #(#body)*
            }
            #root
        }
    };
    quote! {
        ::sim::desc::Ir {
            nodes: &#built.shrink::<{ #built.len() }>(),
            build: |#b: &mut ::sim::desc::__private::Builder| { #(#body)* },
            signature: ::core::marker::PhantomData,
        }
    }
}
