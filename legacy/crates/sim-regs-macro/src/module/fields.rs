//! The register block of a model module and its field cells (model.md "Register fields").
//!
//! The register list becomes the module's register block ([`crate::block`]'s expansion), the hidden field
//! `__regs` of `Model`. A field is a cell of the block's storage word, at its own tracking place: a path to
//! it in a method of `Model` becomes a field cell over the block, made where the path stands:
//!
//! ```text
//!  *self.cr1.ue          ──► *field::<bool>(&self.__regs, 0, 0, 1)
//!                              read: records UE's cell
//!  *self.brr.brr = brr   ──► *field_mut::<u16>(&mut self.__regs, 3, 0, 16) = brr
//!                              written when it drops
//!  *self.isr.tc = false  ──► *field_mut::<bool>(&mut self.__regs, 7, 6, 1) = false
//!                              any access type: it rules only the bus
//!  *self.cxcr[c].en      ──► *field::<bool>(&self.__regs, (&[9, 10, ..])[element::<Channel>(c)], 0, 1)
//!  *self.rtsr1.rt[n]     ──► *field::<bool>(&self.__regs, 0, (&[0, 1, ..])[element::<Line>(n)], 1)
//!  &self.cxsr[c]         ──► &GpdmaCxsrElement::of(&self.__regs, (&[25, 26, ..])[element::<Channel>(c)])
//!                              the element's view: its word loaded once, a field cell per field
//! ```
//! A field that `requires` a parameter is absent at run time where the parameter rules it out (model.md
//! "Parameters"): its bits stay 0 from the build on, its written cell stores nothing (`.present(..)`), a bus
//! write and a read action leave them 0 and a read gives 0 there (`RegisterMethods::absent`), its read and write
//! methods aren't called, and on that instance its register gets no view, formula, or image store from the register
//! image (sim-periph's `instance_hooks`); an instance whose parameters keep every field gets them as for a register
//! without `requires`. Its condition holds where any of its alternatives does; with `from N`, only the elements of a
//! field array from `N` on depend on it, and a written cell of an indexed path names the element's position once
//! (`__element`) to tell which.
//!
//! A register with reset values by parameter (`reset(port = A) ..`) takes, at the build and at every reset, the value
//! of the first condition that holds, else its plain `reset` value; one with a reset method (`#[reset(REG)] fn
//! ..(&self) -> u32`) takes the method's value, masked to the implemented bits. The block's descriptor holds the plain
//! value, and the build writes the chosen one over it (`reset_word`).
//!
//! A path is written where it is assigned (`=`, `+=`, ..) or borrowed `&mut`; read everywhere else. Model code writes
//! any field, whatever its access type (a read-only flag, a write-1-to-clear one): the store puts the field's bits
//! without the field modes, which rule only the bus. A field with a read method has no cell: its path isn't
//! rewritten, so it doesn't compile. Neither has a field of a register served by read methods (a register read
//! method, or one per field): such a register has no word in the block, no snapshot entry, and no reset. A field
//! cell holds the field's value type: `bool` for one bit, the field's enum where its values cover every bit
//! pattern, else the smallest unsigned integer that holds it.

use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, format_ident, quote};
use syn::visit_mut::VisitMut;
use syn::{Error, Expr, Ident, Member, Type};

use super::describe::Description;
use super::list::{Cond, Field, List, Mode, ReadAction, Reg, WriteMod};
use super::private;

/// The registers of a model and where each one's words are in the block.
pub(super) struct Regs {
    block: Ident,
    /// The description's name, the first part of each register's request type.
    description: Ident,
    entries: Vec<Reg>,
    /// The index of each register's first element in the block's descriptor table.
    first: Vec<u32>,
    /// The read methods, which take cells away: `(register, field)`, lower case, the field `None` for a register
    /// read method, which takes every field's cell.
    pub(super) methods: Vec<(String, Option<String>)>,
    /// The parameters a field `requires`, each with its type (an enum, whose variant the list names).
    params: Vec<(Ident, syn::Path)>,
    /// The hidden functions of `Model` that give the registers' reset values from their reset methods.
    reset_fns: Vec<TokenStream>,
}

/// Lower case: the name of a register or a field in a path.
pub(super) fn lower(name: &Ident) -> String {
    name.to_string().to_lowercase()
}

/// The text of a path segment in model code, without the `r#` of a raw identifier (`self.flags.r#type`).
fn unraw(segment: &Ident) -> String {
    syn::ext::IdentExt::unraw(segment).to_string()
}

/// The identifier of the lower-case name `name` in generated code: raw where it is a keyword (`r#type`). The
/// list refuses the names no raw identifier spells.
pub(super) fn segment(name: &str, span: Span) -> Ident {
    if syn::parse_str::<Ident>(name).is_ok() {
        Ident::new(name, span)
    } else {
        Ident::new_raw(name, span)
    }
}

impl Regs {
    /// The registers of `list` of the model described by `description`; an error where a field `requires` a
    /// parameter the description doesn't have, or one whose type is no enum path, and where a `survives` names a
    /// reset kind in a model with one kind only (`kinds` false).
    pub(super) fn of(list: &List, description: &Description, kinds: bool) -> syn::Result<Self> {
        let regs: Vec<Reg> = list.regs.clone();
        if let Some(kind) = survivals(&regs).next().filter(|_| !kinds) {
            return Err(Error::new(kind.span(), super::body::ONE_KIND_ONLY));
        }
        let params = required(&regs, description)?;
        let mut first = Vec::new();
        let mut next = 0;
        for reg in &regs {
            first.push(next);
            next += reg.array.as_ref().map_or(1, |(d, _)| d.count);
        }
        Ok(Self {
            block: format_ident!("__{}Block", description.name),
            description: description.name.clone(),
            entries: regs,
            first,
            methods: Vec::new(),
            params,
            reset_fns: Vec::new(),
        })
    }

    /// Whether `cond` holds, read from the parameters of `this` (`self`, or the model being built).
    pub(super) fn holds(&self, cond: &Cond, this: &TokenStream) -> TokenStream {
        let alternatives: Vec<TokenStream> = cond
            .0
            .iter()
            .map(|(param, variant)| {
                // `of` put each parameter of a condition into `params` once: this is its one type.
                let ty = self
                    .params
                    .iter()
                    .filter(|(p, _)| p == param)
                    .map(|(_, ty)| ty);
                quote!(::core::matches!(*#this.#param, #(#ty)*::#variant))
            })
            .collect();
        match alternatives.as_slice() {
            [one] => one.clone(),
            more => quote!((#(#more)||*)),
        }
    }

    /// Whether element `n` of field `f` (the field for `n` = 0) is present, read from the parameters of `this`:
    /// `None` for an element that always exists.
    pub(super) fn presence(&self, f: &Field, n: u32, this: &TokenStream) -> Option<TokenStream> {
        Some(self.holds(f.condition(n)?, this))
    }

    /// The bits of `reg` whose fields the parameters of `this` rule out, as an expression; `None` for a register
    /// none of whose fields requires a parameter.
    pub(super) fn absent(&self, reg: &Reg, this: &TokenStream) -> Option<TokenStream> {
        let parts: Vec<TokenStream> = reg
            .fields
            .iter()
            .filter_map(|f| {
                let present = self.holds(&f.requires.as_ref()?.when, this);
                let bits = hex(f.required_bits());
                Some(quote!((if #present { 0 } else { #bits })))
            })
            .collect();
        (!parts.is_empty()).then(|| quote!(#(#parts)|*))
    }

    /// The reset value of `reg` for the parameters of `this`: its reset method's, its one value, or the value of the
    /// first condition that holds.
    fn reset_value(&self, reg: &Reg, this: &TokenStream) -> TokenStream {
        if let Some((name, params)) = &reg.reset_method {
            return quote!(Model::#name(#(&#this.#params),*));
        }
        let base = hex(reg.reset);
        if reg.resets.is_empty() {
            return quote!(#base);
        }
        let arms = reg.resets.iter().map(|(cond, value)| {
            let (holds, value) = (self.holds(cond, this), hex(*value));
            quote!(if #holds { #value } else)
        });
        quote!(#(#arms)* { #base })
    }

    /// Takes `f`, the reset method of the register `target` names (`#[reset(REG)] fn ..(&self) -> u32`, model.md
    /// "Cells"), as a hidden function of `Model` that reads only the parameters of `description` it names: a read of
    /// anything else of `self` doesn't compile in it. An error for another signature, a field or an element as the
    /// target, a register array, a register with reset values by parameter (`reset(p = V)`), and a second one.
    pub(super) fn reset_method(
        &mut self,
        target: &super::hooks::Target,
        mut f: syn::ImplItemFn,
        description: &Description,
    ) -> syn::Result<()> {
        if !is_reset_signature(&f.sig) {
            return Err(Error::new_spanned(
                &f.sig,
                "a reset method is `fn ..(&self) -> u32`",
            ));
        }
        let name = lower(&target.reg);
        let reg = (self.entries.iter_mut())
            .find(|r| lower(&r.name) == name)
            .ok_or_else(|| {
                Error::new(target.reg.span(), "no such register in the register list")
            })?;
        if let Some(message) = reset_refusal(target, reg) {
            return Err(Error::new(target.reg.span(), message));
        }
        let mut reads = super::body::ParamReads::new(description);
        reads.visit_block_mut(&mut f.block);
        let (names, tys): (Vec<Ident>, Vec<&Type>) = (description.params.iter())
            .filter(|q| reads.read.contains(&q.name))
            .map(|q| (q.name.clone(), &q.ty))
            .unzip();
        let (p, attrs, block) = (private(), &f.attrs, &f.block);
        let function = format_ident!("__reset_{}", name);
        self.reset_fns.push(quote! {
            #(#attrs)*
            #[doc(hidden)]
            fn #function(#(#names: &#p::Param<#tys>),*) -> u32 #block
        });
        reg.reset_method = Some((function, names));
        Ok(())
    }

    /// The type of `Model`'s field `__regs`.
    pub(super) fn block_name(&self) -> TokenStream {
        let block = &self.block;
        quote!(#block)
    }

    /// Whether `reg` is served by read methods (model.md "Register fields"): it has a register read method, or each of
    /// its fields has a read method. Such a register has no word in the block, no field cells, and no reset.
    pub(super) fn served(&self, reg: &Reg) -> bool {
        let name = lower(&reg.name);
        let read = |field: Option<String>| self.methods.contains(&(name.clone(), field));
        read(None)
            || (!reg.fields.is_empty() && reg.fields.iter().all(|f| read(Some(lower(&f.name)))))
    }

    /// Refuses what a register served by read methods can't keep without a word: a field with write-once, read-clear,
    /// or read-set bits, a reset method, and reset values by parameter (`reset(p = V)`).
    pub(super) fn check_served(&self) -> syn::Result<()> {
        for reg in self.entries.iter().filter(|r| self.served(r)) {
            let kept = |m: &Mode| m.wonce || m.read != ReadAction::None;
            if let Some(f) = reg.fields.iter().find(|f| kept(&f.mode)) {
                return Err(Error::new(
                    f.name.span(),
                    "a register served by read methods has no word: none of its fields is `wonce`, `rc`, or `rs`",
                ));
            }
            if reg.reset_method.is_some() {
                return Err(Error::new(
                    reg.name.span(),
                    "a register served by read methods has no word: it has no reset method",
                ));
            }
            if !reg.resets.is_empty() {
                return Err(Error::new(
                    reg.name.span(),
                    "a register served by read methods has no word: it has no reset value by parameter",
                ));
            }
        }
        Ok(())
    }

    /// Whether field `f` of `reg` has a cell: neither it nor its register is served by a read method.
    fn has_cell(&self, reg: &Reg, f: &Field) -> bool {
        !self.served(reg)
            && !self
                .methods
                .contains(&(lower(&reg.name), Some(lower(&f.name))))
    }

    /// Each register with the storage index of its first word, `None` for a register served by read methods, in list
    /// order.
    pub(super) fn words(&self) -> impl Iterator<Item = (&Reg, Option<u32>)> {
        let mut next = 0;
        self.entries.iter().map(move |r| {
            if self.served(r) {
                return (r, None);
            }
            let first = next;
            next += r.array.as_ref().map_or(1, |(d, _)| d.count);
            (r, Some(first))
        })
    }

    /// The register named `name` (lower case) with the storage index of its first word; `None` also for a register
    /// served by read methods.
    fn stored(&self, name: &str) -> Option<(&Reg, u32)> {
        let (reg, word) = self.words().find(|(r, _)| lower(&r.name) == name)?;
        word.map(|word| (reg, word))
    }

    /// The register named `name` (lower case) and its first index in the descriptor table.
    pub(super) fn reg(&self, name: &str) -> Option<(&Reg, u32)> {
        let i = self.entries.iter().position(|r| lower(&r.name) == name)?;
        Some((&self.entries[i], self.first[i]))
    }

    /// The register names, lower case, in list order.
    pub(super) fn names(&self) -> Vec<String> {
        self.entries.iter().map(|r| lower(&r.name)).collect()
    }

    /// Whether the register `name` (lower case) is an array.
    pub(super) fn is_array(&self, name: &str) -> bool {
        self.reg(name).is_some_and(|(r, _)| r.array.is_some())
    }

    /// Each register with the index of its first element in the descriptor table, in list order.
    pub(super) fn entries(&self) -> impl Iterator<Item = (&Reg, u32)> {
        self.entries.iter().zip(self.first.iter().copied())
    }

    /// Whether the model has registers.
    pub(super) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The number of elements of the `unmodeled` registers: the slots of their first-access marks.
    pub(super) fn unmodeled(&self) -> usize {
        (self.entries.iter())
            .filter(|r| r.unmodeled)
            .map(|r| r.array.as_ref().map_or(1, |(d, _)| d.count) as usize)
            .sum()
    }

    /// Whether a register field survives a reset kind.
    pub(super) fn survives(&self) -> bool {
        survivals(&self.entries).next().is_some()
    }

    /// The generated marker type of `reg`, which its field requests name (`FieldWrite<SpiTxdr, u8>`, model.md "Read
    /// and write methods"): the description's name and the register's, without a leading `<description>_`, in camel
    /// case: `TXDR` or `SPI_TXDR` of `Spi` is `SpiTxdr`.
    pub(super) fn marker(&self, reg: &Reg) -> Ident {
        let name = lower(&reg.name);
        let prefix = format!("{}_", self.description.to_string().to_lowercase());
        let own = name.strip_prefix(&prefix).unwrap_or(&name);
        let camel = super::describe::name_of(&Ident::new(own, reg.name.span()));
        format_ident!("{}{}", self.description, camel)
    }

    /// The view type of one element of the register array `reg`, with its field cells: `GpdmaCxsrElement`.
    pub(super) fn view(&self, reg: &Reg) -> Ident {
        format_ident!("{}Element", self.marker(reg))
    }

    /// The generated request type of `reg`: its marker's name and `Request`, `SpiTxdrRequest`.
    pub(super) fn request(&self, reg: &Reg) -> Ident {
        format_ident!("{}Request", self.marker(reg))
    }

    /// The write request type of `reg` and its written value type: `TimCr1Write`, `TimCr1Written`.
    pub(super) fn write_request(&self, reg: &Reg) -> (Ident, Ident) {
        let base = self.marker(reg);
        (format_ident!("{base}Write"), format_ident!("{base}Written"))
    }

    /// The register block, the enums of the fields whose values cover every bit pattern, the registers' request
    /// types, and the hidden word view ([`super::words`]).
    pub(super) fn generate(&self) -> TokenStream {
        let block = &self.block;
        let entries = self.entries.iter().map(|r| entry(r, self.served(r)));
        let tokens = quote! {
            #[doc(hidden)]
            pub struct #block;
            #(#entries)*
        };
        let expansion = crate::block::register_block(tokens);
        let enums = self
            .entries
            .iter()
            .flat_map(|r| r.fields.iter().map(move |f| value_enum(r, f)));
        let requests = self.entries.iter().map(|r| {
            let (write, value) = self.write_request(r);
            let read = request_type(r, &self.request(r));
            let write = write_type(r, (&write, &value));
            let marker = marker_type(r, (&self.marker(r), &value));
            quote!(#read #write #marker)
        });
        let words = super::words::generate(self);
        let views = (self.entries.iter())
            .filter(|r| r.array.is_some())
            .map(|r| self.view_type(r));
        let resets = &self.reset_fns;
        let resets = (!resets.is_empty()).then(|| quote!(impl Model { #(#resets)* }));
        quote!(#expansion #(#enums)* #(#requests)* #(#views)* #words #resets)
    }

    /// The view of one element of the register array `reg`: a field cell per field with a cell, built from the
    /// element's word, which it reads once and unrecorded, so a field the code doesn't read costs nothing once
    /// inlined. Nothing for a register whose fields all have read methods.
    fn view_type(&self, reg: &Reg) -> TokenStream {
        let p = private();
        let (view, block, name) = (self.view(reg), &self.block, lower(&reg.name));
        let fields: Vec<&Field> = (reg.fields.iter())
            .filter(|f| self.has_cell(reg, f))
            .collect();
        if fields.is_empty() {
            return TokenStream::new();
        }
        let idents: Vec<Ident> = (fields.iter())
            .map(|f| segment(&lower(&f.name), f.name.span()))
            .collect();
        let types = fields.iter().map(|f| view_cell_type(reg, f, block));
        let cells = fields.iter().map(|f| view_cell(f));
        let docs = fields.iter().map(|f| format!(" The cell of `{}`.", f.name));
        let doc = format!(
            " One element of `{}`: its field cells (`*self.{name}[n].<field>`).",
            reg.name
        );
        quote! {
            #[doc = #doc]
            #[derive(Debug)]
            // An `allow`, not an `expect`: which elements and fields model code reads is up to the model.
            #[allow(dead_code, reason = "an element view that model code may not read")]
            pub struct #view<'a> { #(#[doc = #docs] pub #idents: #types,)* }

            // An `allow`, not an `expect`: as for the view's type.
            #[allow(dead_code, reason = "an element view that model code may not read")]
            impl<'a> #view<'a> {
                /// The view of element `index` (its storage index) of `block`.
                #[inline]
                fn of(block: &'a #block, index: usize) -> Self {
                    let word = #p::element_word(block, index);
                    Self { #(#idents: #cells,)* }
                }
            }
        }
    }

    /// The reset of the register words in `__reset_cells`, keeping the fields that survive the kind (a register served
    /// by read methods has no word).
    pub(super) fn reset(&self, kinds: Option<&Ident>) -> TokenStream {
        let p = private();
        let this = quote!(self);
        let words = self
            .words()
            .filter_map(|(reg, first)| Some((reg, first?)))
            .flat_map(|(reg, first)| {
                let count = reg.array.as_ref().map_or(1, |(d, _)| d.count);
                let keep = keep(reg, kinds);
                let reset = self.reset_value(reg, &this);
                let absent = self.absent(reg, &this).unwrap_or_else(|| quote!(0));
                let p = p.clone();
                (first..first + count).map(move |i| {
                    let i = proc_macro2::Literal::u32_unsuffixed(i);
                    quote!(#p::reset_word(&mut self.__regs, #i, #reset, #keep, #absent);)
                })
            });
        quote!(#(#words)*)
    }

    /// The words of the model `this` just built that its parameters decide (`#block::new()` holds every plain
    /// reset value): a register whose reset value depends on them gets its own, and the absent fields are cleared.
    pub(super) fn init_words(&self, this: &TokenStream) -> TokenStream {
        let p = private();
        let stored = self.words().filter_map(|(reg, first)| Some((reg, first?)));
        let words = stored.flat_map(|(reg, first)| {
            let count = reg.array.as_ref().map_or(1, |(d, _)| d.count);
            let absent = self.absent(reg, this);
            let decided = absent.is_some() || !reg.resets.is_empty() || reg.reset_method.is_some();
            let reset = self.reset_value(reg, this);
            let absent = absent.unwrap_or_else(|| quote!(0));
            let p = p.clone();
            (first..first + count)
                .filter(move |_| decided)
                .map(move |i| {
                    let i = proc_macro2::Literal::u32_unsuffixed(i);
                    quote!(#p::reset_word(&mut #this.__regs, #i, #reset, 0, #absent);)
                })
        });
        quote!(#(#words)*)
    }

    /// Rewrites the field paths in `block`.
    pub(super) fn rewrite(&self, block: &mut syn::Block) {
        let mut paths = Paths { regs: self };
        paths.visit_block_mut(block);
    }
}

/// The type of the cell of field `f` of `reg` in an element's view over `block`: a field array's cells as an array,
/// which a declared index type indexes as it indexes the path, its port count their number.
fn view_cell_type(reg: &Reg, f: &Field, block: &Ident) -> TokenStream {
    let (p, ty) = (private(), value_type(reg, f));
    let cell = quote!(#p::ElementField<'a, #ty, #block>);
    match &f.array {
        None => cell,
        Some(super::list::Dim { index: Some(t), .. }) => {
            let count = quote!({ <#t as ::sim_periph::model::PortIndex>::COUNT });
            quote!(#p::ElementFields<#t, #cell, #count>)
        }
        Some(d) => {
            let count = proc_macro2::Literal::usize_unsuffixed(d.count as usize);
            quote!([#cell; #count])
        }
    }
}

/// The cell of field `f` in an element's view, from the element's `block`, `index`, and `word`, as [`view_cell_type`]
/// types it.
fn view_cell(f: &Field) -> TokenStream {
    let (p, width) = (private(), f.width);
    let cell = |lsb: u32| quote!(#p::element_field(block, (index, word), #lsb, #width));
    let Some(d) = &f.array else {
        return cell(f.lsb);
    };
    let cells = (0..d.count).map(|n| cell(f.lsb + n * f.width));
    let cells = quote!([#(#cells),*]);
    if d.index.is_some() {
        quote!(#p::ElementFields::new(#cells))
    } else {
        cells
    }
}

/// Whether `sig` is a reset method's: `fn ..(&self) -> u32`.
fn is_reset_signature(sig: &syn::Signature) -> bool {
    let returns_u32 = matches!(&sig.output, syn::ReturnType::Type(_, ty)
        if matches!(&**ty, Type::Path(p) if p.path.is_ident("u32")));
    super::hooks::mutable_receiver(sig) == Some(false) && sig.inputs.len() == 1 && returns_u32
}

/// Why `reg`, the register of `target`, can't take a reset method: a field or an element as the target, a register
/// array, reset values by parameter (`reset(p = V)`), or a reset method already; `None` where it can.
fn reset_refusal(target: &super::hooks::Target, reg: &Reg) -> Option<String> {
    if target.field.is_some() || target.reg_index.is_some() {
        Some("a reset method names a register: `#[reset(REG)]`".to_owned())
    } else if reg.array.is_some() {
        Some("a register array has no reset method".to_owned())
    } else if !reg.resets.is_empty() {
        Some(
            "a register with reset values by parameter (`reset(p = V)`) has no reset method"
                .to_owned(),
        )
    } else if reg.reset_method.is_some() {
        Some(format!(
            "a second reset method of `{}`: a register has one",
            target.reg
        ))
    } else {
        None
    }
}

/// The parameters the conditions of `regs` name (a field's `requires`, a register's reset values), each once with
/// its type from `description`.
fn required(regs: &[Reg], description: &Description) -> syn::Result<Vec<(Ident, syn::Path)>> {
    let mut params: Vec<(Ident, syn::Path)> = Vec::new();
    let conds = regs.iter().flat_map(|r| {
        let fields = r.fields.iter().filter_map(|f| f.requires.as_ref());
        fields
            .map(|q| &q.when)
            .chain(r.resets.iter().map(|(c, _)| c))
    });
    for (param, _) in conds.flat_map(|c| &c.0) {
        if params.iter().any(|(p, _)| p == param) {
            continue;
        }
        let Some(found) = description.params.iter().find(|p| p.name == *param) else {
            return Err(Error::new(
                param.span(),
                format!("`{param} = ..`: the description has no parameter `{param}`"),
            ));
        };
        let Type::Path(ty) = &found.ty else {
            return Err(Error::new_spanned(
                &found.ty,
                "a parameter a condition of the register list names has an enum type",
            ));
        };
        params.push((param.clone(), ty.path.clone()));
    }
    Ok(params)
}

/// The reset kinds the `survives` of the registers `regs` and their fields name.
fn survivals(regs: &[Reg]) -> impl Iterator<Item = &Ident> {
    regs.iter().flat_map(|r| {
        r.survives
            .iter()
            .chain(r.fields.iter().flat_map(|f| &f.survives))
    })
}

/// The mask of the bits of `reg` that survive the reset `kind`, as an expression over `kind`.
fn keep(reg: &Reg, kinds: Option<&Ident>) -> TokenStream {
    let Some(ty) = kinds else { return quote!(0) };
    let all = reg.fields.iter().fold(0, |m, f| m | f.bits());
    let mut arms = Vec::new();
    let mut by_kind: Vec<(Ident, u32)> = Vec::new();
    for (kind, bits) in reg.survives.iter().map(|k| (k, all)).chain(
        reg.fields
            .iter()
            .flat_map(|f| f.survives.iter().map(move |k| (k, f.bits()))),
    ) {
        match by_kind.iter_mut().find(|(k, _)| k == kind) {
            Some((_, m)) => *m |= bits,
            None => by_kind.push((kind.clone(), bits)),
        }
    }
    for (kind, mask) in by_kind {
        arms.push(quote!(#ty::#kind => #mask,));
    }
    if arms.is_empty() {
        return quote!(0);
    }
    quote!(match kind { #(#arms)* _ => 0 })
}

/// The [`crate::block`] entry of `reg`: its masks, reset value and field modes, and whether it is `served` by read
/// methods.
fn entry(reg: &Reg, served: bool) -> TokenStream {
    let name = &reg.name;
    let docs = &reg.docs;
    let array = reg.array.as_ref().map(|(d, _)| {
        let count = d.count as usize;
        quote!([#count])
    });
    let offset = hex(reg.offset);
    let stride = reg.array.as_ref().map(|(_, s)| {
        let s = hex(*s);
        quote!(, stride #s)
    });
    let masks = reg.fields.iter().flat_map(|f| {
        let count = f.array.as_ref().map_or(1, |d| d.count);
        (0..count).map(move |n| hex(f.mask(n)))
    });
    let fields = (!reg.fields.is_empty()).then(|| quote!(, fields [#(#masks),*]));
    let desc = desc(reg);
    let served = served.then(|| quote!(, served));
    quote!(#(#docs)* #name #array @ #offset #stride #fields #served = #desc;)
}

/// The mode masks of `reg` (in the order of [`mode_bits`]) and its implemented bits: what its descriptor holds.
fn masks(reg: &Reg) -> ([u32; 9], u32) {
    let mut masks = [0u32; 9];
    let mut implemented = 0;
    for f in &reg.fields {
        implemented |= f.bits();
        for (slot, set) in masks.iter_mut().zip(mode_bits(f.mode)) {
            if set {
                *slot |= f.bits();
            }
        }
    }
    (masks, implemented)
}

/// The descriptor of `reg`.
pub(super) fn desc(reg: &Reg) -> TokenStream {
    let (masks, implemented) = masks(reg);
    // A register is plain where no field has a mode beyond read-only (`masks[0]`) and read-write. A field a parameter
    // may rule out leaves the register plain: the instance whose parameters rule it out withholds the image store
    // (`instance_hooks` of sim-periph), and a bus write keeps the absent bits apart from the modes.
    let plain = masks[1..].iter().all(|&m| m == 0);
    let [ro, wo, w1c, w0c, w1s, w1t, rc, rs, wonce] = masks.map(hex);
    let (reset, implemented) = (hex(reg.reset), hex(implemented));
    quote! {
        ::sim_periph::regs::RegDesc {
            reset: #reset,
            implemented: #implemented,
            modes: ::sim_periph::regs::FieldModes { ro: #ro, wo: #wo, w1c: #w1c, w0c: #w0c, w1s: #w1s, w1t: #w1t,
                rc: #rc, rs: #rs, wonce: #wonce },
            plain: #plain,
            ..::sim_periph::regs::RegDesc::TEMPLATE
        }
    }
}

/// Which `FieldModes` masks a field of mode `mode` sets, in their order (ro, wo, w1c, w0c, w1s, w1t, rc, rs,
/// wonce).
fn mode_bits(mode: Mode) -> [bool; 9] {
    use super::list::Access;
    [
        mode.access == Access::ReadOnly,
        mode.access == Access::WriteOnly,
        mode.write == WriteMod::OneToClear,
        mode.write == WriteMod::ZeroToClear,
        mode.write == WriteMod::OneToSet,
        mode.write == WriteMod::OneToToggle,
        mode.read == ReadAction::Clear,
        mode.read == ReadAction::Set,
        mode.wonce,
    ]
}

fn hex(v: u32) -> syn::LitInt {
    syn::LitInt::new(&format!("{v:#X}"), Span::call_site())
}

/// The enum of a field whose values cover every bit pattern: `<Reg><Field>`.
fn value_enum(reg: &Reg, f: &Field) -> TokenStream {
    if !f.complete_values() {
        return TokenStream::new();
    }
    let p = private();
    let name = enum_name(reg, f);
    let variants: Vec<&Ident> = f.values.iter().map(|(v, _)| v).collect();
    let values: Vec<u32> = f.values.iter().map(|(_, v)| *v).collect();
    let docs = variants.iter().map(|v| format!(" `{v}`."));
    // One arm per bit pattern, the last one as `_`: every pattern has a value.
    let last = (1_u32 << f.width) - 1;
    let of = |pattern: u32| {
        f.values
            .iter()
            .find(|(_, v)| *v == pattern)
            .map(|(name, _)| name)
    };
    let lits = (0..last).map(proc_macro2::Literal::u32_unsuffixed);
    let arms: Vec<_> = (0..last).filter_map(of).collect();
    let rest = of(last);
    let mask = hex(f.mask(0) >> f.lsb);
    let doc = format!(" The values of `{}.{}`.", reg.name, f.name);
    let bool_conversions = bool_conversions(&name, f);
    quote! {
        #[doc = #doc]
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #[repr(u32)]
        pub enum #name { #(#[doc = #docs] #variants = #values,)* }

        impl #p::FieldValue for #name {
            fn from_bits(bits: u32) -> Self {
                match bits & #mask {
                    #(#lits => Self::#arms,)*
                    _ => Self::#rest,
                }
            }

            fn bits(self) -> u32 {
                self as u32
            }
        }

        #bool_conversions
    }
}

/// The conversions of the enum `name` of a 1-bit field with `bool`, the variant of encoding 1 as `true`; nothing
/// for a wider field.
fn bool_conversions(name: &Ident, f: &Field) -> TokenStream {
    if f.width != 1 {
        return TokenStream::new();
    }
    let p = private();
    quote! {
        impl ::core::convert::From<#name> for bool {
            fn from(value: #name) -> bool {
                #p::FieldValue::bits(value) == 1
            }
        }

        impl ::core::convert::From<bool> for #name {
            fn from(value: bool) -> #name {
                <#name as #p::FieldValue>::from_bits(u32::from(value))
            }
        }
    }
}

/// The request type `name` of `reg`: the access a read or write method of `reg` takes, owned, whose accessors are
/// recorded reads.
fn request_type(reg: &Reg, name: &Ident) -> TokenStream {
    let p = private();
    let doc = format!(
        " A bus read of `{}`, as its read methods take it: the master port, attributes, size, and lanes, \
         each a recorded read.",
        reg.name
    );
    quote! {
        #[doc = #doc]
        #[derive(Clone, Copy, Debug)]
        // An `allow`, not an `expect`: whether a method takes the request is up to the model (as for the
        // register accessors, hooks.rs).
        #[allow(dead_code, reason = "a register whose read methods may not take its request")]
        pub struct #name(#p::AccessRequest);

        // An `allow`, not an `expect`: which of the request's methods a method reads is up to the model.
        #[allow(dead_code, reason = "a request whose method may not read it")]
        impl #name {
            /// The master port that issued the access: a recorded read.
            #[must_use]
            pub fn master(&self) -> ::sim_periph::access::MasterPort {
                self.0.master()
            }

            /// The bus attributes of the access, without the master: a recorded read.
            #[must_use]
            pub fn attrs(&self) -> &::sim_periph::access::NeutralAttrs {
                self.0.attrs()
            }

            /// The size of the access: a recorded read.
            #[must_use]
            pub fn size(&self) -> ::sim_periph::Size {
                self.0.size()
            }

            /// The bits of the register the access addresses, its byte lanes in register position: a recorded
            /// read.
            #[must_use]
            pub fn lanes(&self) -> u32 {
                self.0.recorded_lanes()
            }
        }
    }
}

/// The marker type `name` of `reg`, which its field requests name (`FieldWrite<SpiTxdr, u8>`), with the register's
/// written value `value`.
fn marker_type(reg: &Reg, (name, value): (&Ident, &Ident)) -> TokenStream {
    let p = private();
    let doc = format!(
        " The register `{}`, as its field requests name it: `FieldRead<{name}>`, `FieldWrite<{name}, V>`.",
        reg.name
    );
    quote! {
        #[doc = #doc]
        #[derive(Clone, Copy, Debug)]
        // An `allow`, not an `expect`: whether a field method takes a request is up to the model.
        #[allow(dead_code, reason = "a register whose field methods may not take a request")]
        pub enum #name {}

        impl #p::WrittenRegister for #name {
            type Written = #value;

            fn of_bits(bits: u32) -> #value {
                #value(bits)
            }
        }
    }
}

/// The write request type `name` of `reg` and its written value `value`: the access a write method of `reg`
/// takes, as the request type `request` with the written word, typed by the register's fields.
fn write_type(reg: &Reg, (name, value): (&Ident, &Ident)) -> TokenStream {
    let p = private();
    let doc = format!(
        " A bus write of `{}`, as its write methods take it: the access, as its request type, and the value \
         written.",
        reg.name
    );
    let value_doc = format!(
        " The value a bus write gives `{}`: the written bits of the lanes the access covers, the stored word in the \
         others, by field. A write method reads the register's own fields as before the write; this is what the write \
         brings.",
        reg.name
    );
    let getters = reg.fields.iter().map(|f| getter(reg, f));
    quote! {
        #[doc = #doc]
        #[derive(Clone, Copy, Debug)]
        // An `allow`, not an `expect`: whether a method takes the write request is up to the model (as for the
        // read request above).
        #[allow(dead_code, reason = "a register whose write methods may not take its write request")]
        pub struct #name(#p::AccessRequest, u32);

        // An `allow`, not an `expect`: which of the write request's methods a method reads is up to the model.
        #[allow(dead_code, reason = "a write request whose method may not read it")]
        impl #name {
            /// The master port that issued the access: a recorded read.
            #[must_use]
            pub fn master(&self) -> ::sim_periph::access::MasterPort {
                self.0.master()
            }

            /// The bus attributes of the access, without the master: a recorded read.
            #[must_use]
            pub fn attrs(&self) -> &::sim_periph::access::NeutralAttrs {
                self.0.attrs()
            }

            /// The size of the access: a recorded read.
            #[must_use]
            pub fn size(&self) -> ::sim_periph::Size {
                self.0.size()
            }

            /// The bits of the register the access addresses, its byte lanes in register position: a recorded
            /// read.
            #[must_use]
            pub fn lanes(&self) -> u32 {
                self.0.recorded_lanes()
            }

            /// The value the write gives the register, by field.
            #[must_use]
            pub const fn written(&self) -> #value {
                #value(self.1)
            }
        }

        #[doc = #value_doc]
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        // An `allow`, not an `expect`: which fields of the written value a method reads is up to the model.
        #[allow(dead_code, reason = "a written value whose fields a method may not read")]
        pub struct #value(u32);

        // An `allow`, not an `expect`: as for the written value's type.
        #[allow(dead_code, reason = "a written value whose fields a method may not read")]
        impl #value {
            /// The written word.
            #[must_use]
            pub const fn bits(self) -> u32 {
                self.0
            }

            #(#getters)*
        }
    }
}

/// The getter of field `f` of `reg` in its written value: `fn dir(self) -> bool`, `fn l(self, n: Line) -> bool`
/// for an element of a field array.
fn getter(reg: &Reg, f: &Field) -> TokenStream {
    let p = private();
    let name = segment(&lower(&f.name), f.name.span());
    let ty = value_type(reg, f);
    let width = hex(f.mask(0) >> f.lsb);
    let doc = format!(" `{}` as written.", f.name);
    let n: Expr = syn::parse_quote!(n);
    let (index, lsb) = match &f.array {
        None => (
            None,
            proc_macro2::Literal::u32_unsuffixed(f.lsb).into_token_stream(),
        ),
        Some(d) => {
            let element = element_of(Some(d), Some(&n), |k| f.lsb + k * f.width);
            let ty = d
                .index
                .as_ref()
                .map_or_else(|| quote!(usize), |t| quote!(#t));
            (
                Some(quote!(, n: #ty)),
                element.map(|e| e.at()).unwrap_or_default(),
            )
        }
    };
    quote! {
        #[doc = #doc]
        #[must_use]
        pub fn #name(self #index) -> #ty {
            <#ty as #p::FieldValue>::from_bits((self.0 >> #lsb) & #width)
        }
    }
}

fn enum_name(reg: &Reg, f: &Field) -> Ident {
    let camel = |name: &Ident| super::describe::name_of(&Ident::new(&lower(name), name.span()));
    format_ident!("{}{}", camel(&reg.name), camel(&f.name))
}

/// The value type of field `f`'s cell.
pub(super) fn value_type(reg: &Reg, f: &Field) -> Type {
    if f.complete_values() {
        let name = enum_name(reg, f);
        return syn::parse_quote!(#name);
    }
    match f.width {
        1 => syn::parse_quote!(bool),
        2..=8 => syn::parse_quote!(u8),
        9..=16 => syn::parse_quote!(u16),
        _ => syn::parse_quote!(u32),
    }
}

/// A field path found in an expression.
struct Path<'a> {
    reg: &'a Reg,
    field: &'a Field,
    /// The storage index: the register's, or the element's of a register array.
    index: Element,
    /// The lowest bit: the field's, or the element's of a field array.
    lsb: Element,
    /// The path's `self`, whose hygiene the cell keeps.
    this: Expr,
    /// Where the path stands, for the compiler's messages about the cell.
    span: Span,
}

/// The rewriter of field paths.
struct Paths<'a> {
    regs: &'a Regs,
}

/// How a field path is used.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Use {
    Read,
    Write,
}

impl Paths<'_> {
    /// The field path `expr` stands for, if it is one: `self.reg.field`, with `[i]` after the register of an
    /// array and `[n]` after the field of an array.
    fn path(&self, expr: &Expr) -> Option<Path<'_>> {
        let (base, element) = match expr {
            Expr::Index(i) => (&*i.expr, Some(&*i.index)),
            other => (other, None),
        };
        let Expr::Field(field) = base else {
            return None;
        };
        let Member::Named(field_name) = &field.member else {
            return None;
        };
        let (reg_expr, reg_index) = match &*field.base {
            Expr::Index(i) => (&*i.expr, Some(&*i.index)),
            other => (other, None),
        };
        let Expr::Field(reg) = reg_expr else {
            return None;
        };
        let Member::Named(reg_name) = &reg.member else {
            return None;
        };
        let reg_base = &reg.base;
        if !matches!(&**reg_base, Expr::Path(p) if p.path.is_ident("self")) {
            return None;
        }
        let (reg, first) = self.regs.stored(&unraw(reg_name))?;
        let field_name = unraw(field_name);
        let f = reg.fields.iter().find(|f| field_name == lower(&f.name))?;
        if !self.regs.has_cell(reg, f) {
            return None;
        }
        let (reg_index, element) = (
            reg_index.map(|e| self.rewritten(e)),
            element.map(|e| self.rewritten(e)),
        );
        let index = element_of(
            reg.array.as_ref().map(|(d, _)| d),
            reg_index.as_ref(),
            |n| first + n,
        )?;
        let lsb = element_of(f.array.as_ref(), element.as_ref(), |n| f.lsb + n * f.width)?;
        Some(Path {
            reg,
            field: f,
            index,
            lsb,
            this: (**reg_base).clone(),
            span: syn::spanned::Spanned::span(expr),
        })
    }

    /// The field cell of `path` for `how`; a written one of a field that `requires` a parameter stores only while
    /// the field is present. An element of a field array before its `from` is always present: the cell names its
    /// position once, in `__element`.
    fn cell(&self, path: &Path<'_>, how: Use) -> Expr {
        let this = &path.this;
        let Some(requires) = path.field.requires.as_ref().filter(|_| how != Use::Read) else {
            return Self::field_cell(path, how, &path.lsb.at());
        };
        let present = self.regs.holds(&requires.when, &quote!(#this));
        match &path.lsb.position {
            Some(position) if requires.from > 0 => {
                let (table, from) = (
                    &path.lsb.table,
                    proc_macro2::Literal::u32_unsuffixed(requires.from),
                );
                let cell = Self::field_cell(path, how, &quote!(#table[__element]));
                syn::parse_quote!({
                    let __element = #position;
                    #cell.present(__element < #from || #present)
                })
            }
            _ => {
                let cell = Self::field_cell(path, how, &path.lsb.at());
                syn::parse_quote!(#cell.present(#present))
            }
        }
    }

    /// The field cell of `path` for `how` at the lowest bit `lsb`, its presence aside.
    fn field_cell(path: &Path<'_>, how: Use, lsb: &TokenStream) -> Expr {
        let p = private();
        let Path {
            reg,
            field,
            index,
            this,
            span,
            ..
        } = path;
        let index = index.at();
        let span = *span;
        let ty = value_type(reg, field);
        let width = field.width;
        match how {
            // Model code writes any field, whatever its access type: the access type rules only the bus.
            Use::Write => {
                syn::parse_quote_spanned!(span=> #p::field_mut::<#ty, _>(&mut #this.__regs, #index, #lsb, #width))
            }
            Use::Read => {
                syn::parse_quote_spanned!(span=> #p::field::<#ty, _>(&#this.__regs, #index, #lsb, #width))
            }
        }
    }

    /// The view of one element of a register array that `expr` names, if it does (`self.cxsr[c]`): the element's
    /// field cells, built where the expression stands (`let sr = &self.cxsr[c];` keeps it by temporary lifetime
    /// extension, `*sr.tcf` reads a field).
    fn element_view(&self, expr: &Expr) -> Option<Expr> {
        let Expr::Index(i) = expr else { return None };
        let Expr::Field(reg) = &*i.expr else {
            return None;
        };
        let (Member::Named(name), Expr::Path(base)) = (&reg.member, &*reg.base) else {
            return None;
        };
        if !base.path.is_ident("self") {
            return None;
        }
        let (r, first) = self.regs.stored(&unraw(name))?;
        let dim = r.array.as_ref().map(|(d, _)| d)?;
        let index = array_element(dim, &self.rewritten(&i.index), |n| first + n).at();
        let (view, span) = (self.regs.view(r), syn::spanned::Spanned::span(expr));
        Some(syn::parse_quote_spanned!(span=> #view::of(&#base.__regs, #index)))
    }

    /// A copy of the index expression `expr` of a field path, its own field paths rewritten
    /// (`self.cxcr[*self.cr.sel]`).
    fn rewritten(&self, expr: &Expr) -> Expr {
        let mut expr = expr.clone();
        Paths { regs: self.regs }.visit_expr_mut(&mut expr);
        expr
    }

    /// Rewrites `expr` if it is a field path used as `how`; visits it otherwise.
    fn place(&mut self, expr: &mut Expr, how: Use) {
        let target = match expr {
            Expr::Unary(syn::ExprUnary {
                op: syn::UnOp::Deref(_),
                expr,
                ..
            }) => &mut **expr,
            other => other,
        };
        match self.path(target).map(|p| self.cell(&p, how)) {
            Some(cell) => *target = cell,
            None => self.visit_expr_mut(target),
        }
    }
}

/// A number of a path that its array element decides: a literal without an array, or a table indexed by the
/// element's position.
struct Element {
    /// The literal, or the table `[a, b, ..]`.
    table: TokenStream,
    /// The position of the element, `element::<I>(n)`: `None` without an array.
    position: Option<TokenStream>,
}

impl Element {
    /// The number: the literal, or the table at the position.
    fn at(&self) -> TokenStream {
        let table = &self.table;
        match &self.position {
            Some(position) => quote!(#table[#position]),
            None => table.clone(),
        }
    }
}

/// The number of an element: `at(0)` without an array, or a table of `at(n)` indexed by the converted index
/// `element` of type `dim.index` (`usize` without one), the table of a declared index type as long as its port
/// count. `None` where the path and the array don't match.
///
/// The table is a borrowed array of literals, which the compiler promotes to a constant: an access loads one entry
/// of it, where an array value would be built on the stack at each access.
fn element_of(
    dim: Option<&super::list::Dim>,
    element: Option<&Expr>,
    at: impl Fn(u32) -> u32,
) -> Option<Element> {
    match (dim, element) {
        (None, None) => {
            let at = proc_macro2::Literal::u32_unsuffixed(at(0));
            Some(Element {
                table: quote!(#at),
                position: None,
            })
        }
        (Some(d), Some(e)) => Some(array_element(d, e, at)),
        _ => None,
    }
}

/// The number of element `element` of the array `dim`: a table of `at(n)` indexed by the converted index, the table
/// of a declared index type as long as its port count.
fn array_element(dim: &super::list::Dim, element: &Expr, at: impl Fn(u32) -> u32) -> Element {
    let p = private();
    let table = (0..dim.count).map(|n| proc_macro2::Literal::u32_unsuffixed(at(n)));
    let (ty, table) = match &dim.index {
        // A declared index type types the table by its port count: an array of another element count doesn't
        // compile.
        Some(t) => (
            quote!(#t),
            quote!({
                let table: &[_; <#t as ::sim_periph::model::PortIndex>::COUNT] = &[#(#table),*];
                table
            }),
        ),
        None => (quote!(usize), quote!((&[#(#table),*]))),
    };
    Element {
        table,
        position: Some(quote!(#p::element::<#ty>(#element))),
    }
}

impl VisitMut for Paths<'_> {
    fn visit_expr_mut(&mut self, expr: &mut Expr) {
        match expr {
            Expr::Assign(a) => {
                self.place(&mut a.left, Use::Write);
                self.visit_expr_mut(&mut a.right);
            }
            Expr::Binary(b) if is_compound(&b.op) => {
                self.place(&mut b.left, Use::Write);
                self.visit_expr_mut(&mut b.right);
            }
            Expr::Reference(r) if r.mutability.is_some() => self.place(&mut r.expr, Use::Write),
            other => {
                let rewritten = (self.path(other).map(|p| self.cell(&p, Use::Read)))
                    .or_else(|| self.element_view(other));
                match rewritten {
                    Some(expr) => *other = expr,
                    None => syn::visit_mut::visit_expr_mut(self, other),
                }
            }
        }
    }
}

/// Whether `op` is a compound assignment (`+=`, `|=`, ..).
fn is_compound(op: &syn::BinOp) -> bool {
    use syn::BinOp::{
        AddAssign, BitAndAssign, BitOrAssign, BitXorAssign, DivAssign, MulAssign, RemAssign,
        ShlAssign, ShrAssign, SubAssign,
    };
    matches!(
        op,
        AddAssign(_)
            | SubAssign(_)
            | MulAssign(_)
            | DivAssign(_)
            | RemAssign(_)
            | BitXorAssign(_)
            | BitAndAssign(_)
            | BitOrAssign(_)
            | ShlAssign(_)
            | ShrAssign(_)
    )
}
