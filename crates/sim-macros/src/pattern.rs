//! An encoding's pattern, `#[encoding(parts...)]`: binary literals are fixed bits, their width from their digits;
//! `name: Type[width]` is a field of the type `Type`, and a later `name[width]` joins more bits to it, in pattern
//! order; `name: Type[width] != 0b...` (or a later part's `name[width] != 0b...`) a SEE, the part's value whose words
//! are another encoding's, one per pattern, of a 32-bit pattern in its first halfword. A pattern has 16 or 32 bits,
//! and its decode function's parameters are its fields, by name and in order, each of its field's type.

use proc_macro2::{Span, TokenStream};
use quote::ToTokens;
use syn::parse::{ParseStream, Parser};
use syn::spanned::Spanned;
use syn::{FnArg, Ident, LitInt, Pat, Signature, Token, Type, bracketed};

/// A field of a pattern: its name, its type, and its parts.
pub(crate) struct Field {
    pub(crate) name: Ident,
    pub(crate) ty: Type,
    /// Each part's lowest bit in the instruction and its width, in pattern order.
    pub(crate) parts: Vec<(u32, u32)>,
}

impl Field {
    /// The width: the sum of the parts'.
    pub(crate) fn width(&self) -> u32 {
        self.parts.iter().map(|&(_, width)| width).sum()
    }
}

/// A pattern: its width, its fixed bits and their values, its fields, and its SEE's bits and value.
pub(crate) struct Pattern {
    pub(crate) bits: u32,
    pub(crate) mask: u32,
    pub(crate) value: u32,
    pub(crate) fields: Vec<Field>,
    /// The SEE's bits and value in the first halfword.
    pub(crate) see: Option<(u16, u16)>,
}

/// One part of a pattern.
enum Part {
    Fixed {
        value: u32,
        width: u32,
    },
    Field {
        name: Ident,
        ty: Option<Box<Type>>,
        width: u32,
        see: Option<u32>,
    },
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

/// A field's part: `name: Type[width]`, or `name[width]` for a later part.
fn field(input: ParseStream<'_>, name: Ident) -> syn::Result<Part> {
    let ty = if input.peek(Token![:]) {
        let ty = input
            .parse::<Token![:]>()
            .and_then(|_| input.parse::<Type>())?;
        Some(Box::new(ty))
    } else {
        None
    };
    if !input.peek(syn::token::Bracket) {
        return err(
            name.span(),
            "a field is `name: Type[width]`, a later part of it `name[width]`, fixed bits a binary literal `0b...`",
        );
    }
    let content;
    bracketed!(content in input);
    let width: LitInt = content.parse()?;
    let width: u32 = width.base10_parse()?;
    if !(1..=32).contains(&width) {
        return err(name.span(), "a field is 1 to 32 bits wide");
    }
    let see = if input.peek(Token![!=]) {
        let value = input
            .parse::<Token![!=]>()
            .and_then(|_| input.parse::<LitInt>())?;
        Some(see(&value, width)?)
    } else {
        None
    };
    Ok(Part::Field {
        name,
        ty,
        width,
        see,
    })
}

/// A SEE's value: a binary literal of the part's `width`.
fn see(lit: &LitInt, width: u32) -> syn::Result<u32> {
    match fixed(lit) {
        Ok(Part::Fixed { value, width: w }) if w == width => Ok(value),
        _ => err(
            lit.span(),
            "a SEE is a binary literal `0b...` of its part's width",
        ),
    }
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

/// Adds the part `name` of `width` bits at `shift` to `fields`: a new field with its type, or a later part of one.
fn add(
    fields: &mut Vec<Field>,
    (name, ty): (Ident, Option<Box<Type>>),
    shift: u32,
    width: u32,
) -> syn::Result<()> {
    let earlier = fields.iter_mut().find(|f| f.name == name);
    match (earlier, ty) {
        (None, Some(ty)) => fields.push(Field {
            name,
            ty: *ty,
            parts: vec![(shift, width)],
        }),
        (Some(field), None) => field.parts.push((shift, width)),
        (None, None) => {
            return err(
                name.span(),
                format!("the first part of the field `{name}` has its type: `{name}: Type[width]`"),
            );
        }
        (Some(_), Some(ty)) => {
            return err(
                ty.span(),
                format!("a later part of the field `{name}` has no type: `{name}[width]`"),
            );
        }
    }
    Ok(())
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
        see: None,
    };
    let mut shift = bits;
    for part in parts {
        match part {
            Part::Fixed { value, width } => {
                shift -= width;
                pattern.mask |= (u32::MAX >> (32 - width)) << shift;
                pattern.value |= value << shift;
            }
            Part::Field {
                name,
                ty,
                width,
                see,
            } => {
                shift -= width;
                if let Some(value) = see {
                    add_see(&mut pattern, (&name, value), shift, width)?;
                }
                add(&mut pattern.fields, (name, ty), shift, width)?;
            }
        }
    }
    Ok(pattern)
}

/// Gives `pattern` the SEE `value` of the part `name` of `width` bits at `shift`, as bits of its first halfword: one per
/// pattern, of a 32-bit one in its first halfword, where the decode tables look for it.
fn add_see(
    pattern: &mut Pattern,
    (name, value): (&Ident, u32),
    shift: u32,
    width: u32,
) -> syn::Result<()> {
    if pattern.see.is_some() {
        return err(name.span(), "a pattern has one SEE");
    }
    if pattern.bits == 32 && shift < 16 {
        return err(
            name.span(),
            "a SEE of a 32-bit pattern lies in its first halfword",
        );
    }
    let at = shift - (pattern.bits - 16);
    let half = |x: u32| u16::try_from(x << at).unwrap_or_default();
    pattern.see = Some((half(u32::MAX >> (32 - width)), half(value)));
    Ok(())
}

/// A type's text without spaces: `Imm<5>`.
pub(crate) fn text(ty: &Type) -> String {
    ty.to_token_stream().to_string().replace(' ', "")
}

/// Checks that the parameters of `sig` are the fields of `pattern`, by name and in order, each of its field's type;
/// their names.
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
        let field = pattern.fields.iter().find(|f| f.name == name.ident);
        if let Some(field) = field.filter(|f| text(&f.ty) != text(&typed.ty)) {
            return err(
                typed.ty.span(),
                format!(
                    "the parameter `{}` has its field's type `{}`",
                    field.name,
                    text(&field.ty)
                ),
            );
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
