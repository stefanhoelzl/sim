//! The register list that a `<x>_regs!` macro hands to `#[model]` (emitted by `svd2regs`, or written by hand as the
//! core's `ppb_regs!`): per register its offset, reset values and fields, per field its bits, access type, values,
//! the parameters it `requires`, and the reset kinds it survives; before the registers, optionally, the size of the
//! window, which covers the list.
//!
//! ```text
//! window 0x400;
//! /// Control register 1.
//! CR1 @ 0x00 reset 0x0 {
//!     /// USART enable.
//!     UE @ 0 rw;
//!     DEDT @ 16:5 rw;
//!     CLKEN @ 11 rw requires(synchronous = Present | smartcard = Present);
//! }
//! CxCR[16] @ 0x50 stride 0x80 index Channel reset 0 { EN @ 0 rw; }
//! RTSR1 @ 0x00 reset 0 { RT[16] @ 0 rw index Line; }
//! MODER @ 0x00 reset 0xFFFF_FFFF reset(port = A) 0xABFF_FFFF reset(port = B) 0xFFFF_FEBF {
//!     MODE[16] @ 0:2 rw index PinNumber requires(pins = Sixteen) from 8;
//! }
//! BKP0R @ 0x100 reset 0 survives(System) { BKP @ 0:32 rw; }
//! SECCFGR @ 0x30 reset 0 unmodeled { WUP1SEC @ 0 rw; }
//! ```
//! A field array `RT[16] @ 0` has element `n` at bit `0 + n * width`; a register array `CxCR[16]` element `c` at
//! `offset + c * stride`. Without `index` an array is indexed by `usize`.
//!
//! A condition is one or more `PARAM = VARIANT` joined by `|`, of which any one holds. A field with `requires(..)`
//! exists where its condition holds; with `from N` the condition decides only for the elements from `N` of a field
//! array on, and the elements before `N` always exist. A register's `reset(..) VALUE` is its reset value where the
//! condition holds (the first such entry counts), the plain `reset VALUE` where none does.
//!
//! An `unmodeled` register has no behavior in the model: the expansion serves it as storage through its field modes,
//! with no method on it, and warns `Unmodeled { offset }` at the first bus access to each of its elements.
//!
//! `window <bytes>;` sizes the model's window: the peripheral's boundary in the reference manual's memory map, which
//! `svd2regs` writes from the SVD's address block and the overrides; an offset of the window without a register
//! answers by the model's unmapped policy. It covers the list, or the expansion fails; without it, the window ends
//! with the list.

use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{Attribute, Error, Ident, LitInt, Token, Type, braced, bracketed, parenthesized};

/// The register list: the window's size where the list states one, and the registers in offset order.
pub(crate) struct List {
    pub(crate) window: Option<LitInt>,
    pub(crate) regs: Vec<Reg>,
}

impl Parse for List {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let window = window(input)?;
        let mut regs = Vec::new();
        while !input.is_empty() {
            regs.push(input.parse()?);
        }
        if let Some(bytes) = &window {
            let size = u64::from(bytes.base10_parse::<u32>()?);
            let end = regs.iter().map(Reg::end).max().unwrap_or(0);
            if size < end {
                let msg = format!(
                    "the window of {size:#x} bytes ends before the register list, at {end:#x}"
                );
                return Err(Error::new(bytes.span(), msg));
            }
        }
        Ok(Self { window, regs })
    }
}

/// The window's size, `window <bytes>;` before the registers, where the list states one (register names are upper
/// case, so no register is `window`).
fn window(input: ParseStream<'_>) -> syn::Result<Option<LitInt>> {
    if !keyword(input, "window") {
        return Ok(None);
    }
    let bytes = input.parse()?;
    input.parse::<Token![;]>()?;
    Ok(Some(bytes))
}

/// An array: its element count and its index type (`usize` without one).
#[derive(Clone)]
pub(crate) struct Dim {
    pub(crate) count: u32,
    pub(crate) index: Option<Type>,
}

/// A condition on the parameters: one or more `PARAM = VARIANT`, of which any one holds.
#[derive(Clone)]
pub(crate) struct Cond(pub(crate) Vec<(Ident, Ident)>);

impl Parse for Cond {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let pairs = Punctuated::<Pair<Ident>, Token![|]>::parse_separated_nonempty(input)?;
        Ok(Self(pairs.into_iter().map(|p| (p.0, p.1)).collect()))
    }
}

/// The condition under which a field exists, from element `from` of a field array on (0: every element).
#[derive(Clone)]
pub(crate) struct Requires {
    pub(crate) when: Cond,
    pub(crate) from: u32,
}

/// One register or register array.
#[derive(Clone)]
pub(crate) struct Reg {
    pub(crate) docs: Vec<Attribute>,
    pub(crate) name: Ident,
    /// The element count, stride and index type of a register array.
    pub(crate) array: Option<(Dim, u32)>,
    pub(crate) offset: u32,
    /// The reset value where no entry of `resets` holds.
    pub(crate) reset: u32,
    /// The reset values that differ by parameter, each with its condition; the first that holds counts.
    pub(crate) resets: Vec<(Cond, u32)>,
    pub(crate) survives: Vec<Ident>,
    /// The model has no behavior for the register: storage whose first access warns.
    pub(crate) unmodeled: bool,
    /// The register's reset method (`#[reset(REG)] fn ..(&self) -> u32`, model.md "Cells"): the name of the hidden
    /// function of `Model` that gives its reset value from the parameters it reads, and those parameters.
    pub(crate) reset_method: Option<(Ident, Vec<Ident>)>,
    pub(crate) fields: Vec<Field>,
}

impl Parse for Reg {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let docs = input.call(Attribute::parse_outer)?;
        let name = segment(input)?;
        let count = count(input)?;
        input.parse::<Token![@]>()?;
        let offset = int(input)?;
        let stride = keyword(input, "stride").then(|| int(input)).transpose()?;
        let index = index(input)?;
        expect(input, "reset")?;
        let reset = int(input)?;
        let resets = resets(input)?;
        let survives = survives(input)?;
        let unmodeled = keyword(input, "unmodeled");
        let array = match (count, stride, index) {
            (Some(count), stride, index) => Some((Dim { count, index }, stride.unwrap_or(4))),
            (None, None, None) => None,
            (None, ..) => {
                return Err(Error::new(
                    name.span(),
                    "`stride` and `index` belong to a register array",
                ));
            }
        };
        let inner;
        braced!(inner in input);
        let mut fields = Vec::new();
        while !inner.is_empty() {
            fields.push(inner.parse()?);
        }
        Ok(Self {
            docs,
            name,
            array,
            offset,
            reset,
            resets,
            survives,
            unmodeled,
            reset_method: None,
            fields,
        })
    }
}

impl Reg {
    /// The end of the register: the offset after its last element's word.
    fn end(&self) -> u64 {
        let (count, stride) = self.array.as_ref().map_or((1, 0), |(d, s)| (d.count, *s));
        u64::from(self.offset) + u64::from(count.saturating_sub(1)) * u64::from(stride) + 4
    }
}

/// The access type of a field: what a bus read returns and what a bus write does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) struct Mode {
    pub(crate) access: Access,
    pub(crate) write: WriteMod,
    pub(crate) read: ReadAction,
    pub(crate) wonce: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum Access {
    #[default]
    ReadWrite,
    ReadOnly,
    WriteOnly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum WriteMod {
    #[default]
    Store,
    OneToClear,
    ZeroToClear,
    OneToSet,
    OneToToggle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum ReadAction {
    #[default]
    None,
    Clear,
    Set,
}

impl Mode {
    /// Applies the mode token `token`; returns the aspect it sets (0 access, 1 write-once, 2 write modifier,
    /// 3 read action), or `None` for an unknown token.
    fn apply(&mut self, token: &str) -> Option<usize> {
        let (aspect, apply): (usize, fn(&mut Self)) = match token {
            "rw" => (0, |m| m.access = Access::ReadWrite),
            "ro" => (0, |m| m.access = Access::ReadOnly),
            "wo" => (0, |m| m.access = Access::WriteOnly),
            "wonce" => (1, |m| m.wonce = true),
            "w1c" => (2, |m| m.write = WriteMod::OneToClear),
            "w0c" => (2, |m| m.write = WriteMod::ZeroToClear),
            "w1s" => (2, |m| m.write = WriteMod::OneToSet),
            "w1t" => (2, |m| m.write = WriteMod::OneToToggle),
            "rc" => (3, |m| m.read = ReadAction::Clear),
            "rs" => (3, |m| m.read = ReadAction::Set),
            _ => return None,
        };
        apply(self);
        Some(aspect)
    }

    /// `rw`, `ro + rc`, `w1c`: tokens joined by `+`, each aspect at most once.
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut mode = Self::default();
        let mut seen = [false; 4];
        loop {
            let token: Ident = input.parse()?;
            let aspect = mode
                .apply(&token.to_string())
                .ok_or_else(|| Error::new(token.span(), "unknown access type"))?;
            if std::mem::replace(&mut seen[aspect], true) {
                return Err(Error::new(
                    token.span(),
                    "the access type sets one aspect twice",
                ));
            }
            if input.parse::<Token![+]>().is_err() {
                return Ok(mode);
            }
        }
    }

    /// Whether a bus write can change the field.
    pub(crate) fn writable(self) -> bool {
        self.access != Access::ReadOnly
    }
}

/// One field or field array of a register.
#[derive(Clone)]
pub(crate) struct Field {
    pub(crate) name: Ident,
    /// The element count and index type of a field array.
    pub(crate) array: Option<Dim>,
    pub(crate) lsb: u32,
    pub(crate) width: u32,
    pub(crate) mode: Mode,
    /// Enumerated values `(name, value)`, empty if none.
    pub(crate) values: Vec<(Ident, u32)>,
    /// The condition on the parameters under which the field exists.
    pub(crate) requires: Option<Requires>,
    pub(crate) survives: Vec<Ident>,
}

impl Field {
    /// The mask of element `n` (of the field itself for `n` = 0), in register position.
    pub(crate) fn mask(&self, n: u32) -> u32 {
        (u32::MAX >> (32 - self.width)) << (self.lsb + n * self.width)
    }

    /// The number of elements: 1 for a field that is no array.
    pub(crate) fn count(&self) -> u32 {
        self.array.as_ref().map_or(1, |d| d.count)
    }

    /// The bits of every element.
    pub(crate) fn bits(&self) -> u32 {
        self.bits_from(0)
    }

    /// The bits of the elements from `first` on.
    fn bits_from(&self, first: u32) -> u32 {
        (first..self.count()).fold(0, |m, n| m | self.mask(n))
    }

    /// The bits the condition of `requires` decides: those of the elements from its `from` on, 0 for a field
    /// that requires nothing.
    pub(crate) fn required_bits(&self) -> u32 {
        self.requires.as_ref().map_or(0, |r| self.bits_from(r.from))
    }

    /// The condition under which element `n` exists (the field for `n` = 0); `None` where it always exists.
    pub(crate) fn condition(&self, n: u32) -> Option<&Cond> {
        self.requires
            .as_ref()
            .filter(|r| n >= r.from)
            .map(|r| &r.when)
    }

    /// Whether every bit pattern of the field has a value, so its cell holds the enum.
    pub(crate) fn complete_values(&self) -> bool {
        !self.values.is_empty()
            && self.width <= 8
            && (0..1 << self.width).all(|v| self.values.iter().any(|(_, value)| *value == v))
    }
}

impl Parse for Field {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        // A field's doc comments document the list only: a field gets no item of its own to carry them.
        input.call(Attribute::parse_outer)?;
        let name = segment(input)?;
        let count = count(input)?;
        input.parse::<Token![@]>()?;
        let lsb = int(input)?;
        let width = if input.parse::<Token![:]>().is_ok() {
            int(input)?
        } else {
            1
        };
        let mode = Mode::parse(input)?;
        let index = index(input)?;
        let array = match (count, index) {
            (Some(count), index) => Some(Dim { count, index }),
            (None, None) => None,
            (None, Some(_)) => {
                return Err(Error::new(name.span(), "`index` belongs to a field array"));
            }
        };
        let values = values(input)?;
        let requires = requires(input)?;
        let survives = survives(input)?;
        input.parse::<Token![;]>()?;
        let field = Self {
            name,
            array,
            lsb,
            width,
            mode,
            values,
            requires,
            survives,
        };
        field.check()?;
        Ok(field)
    }
}

impl Field {
    /// The field lies in the register: a width of 1 to 32, every element below bit 32; a `from` names an element
    /// of a field array after its first.
    fn check(&self) -> syn::Result<()> {
        let count = self.count();
        let end = count
            .checked_mul(self.width)
            .and_then(|bits| bits.checked_add(self.lsb));
        if self.width == 0 || count == 0 || end.is_none_or(|end| end > 32) {
            return Err(Error::new(
                self.name.span(),
                "the field leaves the register's 32 bits",
            ));
        }
        match &self.requires {
            Some(r) if r.from > 0 && (self.array.is_none() || r.from >= count) => Err(Error::new(
                self.name.span(),
                "`from` names an element of the field array after its first",
            )),
            _ => Ok(()),
        }
    }
}

/// An optional `[COUNT]`.
fn count(input: ParseStream<'_>) -> syn::Result<Option<u32>> {
    if !input.peek(syn::token::Bracket) {
        return Ok(None);
    }
    let inner;
    bracketed!(inner in input);
    int(&inner).map(Some)
}

/// An optional `index TYPE`.
fn index(input: ParseStream<'_>) -> syn::Result<Option<Type>> {
    keyword(input, "index").then(|| input.parse()).transpose()
}

/// An optional `values { NAME = INT, .. }`.
fn values(input: ParseStream<'_>) -> syn::Result<Vec<(Ident, u32)>> {
    if !keyword(input, "values") {
        return Ok(Vec::new());
    }
    let inner;
    braced!(inner in input);
    let pairs = Punctuated::<Pair<u32>, Token![,]>::parse_terminated(&inner)?;
    Ok(pairs.into_iter().map(|p| (p.0, p.1)).collect())
}

/// `NAME = VALUE`: an enumerated value (`u32`) or a parameter's variant (`Ident`).
struct Pair<T>(Ident, T);

impl Parse for Pair<u32> {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let name = input.parse()?;
        input.parse::<Token![=]>()?;
        Ok(Self(name, int(input)?))
    }
}

impl Parse for Pair<Ident> {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let name = input.parse()?;
        input.parse::<Token![=]>()?;
        Ok(Self(name, input.parse()?))
    }
}

/// A condition in parentheses: `(PARAM = VARIANT | ..)`.
fn cond(input: ParseStream<'_>) -> syn::Result<Cond> {
    let inner;
    parenthesized!(inner in input);
    let cond = inner.parse()?;
    if !inner.is_empty() {
        return Err(inner.error("expected `|` or the end of the condition"));
    }
    Ok(cond)
}

/// An optional `requires(COND)`, with an optional `from N`.
fn requires(input: ParseStream<'_>) -> syn::Result<Option<Requires>> {
    if !keyword(input, "requires") {
        return Ok(None);
    }
    let when = cond(input)?;
    let from = keyword(input, "from").then(|| int(input)).transpose()?;
    Ok(Some(Requires {
        when,
        from: from.unwrap_or(0),
    }))
}

/// The reset values by parameter: `reset(COND) VALUE ..`, none or more.
fn resets(input: ParseStream<'_>) -> syn::Result<Vec<(Cond, u32)>> {
    let mut resets = Vec::new();
    while keyword(input, "reset") {
        let when = cond(input)?;
        resets.push((when, int(input)?));
    }
    Ok(resets)
}

/// An optional `survives(KIND, ..)`.
fn survives(input: ParseStream<'_>) -> syn::Result<Vec<Ident>> {
    if !keyword(input, "survives") {
        return Ok(Vec::new());
    }
    let inner;
    parenthesized!(inner in input);
    let kinds = Punctuated::<Ident, Token![,]>::parse_terminated(&inner)?;
    Ok(kinds.into_iter().collect())
}

/// The name of a register or a field: its lower case is a segment of a path in model code (`self.cr1.ue`), raw
/// where it is a keyword (`r#type`), so it can't be `self`, `super`, or `crate`, which no raw identifier spells.
fn segment(input: ParseStream<'_>) -> syn::Result<Ident> {
    let name: Ident = input.parse()?;
    if matches!(
        name.to_string().to_lowercase().as_str(),
        "self" | "super" | "crate"
    ) {
        return Err(Error::new(
            name.span(),
            "a register or field name that is `self`, `super`, or `crate` in lower case can't be a path segment",
        ));
    }
    Ok(name)
}

/// Takes the keyword `word` if it comes next.
fn keyword(input: ParseStream<'_>, word: &str) -> bool {
    input
        .step(|cursor| match cursor.ident() {
            Some((ident, rest)) if ident == word => Ok((true, rest)),
            _ => Ok((false, *cursor)),
        })
        .unwrap_or(false)
}

/// The keyword `word`.
fn expect(input: ParseStream<'_>, word: &str) -> syn::Result<()> {
    if keyword(input, word) {
        Ok(())
    } else {
        Err(input.error(format!("expected `{word}`")))
    }
}

/// An integer literal that fits a `u32`.
fn int(input: ParseStream<'_>) -> syn::Result<u32> {
    input.parse::<LitInt>()?.base10_parse()
}

#[cfg(test)]
#[path = "list_tests.rs"]
mod tests;
