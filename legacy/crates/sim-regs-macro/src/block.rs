//! The register block of a model module: the one generator of the `RegisterBlock` contract (storage, index
//! constants, descriptor table, offset decoding, the constructor with the reset values). The register list of
//! `#[model]` ([`crate::module`]) invokes it with the list's entries. The block holds a `RegStorage` of its word count
//! and image pages, and passes itself to each of its accessors, which take the block's slots and fields from its
//! `StorageShape` of that word count; so the block implements the traits that need them (`Clone`, `PartialEq`,
//! `Debug`, the serde pair, `Cells`, and `Drop`) through the storage.

use proc_macro2::{Span, TokenStream};
use quote::quote;
use std::collections::{BTreeMap, BTreeSet};
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{Attribute, Error, Expr, Ident, LitInt, Token, Visibility};

/// Expands the macro; errors become `compile_error!`.
pub(crate) fn register_block(input: TokenStream) -> TokenStream {
    syn::parse2::<Block>(input)
        .and_then(|b| b.expand())
        .unwrap_or_else(Error::into_compile_error)
}

/// `#[attrs] vis struct Name;`, then the registers.
struct Block {
    attrs: Vec<Attribute>,
    vis: Visibility,
    name: Ident,
    regs: Vec<Reg>,
}

/// `#[doc] NAME @ OFFSET[, fields [MASK, …]][, served] = DESC;` or
/// `#[doc] NAME[COUNT] @ OFFSET[, stride STRIDE][, fields [MASK, …]][, served] = DESC;`, in the order the register
/// list writes them (the field masks in field order: each field is one cell, at its lowest bit, and a register
/// without the list is one field; `served`: a register served by read methods, which has no word).
struct Reg {
    docs: Vec<Attribute>,
    name: Ident,
    /// Element count and stride of an array.
    array: Option<(usize, u32)>,
    offset: u32,
    /// The field cells: the lowest bit of each field (bit 0 without a field list).
    fields: u32,
    /// Served by read methods: no word, no field cells (model.md "Register fields").
    served: bool,
    /// The descriptor (`name` and `offset` filled in by the macro).
    desc: Expr,
}

/// Takes the option `, KEY` if it comes next.
fn option(input: ParseStream<'_>, key: &str) -> bool {
    // The step never fails: it takes the two tokens or leaves the cursor.
    input
        .step(|cursor| {
            let comma = cursor.punct().filter(|(p, _)| p.as_char() == ',');
            let found = comma
                .and_then(|(_, rest)| rest.ident())
                .filter(|(ident, _)| ident == key);
            Ok(found.map_or((false, *cursor), |(_, rest)| (true, rest)))
        })
        .unwrap_or(false)
}

/// `[MASK, …]`, the masks of the fields the register list declares (each a run of contiguous bits, in field order):
/// each shares no bit with another. The field cells: the lowest bit of each mask.
fn field_masks(input: ParseStream<'_>) -> syn::Result<u32> {
    let inner;
    syn::bracketed!(inner in input);
    let masks = Punctuated::<LitInt, Token![,]>::parse_terminated(&inner)?;
    let (mut taken, mut cells) = (0, 0);
    for lit in masks {
        let mask: u32 = lit.base10_parse()?;
        if mask & taken != 0 {
            return Err(Error::new(
                lit.span(),
                "a field mask shares no bit with another field",
            ));
        }
        taken |= mask;
        cells |= mask.isolate_lowest_one();
    }
    Ok(cells)
}

impl Parse for Block {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let attrs = input.call(Attribute::parse_outer)?;
        let vis = input.parse()?;
        input.parse::<Token![struct]>()?;
        let name = input.parse()?;
        input.parse::<Token![;]>()?;
        let mut regs = Vec::new();
        while !input.is_empty() {
            regs.push(input.parse()?);
        }
        Ok(Self {
            attrs,
            vis,
            name,
            regs,
        })
    }
}

impl Parse for Reg {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let docs = input.call(Attribute::parse_outer)?;
        let name: Ident = input.parse()?;
        let count = if input.peek(syn::token::Bracket) {
            let inner;
            syn::bracketed!(inner in input);
            Some(positive(&inner.parse::<LitInt>()?)?)
        } else {
            None
        };
        input.parse::<Token![@]>()?;
        let offset = input.parse::<LitInt>()?;
        let stride = if option(input, "stride") {
            input.parse::<LitInt>()?.base10_parse()?
        } else {
            4
        };
        let fields = if option(input, "fields") {
            field_masks(input)?
        } else {
            1
        };
        let served = option(input, "served");
        input.parse::<Token![=]>()?;
        let desc = input.parse()?;
        input.parse::<Token![;]>()?;
        if stride % 4 != 0 || stride == 0 {
            return Err(Error::new(
                name.span(),
                "the stride is a non-zero multiple of 4",
            ));
        }
        Ok(Self {
            docs,
            name,
            array: count.map(|n| (n, stride)),
            offset: aligned(&offset)?,
            fields,
            served,
            desc,
        })
    }
}

fn positive(lit: &LitInt) -> syn::Result<usize> {
    match lit.base10_parse()? {
        0 => Err(Error::new(lit.span(), "an array has at least one element")),
        n => Ok(n),
    }
}

fn aligned(lit: &LitInt) -> syn::Result<u32> {
    let offset: u32 = lit.base10_parse()?;
    if offset.is_multiple_of(4) {
        Ok(offset)
    } else {
        Err(Error::new(lit.span(), "register offsets are word aligned"))
    }
}

impl Reg {
    /// Records the element offsets in `taken` (offset to register name); errors on an offset taken before.
    fn claim(&self, taken: &mut BTreeMap<u32, String>, offsets: &[u32]) -> syn::Result<()> {
        for &o in offsets {
            if let Some(other) = taken.insert(o, self.name.to_string()) {
                let msg = format!("offset {o:#X} is also covered by {other}");
                return Err(Error::new(self.name.span(), msg));
            }
        }
        Ok(())
    }

    /// The element offsets (one for a register).
    fn offsets(&self) -> syn::Result<Vec<u32>> {
        let (count, stride) = self.array.unwrap_or((1, 4));
        let last = u32::try_from(count - 1)
            .ok()
            .filter(|&n| {
                n.checked_mul(stride)
                    .and_then(|d| d.checked_add(self.offset))
                    .and_then(|o| o.checked_add(4))
                    .is_some()
            })
            .ok_or_else(|| Error::new(self.name.span(), "the register leaves the 32-bit window"))?;
        Ok((0..=last).map(|n| self.offset + n * stride).collect())
    }
}

/// `0x1234` as an unsuffixed hex literal.
fn hex(v: u32) -> LitInt {
    LitInt::new(&format!("{v:#X}"), Span::call_site())
}

/// `UsartRegs` -> `usart_regs`: an underscore before each upper-case letter that follows a lower-case letter or
/// a digit, everything lower case.
pub(crate) fn snake(name: &str) -> String {
    let mut out = String::new();
    let mut after_lower = false;
    for c in name.chars() {
        if c.is_ascii_uppercase() && after_lower {
            out.push('_');
        }
        after_lower = c.is_ascii_lowercase() || c.is_ascii_digit();
        out.push(c.to_ascii_lowercase());
    }
    out
}

/// The descriptor of the element of register `reg` at offset `o`.
fn element_desc(reg: &Reg, o: u32) -> TokenStream {
    let (name, o, desc) = (reg.name.to_string(), hex(o), &reg.desc);
    quote!(::sim_periph::regs::RegDesc { name: #name, offset: #o, ..#desc })
}

/// The index of each register's first element in the descriptor table, and its element offsets.
type Layout = Vec<(usize, Vec<u32>)>;

/// One storage word, in storage order: the element of a register not served by read methods.
struct Word {
    /// Its register's index in the descriptor table.
    register: usize,
    /// Its slot in the register image: its offset / 4.
    slot: u32,
    /// Its field cells (`Reg::fields`).
    fields: u32,
}

/// The words of one image page, `sim_types::image::PAGE_WORDS`: a proc macro can't read that constant, so the
/// page-edge test of `sim-periph` (`regs/image_tests.rs`) checks the pages a block gets against it.
const PAGE_WORDS: usize = 1024;

/// The slots of a register image an image mapping can number: every `u16`.
const MAX_SLOTS: usize = u16::MAX as usize + 1;

/// The size of a block's register image, and its slots as the layout takes them.
struct Image {
    /// The extent: the end of the last register, 0 without registers.
    extent: u32,
    /// The pages: the stored words of the extent and one view slot per register, at least one.
    pages: usize,
    /// The words of the extent as a slot: the first view slot.
    first_view: u16,
    /// Per register, in the order of the descriptor table: the slot of its stored word and its view slot.
    slots: Vec<(u16, u16)>,
}

impl Image {
    /// The image of the block `name` of `count` registers laid out as `layout`; errors if its slots (the stored
    /// words of the extent and one view slot per register) do not all fit a `u16`, as an image mapping numbers them:
    /// the layout takes each as a `u16`.
    fn of(name: &Ident, layout: &Layout, count: usize) -> syn::Result<Self> {
        let offsets = || layout.iter().flat_map(|(_, offsets)| offsets);
        let extent = offsets().max().map_or(0, |o| o + 4);
        let words = extent as usize / 4;
        let slot = |s: usize| u16::try_from(s).ok();
        let numbers = (offsets().zip(words..))
            .map(|(o, view)| slot(*o as usize / 4).zip(slot(view)))
            .collect::<Option<Vec<_>>>();
        let total = words + count;
        let Some((first_view, slots)) = slot(words).zip(numbers) else {
            let msg = format!(
                "the register image has {total} slots (one per word of the extent and one per register), more \
                 than {MAX_SLOTS}"
            );
            return Err(Error::new(name.span(), msg));
        };
        Ok(Self {
            extent,
            pages: total.div_ceil(PAGE_WORDS).max(1),
            first_view,
            slots,
        })
    }

    /// The words of the extent.
    const fn words(&self) -> usize {
        self.extent as usize / 4
    }
}

impl Block {
    /// Every register's first index in the descriptor table and element offsets; errors on duplicate names or
    /// offsets.
    fn layout(&self) -> syn::Result<Layout> {
        let mut names = BTreeSet::new();
        let mut taken = BTreeMap::new();
        let mut next = 0;
        let mut layout = Vec::new();
        for reg in &self.regs {
            if !names.insert(reg.name.to_string()) {
                return Err(Error::new(reg.name.span(), "register declared twice"));
            }
            let elements = reg.offsets()?;
            reg.claim(&mut taken, &elements)?;
            let len = elements.len();
            layout.push((next, elements));
            next += len;
        }
        Ok(layout)
    }

    /// The storage words of the registers laid out as `layout`, and per register element (in descriptor order) its
    /// storage index, `None` for an element of a served register.
    fn words(&self, layout: &Layout) -> (Vec<Word>, Vec<Option<usize>>) {
        let elements = (self.regs.iter().zip(layout)).flat_map(|(reg, (first, offsets))| {
            (offsets.iter().enumerate()).map(move |(n, &o)| (reg, first + n, o))
        });
        let (mut words, mut word_of) = (Vec::new(), Vec::new());
        for (reg, register, o) in elements {
            word_of.push((!reg.served).then_some(words.len()));
            if !reg.served {
                let (slot, fields) = (o / 4, reg.fields);
                words.push(Word {
                    register,
                    slot,
                    fields,
                });
            }
        }
        (words, word_of)
    }

    /// The descriptor table, in register order.
    fn table(&self, layout: &Layout) -> TokenStream {
        let elements = (self.regs.iter().zip(layout))
            .flat_map(|(reg, (_, offsets))| offsets.iter().map(move |&o| element_desc(reg, o)));
        quote!([#(#elements),*])
    }

    fn expand(&self) -> syn::Result<TokenStream> {
        let layout = self.layout()?;
        let count = layout.last().map_or(0, |(first, e)| first + e.len());
        let table = self.table(&layout);
        let consts = self
            .regs
            .iter()
            .zip(&layout)
            .map(|(reg, &(first, _))| self.constant(reg, first));
        let image = Image::of(&self.name, &layout, count)?;
        let (words, word_of) = self.words(&layout);
        let storage = self.storage(words.len(), image.pages);
        let traits = self.storage_traits();
        let constructor = self.constructor(words.len());
        let block_impl = self.block_impl((&layout, &word_of), (count, words.len()), &image);
        let descs = self.descs(count, &table);
        let shape = self.shape(&words);
        let field_cells = self.field_cells();
        let name = &self.name;
        Ok(quote! {
            #storage

            #shape

            #traits

            impl #name {
                #(#consts)*
            }

            #constructor

            #block_impl

            #descs

            #field_cells
        })
    }

    /// The static of the block's descriptor table, from which `descs`, the reset, and the layout of `visit_image`
    /// are built.
    fn descs(&self, count: usize, table: &TokenStream) -> TokenStream {
        let descs = self.table_static();
        let doc = format!(
            " The descriptor table of `{}`, in register order.",
            self.name
        );
        quote! {
            #[doc = #doc]
            static #descs: [::sim_periph::regs::RegDesc; #count] = #table;
        }
    }

    /// The shape of the block's storage (`StorageShape`): the register, the slot, and the field cells of each word
    /// `words`, in storage order, for its word count.
    fn shape(&self, words: &[Word]) -> TokenStream {
        let (name, count) = (&self.name, words.len());
        let registers = words.iter().map(|w| w.register);
        let slots = words.iter().map(|w| w.slot);
        let fields = words.iter().map(|w| w.fields);
        quote! {
            impl ::sim_periph::__private::StorageShape<#count> for #name {
                const REGISTERS: [usize; #count] = [#(#registers),*];
                const SLOTS: [u32; #count] = [#(#slots),*];
                const FIELDS: [u32; #count] = [#(#fields),*];
            }
        }
    }

    /// The name of the static of the block's descriptor table: `UsartRegs` -> `USART_REGS_DESCS`.
    fn table_static(&self) -> Ident {
        let name = format!("{}_DESCS", snake(&self.name.to_string()).to_uppercase());
        Ident::new(&name, self.name.span())
    }

    /// The storage struct: its words in a `RegStorage`, whose fields the block's module can't reach, so every read
    /// and write of a word goes through an accessor that records its cell.
    fn storage(&self, count: usize, pages: usize) -> TokenStream {
        let Self {
            attrs, vis, name, ..
        } = self;
        quote! {
            #(#attrs)*
            #vis struct #name {
                /// The words in the block's register image, their write-once locks, the places of their cells, and
                /// the register write in progress.
                storage: ::sim_periph::regs::RegStorage<#count, #pages>,
            }
        }
    }

    /// The traits of the block that need its slots or fields, through its storage: a copy has no place, equality
    /// compares the words and locks, the saved form is the words and locks in storage order, and a drop records the
    /// replacement of the field cells, as a `State`'s drop does.
    fn storage_traits(&self) -> TokenStream {
        let name = &self.name;
        let shown = name.to_string();
        let serde = quote!(::sim_periph::__private::serde);
        quote! {
            impl ::core::fmt::Debug for #name {
                fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                    self.storage.debug::<Self>(#shown, f)
                }
            }

            impl ::core::clone::Clone for #name {
                fn clone(&self) -> Self {
                    Self { storage: self.storage.copy::<Self>() }
                }
            }

            impl ::core::cmp::PartialEq for #name {
                fn eq(&self, other: &Self) -> bool {
                    self.storage.same::<Self>(&other.storage)
                }
            }

            impl ::core::cmp::Eq for #name {}

            impl #serde::Serialize for #name {
                fn serialize<Z: #serde::Serializer>(&self, serializer: Z) -> ::core::result::Result<Z::Ok, Z::Error> {
                    self.storage.save::<Self, Z>(serializer)
                }
            }

            impl<'de> #serde::Deserialize<'de> for #name {
                fn deserialize<D: #serde::Deserializer<'de>>(
                    deserializer: D,
                ) -> ::core::result::Result<Self, D::Error> {
                    ::sim_periph::regs::RegStorage::load::<Self, D>(deserializer).map(|storage| Self { storage })
                }
            }

            impl ::core::ops::Drop for #name {
                fn drop(&mut self) {
                    self.storage.drop_cells::<Self>();
                }
            }
        }
    }

    /// `new()` and `Default`: every register at its reset value, which `new()` writes.
    fn constructor(&self, count: usize) -> TokenStream {
        let Self { vis, name, .. } = self;
        let descs = self.table_static();
        quote! {
            impl #name {
                /// Every register at its reset value.
                #[must_use]
                #vis fn new() -> Self {
                    static RESET: [u32; #count] = ::sim_periph::__private::reset_values(
                        &#descs,
                        &<#name as ::sim_periph::__private::StorageShape<#count>>::REGISTERS,
                    );
                    Self { storage: ::sim_periph::regs::RegStorage::new::<Self>(&RESET) }
                }
            }

            /// Every register at its reset value.
            impl ::core::default::Default for #name {
                fn default() -> Self {
                    Self::new()
                }
            }
        }
    }

    /// `impl RegisterBlock` of `count` registers and `words` storage words: `index_of` per element offset, `word_of`
    /// from `word_of` (per register element, its storage index), the descriptor table.
    fn block_impl(
        &self,
        (layout, word_of): (&Layout, &[Option<usize>]),
        (count, words): (usize, usize),
        image: &Image,
    ) -> TokenStream {
        let arms = layout.iter().flat_map(|(first, offsets)| {
            offsets.iter().enumerate().map(move |(n, &o)| {
                let (o, i) = (hex(o), first + n);
                quote!(#o => ::core::option::Option::Some(#i),)
            })
        });
        let name = &self.name;
        let descs = self.table_static();
        let extent = hex(image.extent);
        let pages = image.pages;
        let storage_access = Self::storage_access();
        let visit_image = self.visit_image(count, image);
        let word_of = Self::word_of(word_of, words);
        quote! {
            impl ::sim_periph::__private::RegisterBlock for #name {
                const EXTENT: u32 = #extent;
                const COUNT: usize = #count;
                const IMAGE_PAGES: usize = #pages;

                fn index_of(offset: u32) -> ::core::option::Option<usize> {
                    match offset {
                        #(#arms)*
                        _ => ::core::option::Option::None,
                    }
                }

                fn descs(&self) -> &'static [::sim_periph::regs::RegDesc] {
                    &#descs
                }

                #word_of

                #visit_image

                #storage_access
            }
        }
    }

    /// `word_of` of `impl RegisterBlock`: per register element its storage index (`word_of`); the identity where every
    /// register has its word (`words` of them), so a block without a served register looks nothing up.
    fn word_of(word_of: &[Option<usize>], words: usize) -> TokenStream {
        let option = quote!(::core::option::Option);
        let body = if word_of.len() == words {
            quote!(#option::Some(index))
        } else {
            let count = word_of.len();
            let entries = (word_of.iter())
                .map(|w| w.map_or_else(|| quote!(#option::None), |w| quote!(#option::Some(#w))));
            quote!({
                const WORDS: [#option<usize>; #count] = [#(#entries),*];
                WORDS[index]
            })
        };
        quote! {
            #[inline]
            fn word_of(index: usize) -> #option<usize> {
                #body
            }
        }
    }

    /// `visit_image` of `impl RegisterBlock`: the block's image of `pages` pages with the layout of its descriptor
    /// table, from the block's words and the table's store masks and allowances. The extent and each register's
    /// stored slot and view slot (the extent plus its index) are `u16` literals ([`Image::of`]).
    fn visit_image(&self, count: usize, image: &Image) -> TokenStream {
        let (pages, words, extent) = (image.pages, image.words(), image.first_view);
        let slots = image
            .slots
            .iter()
            .map(|(word, view)| quote!((#word, #view)));
        let descs = self.table_static();
        quote! {
            fn visit_image<V: ::sim_periph::__private::ImageVisitor>(&self, visitor: &mut V) {
                static WORDS: [u16; #words] = ::sim_periph::__private::image_words::<#words, #count>(
                    &[#(#slots),*],
                );
                static MASKS: [u32; #count] = ::sim_periph::__private::image_masks(&#descs);
                static ALLOWS: [u8; #count] = ::sim_periph::__private::image_allows(&#descs);
                static LAYOUT: ::sim_periph::__private::SizedLayout<#pages> =
                    ::sim_periph::__private::SizedLayout::new(::sim_periph::__private::ImageLayout::new(
                        #extent, &WORDS, &MASKS, &ALLOWS
                    ));
                self.storage.visit_image(&LAYOUT, visitor);
            }
        }
    }

    /// The storage access of `impl RegisterBlock`, through the block's `RegStorage`: every value records the field
    /// cells it reads, every handle carries its fields' cells, a field store folds into the register write in
    /// progress; a restore takes the saved words into the block's own image.
    fn storage_access() -> TokenStream {
        let (regs, private) = (quote!(::sim_periph::regs), quote!(::sim_periph::__private));
        quote! {
                fn restore(&mut self, saved: &Self) {
                    self.storage.restore::<Self>(&saved.storage);
                }

                #[inline]
                fn value(&self, index: usize) -> #regs::RegValue {
                    self.storage.value::<Self>(index)
                }

                #[inline]
                fn reg_mut(&mut self, index: usize) -> #regs::RegMut<'_> {
                    let descs = #private::RegisterBlock::descs(self);
                    self.storage.reg_mut::<Self>(index, descs)
                }

                #[inline]
                fn begin_write(&mut self, index: usize) {
                    self.storage.begin_write(index);
                }

                #[inline]
                fn field_bits(&self, index: usize, mask: u32) -> u32 {
                    self.storage.field_bits::<Self>(index, mask)
                }

                #[inline]
                fn put_field(&mut self, index: usize, mask: u32, bits: u32) {
                    let descs = #private::RegisterBlock::descs(self);
                    self.storage.put_field::<Self>(index, mask, bits, descs);
                }

                #[inline]
                fn end_write(&mut self) -> (u32, u32) {
                    self.storage.end_write()
                }
        }
    }

    /// The cells of the block: the field cells of its `RegStorage`, in storage order from the block's base.
    fn field_cells(&self) -> TokenStream {
        let name = &self.name;
        quote! {
            impl ::sim_periph::__private::CellsSeal for #name {}

            /// The field cells of the storage, in storage order.
            impl ::sim_periph::Cells for #name {
                fn visit_cells(&mut self, v: &mut ::sim_periph::CellVisitor<'_>) {
                    self.storage.visit_cells::<Self>(v);
                }
            }
        }
    }

    /// The `RegId` or `RegArray` constant of `reg`, stored from index `first`; writable if a bus write can
    /// change a bit of it.
    fn constant(&self, reg: &Reg, first: usize) -> TokenStream {
        let Reg {
            docs,
            name,
            offset,
            desc,
            ..
        } = reg;
        let vis = &self.vis;
        let offset = hex(*offset);
        let writable = quote!({
            const DESC: ::sim_periph::regs::RegDesc = #desc;
            DESC.writable() != 0
        });
        let location = match reg.array {
            None => format!("`{name}` at offset {offset}."),
            Some((n, s)) => format!("`{name}[{n}]` at offset {offset}, stride {s}."),
        };
        let docs = if docs.is_empty() {
            quote!(#[doc = #location])
        } else {
            quote!(#(#docs)*)
        };
        match reg.array {
            None => quote! {
                #docs
                #vis const #name: ::sim_periph::regs::RegId = ::sim_periph::regs::RegId {
                    index: #first,
                    offset: #offset,
                    writable: #writable,
                };
            },
            Some((len, stride)) => quote! {
                #docs
                #vis const #name: ::sim_periph::regs::RegArray = ::sim_periph::regs::RegArray {
                    first: #first,
                    len: #len,
                    offset: #offset,
                    stride: #stride,
                    writable: #writable,
                };
            },
        }
    }
}

#[cfg(test)]
#[path = "block_tests.rs"]
mod tests;
