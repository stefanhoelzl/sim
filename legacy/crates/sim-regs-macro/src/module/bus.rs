//! The bus side of a model's registers (model.md "Read and write methods"): the `RegisterMethods` impl that
//! dispatches a bus access by register index to the read and write methods, and the arguments and answers of
//! each call.
//!
//! A method's arguments after `self` are matched by what they are: `fx: &mut Effects` gets the action's effects (a
//! view's, to warn only: model.md "Effects"), the register's request type (`SpiTxdrRequest`, `SpiTxdrWrite`) or a
//! field's (`FieldRead<SpiTxdr>`, `FieldWrite<SpiTxdr, V>`) the access, and the index name of the target (`n` of
//! `ISER[n]`) the element's index; nothing else, so a write method reads its written value from its request. Its
//! return type decides the answer: `Result<V, E>`, `Reply<V, E>`,
//! `impl Timeline<Value = V>` (read at the access instant), or `V`.
//! A method that returns a `Reply` joins its completion into the access's `timing`; the framework hands a timed
//! access to the master once, after the read actions and the writes of the access.
//!
//! An element of an `unmodeled` register has no method: its read is storage and its write goes through the field
//! modes, and both first set its mark in `Model`'s hidden `__unmodeled`, which warns `Unmodeled { offset }` once. Its
//! read class is storage that can change the model, so a tool's peek reads its storage without the mark.

use proc_macro2::{Literal, Span, TokenStream};
use quote::quote;
use syn::{Error, FnArg, Ident, Pat, ReturnType, Type};

use super::alias::Aliases;
use super::check::Rules;
use super::fields::{Regs, lower};
use super::hooks::{Hooks, Method, Way};
use super::list::{Field, Reg};
use super::private;

/// One element of a register: its register index, its element number, and the register.
struct Element<'a> {
    /// Its index in the descriptor table.
    index: u32,
    /// Its storage index, `None` for an element of a register served by read methods.
    word: Option<u32>,
    n: u32,
    reg: &'a Reg,
    /// The register's request type.
    request: Ident,
    /// The register's write request type.
    write: Ident,
    /// The register's marker type, which its field requests name.
    marker: Ident,
}

/// What a call reads or writes: the whole register, or element `n` of a field.
#[derive(Clone, Copy)]
enum Part<'a> {
    Reg,
    Field(&'a Field, u32),
}

/// The per-index tables and the match arms of the dispatch.
#[derive(Default)]
struct Tables {
    reads: Vec<TokenStream>,
    writes: Vec<bool>,
    kept: Vec<u32>,
    views: Vec<TokenStream>,
    /// The arms of `read_warning_view`: per element whose `&self` read methods take `fx` to warn, its value.
    warning_views: Vec<TokenStream>,
    /// Per element: whether its read is a view that warns (model.md "Effects").
    warns: Vec<bool>,
    actions: Vec<TokenStream>,
    written: Vec<TokenStream>,
    /// The arms of `absent`: per element with a field that `requires` a parameter, its absent bits.
    absent: Vec<TokenStream>,
    /// Per element: the methods' part of its allowance in the register image.
    allows: Vec<TokenStream>,
    /// Per element: its formula slot, if its read method is a formula.
    formula_hooks: Vec<TokenStream>,
    /// The arms of `formula`: per formula element, its read method's counter.
    formulas: Vec<TokenStream>,
    /// The first-access marks given out to the elements of `unmodeled` registers.
    marks: usize,
    /// Whether a read or write method returns a `Reply`: an access may then answer timed.
    stalls: bool,
}

impl Tables {
    /// Storage index `index` is an alias register ([`super::alias`]): its read is an action the framework
    /// forwards, so the register image serves neither its load nor its store.
    fn alias(&mut self, index: u32) {
        let p = private();
        let i = index as usize;
        self.reads[i] = read_class_of(true);
        self.warns[i] = false;
        self.allows[i] = quote!(#p::image_allowance((true, false, false), true));
    }

    /// Adds element `e` with the methods `methods`.
    fn add(
        &mut self,
        e: &Element<'_>,
        (methods, rules): (&[Method], &Rules),
        regs: &Regs,
    ) -> syn::Result<()> {
        let (read, write) = (
            of_element(methods, e, Way::Read),
            of_element(methods, e, Way::Write),
        );
        let index = Literal::u32_unsuffixed(e.index);
        let absent = regs.absent(e.reg, &quote!(self));
        if let Some(absent) = &absent {
            self.absent.push(quote!(#index => #absent,));
        }
        if e.reg.unmodeled {
            let method = read.iter().chain(&write).next().map(|(m, _)| *m);
            return self.unmodeled(e, method);
        }
        let mutates = read.iter().any(|(m, _)| m.mutates());
        let warns = !mutates && read.iter().any(|(m, _)| m.takes_effects());
        self.reads.push(read_class(&read, mutates));
        self.warns.push(warns);
        self.image(e, &read, &write)?;
        if !read.is_empty() {
            let arm = read_arm(e, &read, regs, (warns, rules.covers(e.index)))?;
            let arms = if mutates {
                &mut self.actions
            } else if warns {
                &mut self.warning_views
            } else {
                &mut self.views
            };
            arms.push(quote!(#index => ::core::option::Option::Some(#arm),));
        }
        self.writes
            .push(write.iter().any(|(_, part)| matches!(part, Part::Reg)));
        self.kept
            .push(write.iter().fold(0, |k, (_, part)| k | mask(*part)));
        if !write.is_empty() {
            let arm = write_arm(e, &write)?;
            self.written.push(quote!(#index => #arm,));
        }
        Ok(())
    }

    /// Adds element `e` of an `unmodeled` register: storage through its field modes, its first read or write
    /// warning `Unmodeled { offset }` through its mark (`Model`'s `__unmodeled`), no view or formula. An error where a
    /// method `method` is on it.
    fn unmodeled(&mut self, e: &Element<'_>, method: Option<&Method>) -> syn::Result<()> {
        if let Some(m) = method {
            return Err(Error::new_spanned(
                &m.item.sig,
                "an `unmodeled` register has no read or write method: the framework serves it as storage",
            ));
        }
        let p = private();
        let (index, slot) = (
            Literal::u32_unsuffixed(e.index),
            Literal::usize_unsuffixed(self.marks),
        );
        self.marks += 1;
        let stride = e.reg.array.as_ref().map_or(0, |(_, stride)| *stride);
        let offset = Literal::u32_unsuffixed(e.reg.offset + e.n * stride);
        let warn = quote! {
            if !self.__unmodeled[#slot] {
                self.__unmodeled[#slot] = true;
                fx.warn(::sim_periph::Warning::Unmodeled { offset: #offset });
            }
        };
        self.reads.push(quote! {
            ::core::option::Option::Some(::sim_periph::regs::ReadClass {
                value: ::sim_periph::regs::ReadValue::Plain,
                mutates: true,
            })
        });
        self.actions
            .push(quote!(#index => { #warn ::core::option::Option::None },));
        self.warns.push(false);
        self.writes.push(false);
        self.kept.push(0);
        self.written
            .push(quote!(#index => { #warn ::core::result::Result::Ok(()) },));
        self.allows
            .push(quote!(#p::image_allowance((true, false, false), true)));
        self.formula_hooks
            .push(quote!(::core::option::Option::None));
        Ok(())
    }

    /// The image allowance and the formula slot of element `e` with the read methods `read` and the write methods
    /// `write`. A formula is the one `&self` read method of a register or of a field, which returns an
    /// `Anchored<Counter>` and takes no `fx`: the register's value is then the counter's in the method's field (all
    /// of the register for a register's method), beside the stored word's other bits. A view that warns gets no view
    /// allowance: each of its reads reaches the slow path, which reports its warnings. An error where the formula's
    /// call can't be built.
    fn image(
        &mut self,
        e: &Element<'_>,
        read: &[(&Method, Part<'_>)],
        write: &[(&Method, Part<'_>)],
    ) -> syn::Result<()> {
        let p = private();
        let formula = match read {
            [(m, part)]
                if !m.mutates()
                    && !m.takes_effects()
                    && matches!(returns(&m.item.sig.output), Returns::Counter) =>
            {
                Some((*m, *part))
            }
            _ => None,
        };
        let shared = !read.iter().any(|(m, _)| m.mutates() || m.takes_effects());
        let (reads, counter, writes) = (!read.is_empty(), formula.is_some(), !write.is_empty());
        self.allows
            .push(quote!(#p::image_allowance((#reads, #shared, #counter), #writes)));
        let Some((m, part)) = formula else {
            self.formula_hooks
                .push(quote!(::core::option::Option::None));
            return Ok(());
        };
        let (index, slot) = (
            Literal::u32_unsuffixed(e.index),
            Literal::usize_unsuffixed(self.formulas.len()),
        );
        // The method's bits a read gives (the descriptor's readable bits, a const): all of them is the whole
        // register, without a place; fewer are its field. A method of the whole word has no other bits (word 0).
        let (bits, lsb) = (
            Literal::u32_unsuffixed(mask(part)),
            Literal::u32_unsuffixed(lsb(part)),
        );
        let desc = super::fields::desc(e.reg);
        let field = quote!({
            const BITS: u32 = (#desc).readable() & #bits;
            if BITS == u32::MAX {
                ::core::option::Option::None
            } else {
                ::core::option::Option::Some((BITS, #lsb))
            }
        });
        let word = if mask(part) == u32::MAX {
            quote!(0)
        } else {
            readable(e)
        };
        self.formula_hooks
            .push(quote!(::core::option::Option::Some((#slot, #field))));
        let call = call(m, e, part)?;
        self.formulas
            .push(quote!(#index => ::core::option::Option::Some((#call, #word)),));
        Ok(())
    }
}

/// The `RegisterMethods` impl of `Model` over the registers `regs` and the read and write methods and access rules of
/// `hooks`, with the model options `options` and the window's size that the register list `list` states; nothing
/// without registers.
pub(super) fn generate(
    regs: &Regs,
    hooks: &Hooks,
    (options, list, aliases): (&super::Options, &super::list::List, &Aliases),
) -> syn::Result<TokenStream> {
    let (methods, rules) = (hooks.methods(), hooks.rules());
    let indices = aliases.indices(regs, methods)?;
    if regs.is_empty() {
        return Ok(TokenStream::new());
    }
    let mut tables = Tables {
        stalls: (methods.iter()).any(|m| matches!(returns(&m.item.sig.output), Returns::Reply)),
        ..Tables::default()
    };
    for e in &elements(regs) {
        tables.add(e, (methods, rules), regs)?;
    }
    for &index in &indices {
        tables.alias(index);
    }
    let alias = aliases.generate(regs, &indices);
    Ok(emit(
        &regs.block_name(),
        (&tables, rules),
        (options, list.window.as_ref(), &alias),
    ))
}

/// The per-index constants of the tables `t`.
fn consts(t: &Tables) -> TokenStream {
    let (reads, writes, kept, stalls) = (&t.reads, &t.writes, &t.kept, t.stalls);
    quote! {
        const STALLS: bool = #stalls;
        const READS: &'static [::core::option::Option<::sim_periph::regs::ReadClass>] = &[#(#reads),*];
        const WRITES: &'static [bool] = &[#(#writes),*];
        const KEPT: &'static [u32] = &[#(#kept),*];
    }
}

/// The views that warn of the tables `t` (model.md "Effects"): `WARNS` and `read_warning_view`; nothing for a model
/// without one, whose defaults say none.
fn warning_items(t: &Tables) -> TokenStream {
    if !t.warns.contains(&true) {
        return TokenStream::new();
    }
    let p = private();
    let (warns, views) = (&t.warns, &t.warning_views);
    quote! {
        const WARNS: &'static [bool] = &[#(#warns),*];

        fn read_warning_view(
            &self,
            req: #p::AccessRequest,
            fx: &mut ::sim_periph::model::Effects<'_>,
            raised: &mut #p::FieldBits<'_>,
            timing: &mut #p::Timing,
        ) -> ::core::option::Option<::sim_periph::Response> {
            // A register read method's warnings stay untagged: every read reports them.
            let _ = (&raised, &timing);
            match req.index() {
                #(#views)*
                _ => ::core::option::Option::None,
            }
        }
    }
}

/// The register image's items of the tables `t` under the model options `options` and the access rules `rules`: the
/// allowances (under a check or a rule, only the view slots apart), the formula slots, and `formula`.
fn image_items(t: &Tables, options: &super::Options, rules: &Rules) -> TokenStream {
    let p = private();
    let allows = (0..)
        .zip(&t.allows)
        .map(|(index, allow)| super::check::allowance(options, rules.covers(index), allow));
    let (hooks, slots) = (&t.formula_hooks, t.formulas.len());
    let formulas = &t.formulas;
    quote! {
        const IMAGE_HOOKS: &'static [u8] = &[#(#allows),*];
        const FORMULA_HOOKS: &'static [::core::option::Option<(usize, ::core::option::Option<(u32, u32)>)>] =
            &[#(#hooks),*];
        const FORMULA_SLOTS: usize = #slots;

        fn formula(
            &self,
            req: #p::AccessRequest,
        ) -> ::core::option::Option<(::sim_periph::time::Anchored<::sim_periph::time::Counter>, u32)> {
            match req.index() {
                #(#formulas)*
                _ => ::core::option::Option::None,
            }
        }
    }
}

/// The constants of the window: its size `bytes`, and the unmapped policy and access check of the model options
/// `options`, where given.
fn window_consts(options: &super::Options, bytes: Option<&syn::LitInt>) -> TokenStream {
    let bytes = bytes.map(|bytes| {
        quote!(const WINDOW: ::core::option::Option<u32> = ::core::option::Option::Some(#bytes);)
    });
    let check = super::check::consts(options);
    quote!(#bytes #check)
}

/// The impl of the tables `t` over the register block `block`, with the access rules `rules`, the model options
/// `options` and the window's size `bytes`.
fn emit(
    block: &TokenStream,
    (t, rules): (&Tables, &Rules),
    (options, bytes, alias): (&super::Options, Option<&syn::LitInt>, &TokenStream),
) -> TokenStream {
    let p = private();
    let window = window_consts(options, bytes);
    let (consts, image, warning) = (consts(t), image_items(t, options, rules), warning_items(t));
    let (absent, methods, rules) = (&t.absent, method_items(t), rules.generate());
    quote! {
        impl #p::RegisterMethods for Model {
            type Regs = #block;
            #window
            #consts
            #image
            #rules
            #warning

            fn regs(&self) -> &#block {
                &self.__regs
            }

            fn regs_mut(&mut self) -> &mut #block {
                &mut self.__regs
            }

            #alias

            fn absent(&self, index: usize) -> u32 {
                match index {
                    #(#absent)*
                    _ => 0,
                }
            }

            #methods
        }
    }
}

/// The read and write methods of the tables `t`: the views, the read actions, and the write methods, each with
/// the access's timing.
fn method_items(t: &Tables) -> TokenStream {
    let p = private();
    let (views, actions, written) = (&t.views, &t.actions, &t.written);
    quote! {
        fn read_view(
            &self,
            req: #p::AccessRequest,
            timing: &mut #p::Timing,
        ) -> ::core::option::Option<::sim_periph::Response> {
            let _ = &timing;
            match req.index() {
                #(#views)*
                _ => ::core::option::Option::None,
            }
        }

        fn read_action(
            &mut self,
            req: #p::AccessRequest,
            fx: &mut ::sim_periph::model::Effects<'_>,
            timing: &mut #p::Timing,
        ) -> ::core::option::Option<::sim_periph::Response> {
            let _ = (&fx, &timing);
            match req.index() {
                #(#actions)*
                _ => ::core::option::Option::None,
            }
        }

        fn write_methods(
            &mut self,
            req: #p::AccessRequest,
            data: u32,
            fx: &mut ::sim_periph::model::Effects<'_>,
            timing: &mut #p::Timing,
        ) -> ::core::result::Result<(), ::sim_periph::BusError> {
            // A write reaches no field the parameters rule out: neither its bits nor its write method.
            let absent = <Self as #p::RegisterMethods>::absent(self, req.index());
            let (lanes, data) = (req.lanes() & !absent, data & !absent);
            let _ = (&data, &lanes, &fx, &timing);
            match req.index() {
                #(#written)*
                _ => ::core::result::Result::Ok(()),
            }
        }
    }
}

/// Every element of every register, in descriptor order.
fn elements(regs: &Regs) -> Vec<Element<'_>> {
    (regs.entries().zip(regs.words()))
        .flat_map(|((reg, first), (_, word))| {
            let count = reg.array.as_ref().map_or(1, |(d, _)| d.count);
            let (request, marker) = (regs.request(reg), regs.marker(reg));
            let write = regs.write_request(reg).0;
            (0..count).map(move |n| Element {
                index: first + n,
                word: word.map(|w| w + n),
                n,
                reg,
                request: request.clone(),
                write: write.clone(),
                marker: marker.clone(),
            })
        })
        .collect()
}

/// The methods of `way` on element `e`, each with the part it serves (a field method on a field array once per
/// field element).
fn of_element<'a>(methods: &'a [Method], e: &Element<'a>, way: Way) -> Vec<(&'a Method, Part<'a>)> {
    let name = lower(&e.reg.name);
    let mut out = Vec::new();
    for m in methods
        .iter()
        .filter(|m| m.way == way && lower(&m.target.reg) == name)
    {
        match &m.target.field {
            None => out.push((m, Part::Reg)),
            Some(field) => {
                for f in e
                    .reg
                    .fields
                    .iter()
                    .filter(|f| lower(&f.name) == lower(field))
                {
                    let count = f.array.as_ref().map_or(1, |d| d.count);
                    out.extend((0..count).map(|n| (m, Part::Field(f, n))));
                }
            }
        }
    }
    out
}

/// The bits a part covers.
fn mask(part: Part<'_>) -> u32 {
    match part {
        Part::Reg => u32::MAX,
        Part::Field(f, n) => f.mask(n),
    }
}

/// The lowest bit of a part: the lowest bit of its mask, which has at least one bit.
fn lsb(part: Part<'_>) -> u32 {
    mask(part).trailing_zeros()
}

/// `READS`' entry of an element with the read methods `read`.
fn read_class(read: &[(&Method, Part<'_>)], mutates: bool) -> TokenStream {
    if read.is_empty() {
        return quote!(::core::option::Option::None);
    }
    read_class_of(mutates)
}

/// The read class of a register served by a method; `mutates`: one takes `&mut self`.
fn read_class_of(mutates: bool) -> TokenStream {
    quote! {
        ::core::option::Option::Some(::sim_periph::regs::ReadClass {
            value: ::sim_periph::regs::ReadValue::Method,
            mutates: #mutates,
        })
    }
}

/// The read value of element `e` from its read methods `read`: the register's method, or the stored word with each
/// field method's value merged in; `warns`: a view that warns, whose field methods that take `fx` tag their warnings
/// with their field's bits (model.md "Effects"), so a sub-word read reports only those of the lanes it reads;
/// `ruled`: an access rule covers the element.
fn read_arm(
    e: &Element<'_>,
    read: &[(&Method, Part<'_>)],
    regs: &Regs,
    (warns, ruled): (bool, bool),
) -> syn::Result<TokenStream> {
    let p = private();
    if let [(m, Part::Reg)] = read {
        // A register's method gives the bits a read gives (the descriptor's readable bits), as its view answers.
        let (answer, desc) = (
            answer(m, &call(m, e, Part::Reg)?)?,
            super::fields::desc(e.reg),
        );
        return Ok(quote!(::core::result::Result::map(#answer, |value| {
            value & const { (#desc).readable() }
        })));
    }
    if let Some((m, _)) = read.iter().find(|(_, part)| matches!(part, Part::Reg)) {
        return Err(Error::new_spanned(
            &m.item.sig,
            "a register with a read method of its own has no field read methods",
        ));
    }
    let base = readable(e);
    let mutates = read.iter().any(|(m, _)| m.mutates());
    let mut merges = Vec::new();
    for (m, part) in read {
        let (mask, lsb) = (
            Literal::u32_unsuffixed(mask(*part)),
            Literal::u32_unsuffixed(lsb(*part)),
        );
        let mut call = call(m, e, *part)?;
        if warns && m.takes_effects() {
            call = quote!({
                let value = #call;
                raised.field(fx, #mask);
                value
            });
        }
        let value = field_bits(m, &call)?;
        let mut merge = quote!(word = #p::merge(word, #mask, #lsb, #value););
        // The read method of a field the parameters rule out isn't called: the field reads 0.
        if let Part::Field(f, n) = part
            && let Some(present) = regs.presence(f, *n, &quote!(self))
        {
            merge = quote!(if #present { #merge });
        }
        // An access rule hides whole fields: the `&mut self` read method of a hidden field isn't called, the field
        // reads 0 (a view runs for its memo, and the framework clears its bits).
        if ruled && mutates {
            merge = quote!(if req.shows(#mask) { #merge });
        }
        merges.push(merge);
    }
    Ok(quote! {
        (|| -> ::sim_periph::Response {
            let mut word = #base;
            #(#merges)*
            ::core::result::Result::Ok(word)
        })()
    })
}

/// The stored word of element `e`, as its methods see it under the written lanes or the field read methods' values:
/// of a register served by read methods, which has no word, its reset value from the register list.
fn stored(e: &Element<'_>) -> TokenStream {
    e.word.map_or_else(
        || {
            let reset = Literal::u32_unsuffixed(e.reg.reset);
            quote!(#reset)
        },
        |word| {
            let word = Literal::u32_unsuffixed(word);
            quote!(::sim_periph::__private::RegisterBlock::word(&self.__regs, #word))
        },
    )
}

/// The stored word of element `e` as a read gives it ([`stored`] in the descriptor's readable bits, a const): the
/// bits beside the field read methods' values in a view's answer and a formula's record, which the register image
/// serves past the bus read's clearing of the others.
fn readable(e: &Element<'_>) -> TokenStream {
    let (word, desc) = (stored(e), super::fields::desc(e.reg));
    quote!((#word & const { (#desc).readable() }))
}

/// The writes of an element with the write methods `write`: the register's method, or each field method whose
/// bits the access's lanes cover.
fn write_arm(e: &Element<'_>, write: &[(&Method, Part<'_>)]) -> syn::Result<TokenStream> {
    let mut calls = Vec::new();
    for (m, part) in write {
        let done = written(m, &call(m, e, *part)?);
        calls.push(match part {
            Part::Reg => done,
            Part::Field(..) => {
                let mask = Literal::u32_unsuffixed(mask(*part));
                quote!(if lanes & #mask != 0 { #done })
            }
        });
    }
    let (p, old) = (private(), stored(e));
    // The methods see the written lanes over the register's stored word: one lane merge for every request and value,
    // only in an arm with methods, so a write of storage alone reads no word.
    Ok(quote!({
        let data = #p::lane_merged(req.lanes(), data, || #old) & !absent;
        #(#calls)*
        ::core::result::Result::Ok(())
    }))
}

/// The call of method `m` for element `e` and the part `part`.
fn call(m: &Method, e: &Element<'_>, part: Part<'_>) -> syn::Result<TokenStream> {
    let name = &m.item.sig.ident;
    let args = m
        .item
        .sig
        .inputs
        .iter()
        .map(|input| match input {
            FnArg::Receiver(_) => Ok(quote!(self)),
            FnArg::Typed(arg) => argument(m, arg, e, part),
        })
        .collect::<syn::Result<Vec<_>>>()?;
    Ok(quote!(<Model as __hooks::Hooks>::#name(#(#args),*)))
}

/// The value method `m` gets for its argument `arg` in the call for element `e` and the part `part`: its request,
/// `fx`, or its target's index. A write method gets no written value: its request brings it.
fn argument(
    m: &Method,
    arg: &syn::PatType,
    e: &Element<'_>,
    part: Part<'_>,
) -> syn::Result<TokenStream> {
    if let Some(request) = register_request(m, &arg.ty, e, part) {
        return request;
    }
    if let Some(field_request) = field_request(m, &arg.ty, e, part) {
        return field_request;
    }
    let ident = match &*arg.pat {
        Pat::Ident(i) => Some(&i.ident),
        _ => None,
    };
    if is_effects(&arg.ty) {
        if !m.mutates() && m.way == Way::Write {
            return Err(Error::new_spanned(
                arg,
                "only a view or a method taking `&mut self` takes `fx`",
            ));
        }
        return Ok(quote!(fx));
    }
    if let Some(index) = index_argument(m, ident, e, part) {
        return Ok(index);
    }
    Err(Error::new_spanned(
        arg,
        match m.way {
            Way::Read => {
                "a read method takes `fx` (an action), its request, and its target's index, nothing else"
            }
            Way::Write => {
                "a write method takes `fx`, its request, and its target's index, nothing else"
            }
        },
    ))
}

/// The register request method `m` gets for its argument of type `ty` in the call for element `e` and the part
/// `part`, if `ty` names one: `<Desc><Reg>Request` for a register's read method, `<Desc><Reg>Write` for its write
/// method. An error where the method is a field's, or the request is of the other way.
fn register_request(
    m: &Method,
    ty: &Type,
    e: &Element<'_>,
    part: Part<'_>,
) -> Option<syn::Result<TokenStream>> {
    let (request, write) = (&e.request, &e.write);
    let taken = [(request, Way::Read), (write, Way::Write)]
        .into_iter()
        .find_map(|(name, way)| names_type(ty, name).then_some(way))?;
    Some(match (m.way, part) {
        (_, Part::Field(..)) => Err(Error::new_spanned(
            ty,
            "a field's read method takes `FieldRead`, its write method `FieldWrite`",
        )),
        (Way::Read, Part::Reg) if taken == Way::Read => Ok(quote!(#request(req))),
        (Way::Write, Part::Reg) if taken == Way::Write => Ok(quote!(#write(req, data))),
        (Way::Read, Part::Reg) => Err(Error::new_spanned(
            ty,
            format!("a read method takes its register's read request `{request}`"),
        )),
        (Way::Write, Part::Reg) => Err(Error::new_spanned(
            ty,
            format!("a write method takes its register's write request `{write}`"),
        )),
    })
}

/// The field request method `m` gets for its argument of type `ty` in the call for element `e` and the part `part`,
/// if `ty` names one: `FieldRead<..>` for a field's read method, `FieldWrite<..>` for a field's write method, of the
/// register's marker type, so a request of another register doesn't compile. An error where the method is a
/// register's, or the request is of the other way.
fn field_request(
    m: &Method,
    ty: &Type,
    e: &Element<'_>,
    part: Part<'_>,
) -> Option<syn::Result<TokenStream>> {
    let p = private();
    let way = [("FieldRead", Way::Read), ("FieldWrite", Way::Write)]
        .into_iter()
        .find_map(|(name, way)| {
            names_type(ty, &Ident::new(name, Span::call_site())).then_some(way)
        })?;
    let marker = &e.marker;
    Some(match (m.way, part) {
        (taken, Part::Reg) => {
            let own = if taken == Way::Read {
                &e.request
            } else {
                &e.write
            };
            Err(Error::new_spanned(
                ty,
                format!("a register's method takes its register's request `{own}`"),
            ))
        }
        (taken, _) if taken != way => Err(Error::new_spanned(
            ty,
            "a field's read method takes `FieldRead`, its write method `FieldWrite`",
        )),
        (Way::Read, Part::Field(..)) => Ok(quote!(#p::field_read::<#marker>(req))),
        (Way::Write, Part::Field(..)) => {
            let (mask, lsb) = (
                Literal::u32_unsuffixed(mask(part)),
                Literal::u32_unsuffixed(lsb(part)),
            );
            Ok(quote!(#p::field_write::<#marker, _>(req, data, (#mask, #lsb))))
        }
    })
}

/// The index method `m` gets for its argument named `ident` in the call for element `e` and the part `part`, if
/// the argument is its target's index: of the array's declared index type, so a parameter of another type doesn't
/// compile, or inferred from the parameter without one.
fn index_argument(
    m: &Method,
    ident: Option<&Ident>,
    e: &Element<'_>,
    part: Part<'_>,
) -> Option<TokenStream> {
    let path = private();
    let names = |index: &Option<syn::Ident>| index.is_some() && index.as_ref() == ident;
    let (element, dim) = match part {
        Part::Field(field, n) if names(&m.target.field_index) => (n, field.array.as_ref()),
        _ if names(&m.target.reg_index) => (e.n, e.reg.array.as_ref().map(|(dim, _)| dim)),
        _ => return None,
    };
    let element = Literal::usize_unsuffixed(element as usize);
    Some(dim.and_then(|dim| dim.index.as_ref()).map_or_else(
        || quote!(#path::ElementIndex::from_element(#element)),
        |ty| quote!(<#ty as #path::ElementIndex>::from_element(#element)),
    ))
}

/// Whether `ty` is a path that ends in `name`.
fn names_type(ty: &Type, name: &Ident) -> bool {
    matches!(ty, Type::Path(p) if p.path.segments.last().is_some_and(|s| s.ident == *name))
}

/// Whether `segment`, the last segment of a type, is `Anchored<Counter>` (the counter with or without a path).
fn of_counter(segment: &syn::PathSegment) -> bool {
    let syn::PathArguments::AngleBracketed(args) = &segment.arguments else {
        return false;
    };
    matches!(args.args.first(), Some(syn::GenericArgument::Type(Type::Path(c)))
        if c.path.segments.last().is_some_and(|s| s.ident == "Counter"))
}

/// Whether `ty` is `&mut Effects` (with or without its lifetime or path).
pub(super) fn is_effects(ty: &Type) -> bool {
    let Type::Reference(r) = ty else { return false };
    matches!(&*r.elem, Type::Path(p) if p.path.segments.last().is_some_and(|s| s.ident == "Effects"))
}

/// The bits of field read method `m` called as `call`: of a plain value as they are, of a timeline its value's at the
/// read instant, else its answer, whose error ends the read. Only a method that can fail ends the read.
fn field_bits(m: &Method, call: &TokenStream) -> syn::Result<TokenStream> {
    let p = private();
    match returns(&m.item.sig.output) {
        Returns::Value => Ok(quote!(#p::FieldValue::bits(#call))),
        Returns::Timeline | Returns::Counter => Ok(quote!(#p::FieldValue::bits(
            ::sim_periph::time::Now::default().value(&#call)
        ))),
        _ => {
            let answer = answer(m, call)?;
            Ok(quote!(#answer?))
        }
    }
}

/// The answer of read method `m` called as `call`.
fn answer(m: &Method, call: &TokenStream) -> syn::Result<TokenStream> {
    let p = private();
    Ok(match returns(&m.item.sig.output) {
        Returns::Result => quote!(#p::answer_result(#call)),
        Returns::Reply => quote!(#p::answer_reply(#call, timing)),
        Returns::Timeline | Returns::Counter => quote!(#p::answer_timeline(&#call)),
        Returns::Value => quote!(#p::answer(#call)),
        Returns::Unit => {
            return Err(Error::new_spanned(
                &m.item.sig,
                "a read method returns the value it reads",
            ));
        }
    })
}

/// The statement of write method `m` called as `call`: its error answer ends the write; a method without one
/// can't fail.
fn written(m: &Method, call: &TokenStream) -> TokenStream {
    let p = private();
    match returns(&m.item.sig.output) {
        Returns::Result => quote!(#p::written_result(#call)?;),
        Returns::Reply => quote!(#p::written_reply(#call, timing)?;),
        _ => quote!(#call;),
    }
}

/// The kinds of return type.
enum Returns {
    Unit,
    Value,
    Result,
    Reply,
    Timeline,
    /// An `Anchored<Counter>`, a timeline the register image can serve as a formula.
    Counter,
}

fn returns(output: &ReturnType) -> Returns {
    let ReturnType::Type(_, ty) = output else {
        return Returns::Unit;
    };
    match &**ty {
        Type::ImplTrait(_) => Returns::Timeline,
        Type::Tuple(t) if t.elems.is_empty() => Returns::Unit,
        Type::Path(path) => match path.path.segments.last() {
            Some(s) if s.ident == "Result" => Returns::Result,
            Some(s) if s.ident == "Reply" => Returns::Reply,
            Some(s) if s.ident == "Anchored" && of_counter(s) => Returns::Counter,
            Some(s) if s.ident == "Anchored" => Returns::Timeline,
            _ => Returns::Value,
        },
        _ => Returns::Value,
    }
}

#[cfg(test)]
#[path = "bus_tests.rs"]
mod tests;
