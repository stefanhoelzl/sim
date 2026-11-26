//! An encoding's pattern, `#[encoding(parts...)]`: binary literals are fixed bits, their width from their digits;
//! `name[width]` are fields. A pattern has 16 or 32 bits, and its decode function's parameters are its fields, by
//! name and in order, each a `u32`.

use proc_macro2::{Span, TokenStream};
use syn::parse::{ParseStream, Parser};
use syn::spanned::Spanned;
use syn::{FnArg, Ident, LitInt, Pat, Signature, Token, Type, bracketed};

/// A field of a pattern.
pub(crate) struct Field {
    pub(crate) name: Ident,
    pub(crate) width: u32,
    /// The bit of the instruction its lowest bit is.
    pub(crate) shift: u32,
}

/// A pattern: its width, its fixed bits and their values, and its fields.
pub(crate) struct Pattern {
    pub(crate) bits: u32,
    pub(crate) mask: u32,
    pub(crate) value: u32,
    pub(crate) fields: Vec<Field>,
}

/// One part of a pattern.
enum Part {
    Fixed { value: u32, width: u32 },
    Field { name: Ident, width: u32 },
}

fn err<T>(span: Span, message: impl core::fmt::Display) -> syn::Result<T> {
    Err(syn::Error::new(span, message))
}

const BINARY: &str = "fixed bits are a binary literal `0b...`";

/// Fixed bits: a binary literal without a suffix.
fn fixed(lit: &LitInt) -> syn::Result<Part> {
    let text = lit.to_string().replace('_', "");
    let Some(digits) = text.strip_prefix("0b") else {
        return err(lit.span(), BINARY);
    };
    if digits.is_empty() || digits.len() > 32 || !digits.chars().all(|c| c == '0' || c == '1') {
        return err(lit.span(), BINARY);
    }
    let value = digits.chars().fold(0, |v, c| v << 1 | u32::from(c == '1'));
    let width = u32::try_from(digits.len()).unwrap_or(32);
    Ok(Part::Fixed { value, width })
}

/// A field: `name[width]`.
fn field(input: ParseStream<'_>, name: Ident) -> syn::Result<Part> {
    let message = "a field is `name[width]`, fixed bits a binary literal `0b...`";
    if !input.peek(syn::token::Bracket) {
        return err(name.span(), message);
    }
    let content;
    bracketed!(content in input);
    let width: LitInt = content.parse()?;
    let width: u32 = width.base10_parse()?;
    if !(1..=32).contains(&width) {
        return err(name.span(), "a field is 1 to 32 bits wide");
    }
    Ok(Part::Field { name, width })
}

fn parts(input: ParseStream<'_>) -> syn::Result<Vec<Part>> {
    let mut parts = Vec::new();
    while !input.is_empty() {
        parts.push(if let Ok(lit) = input.parse::<LitInt>() {
            fixed(&lit)?
        } else {
            let name: Ident = input.parse()?;
            field(input, name)?
        });
        if !input.is_empty() {
            input.parse::<Token![,]>()?;
        }
    }
    Ok(parts)
}

/// The pattern of the encoding `name`, from the attribute's tokens.
pub(crate) fn parse(attr: TokenStream, name: &Ident) -> syn::Result<Pattern> {
    let parts = parts.parse2(attr)?;
    let bits: u32 = parts
        .iter()
        .map(|p| match p {
            Part::Fixed { width, .. } | Part::Field { width, .. } => *width,
        })
        .sum();
    if bits != 16 && bits != 32 {
        return err(
            name.span(),
            format!("the pattern of `{name}` has {bits} bits; an encoding has 16 or 32"),
        );
    }
    let mut pattern = Pattern {
        bits,
        mask: 0,
        value: 0,
        fields: Vec::new(),
    };
    let mut shift = bits;
    for part in parts {
        match part {
            Part::Fixed { value, width } => {
                shift -= width;
                pattern.mask |= (u32::MAX >> (32 - width)) << shift;
                pattern.value |= value << shift;
            }
            Part::Field { name, width } => {
                shift -= width;
                if pattern.fields.iter().any(|f| f.name == name) {
                    return err(
                        name.span(),
                        format!("the field `{name}` appears twice in the pattern"),
                    );
                }
                pattern.fields.push(Field { name, width, shift });
            }
        }
    }
    Ok(pattern)
}

/// Checks that the parameters of `sig` are the fields of `pattern`, by name and in order, each a `u32`; their names.
pub(crate) fn check_parameters<'s>(
    pattern: &Pattern,
    sig: &'s Signature,
) -> syn::Result<Vec<&'s Ident>> {
    let mut names = Vec::new();
    for input in &sig.inputs {
        let FnArg::Typed(typed) = input else {
            return err(
                input.span(),
                "an encoding takes no `self`: its parameters are the pattern's fields",
            );
        };
        let Pat::Ident(name) = &*typed.pat else {
            return err(typed.pat.span(), "a field parameter is an identifier");
        };
        if !matches!(&*typed.ty, Type::Path(p) if p.path.is_ident("u32")) {
            return err(typed.ty.span(), "a field parameter is a `u32`");
        }
        names.push(&name.ident);
    }
    let fields: Vec<&Ident> = pattern.fields.iter().map(|f| &f.name).collect();
    if names == fields {
        return Ok(names);
    }
    let at = names
        .iter()
        .zip(&fields)
        .find(|(n, f)| n != f)
        .map_or(sig.ident.span(), |(n, _)| n.span());
    let list: Vec<String> = fields.iter().map(ToString::to_string).collect();
    err(
        at,
        format!(
            "the parameters are the pattern's fields in order: `{}`",
            list.join(", ")
        ),
    )
}
