//! The macros on `proc_macro2` token streams: every error path with its message, and the expansions that succeed
//! (coverage doesn't count trybuild or the macros' runs inside rustc). The IR an expansion builds is checked at run
//! time in `sim`'s tests (`tests/unit/desc.rs`).

#![expect(
    clippy::needless_pass_by_value,
    reason = "the test helpers take the tokens a test quotes for them"
)]

use proc_macro2::TokenStream;
use quote::quote;

use crate::{encoding, instruction, ir, state};

/// The message of the error `expansion` gives.
#[track_caller]
fn error(expansion: syn::Result<TokenStream>) -> String {
    expansion.expect_err("an error").to_string()
}

/// The text of the tokens `expansion` gives.
#[track_caller]
fn expanded(expansion: syn::Result<TokenStream>) -> String {
    expansion.expect("an expansion").to_string()
}

/// `#[ir]` on `item`.
fn expand_ir(item: TokenStream) -> syn::Result<TokenStream> {
    ir::expand(&TokenStream::new(), item)
}

/// The error of `#[ir]` on a helper with the body `body`.
#[track_caller]
fn ir_error(body: TokenStream) -> String {
    error(expand_ir(
        quote!(fn helper(&self, x: Word) -> Word { #body }),
    ))
}

/// `#[instruction(isa = Probe)]` on `item`.
fn expand_instruction(item: TokenStream) -> syn::Result<TokenStream> {
    instruction::expand(quote!(isa = Probe), item)
}

/// The error of an instruction whose operation has the body `body`.
#[track_caller]
fn operation_error(body: TokenStream) -> String {
    error(expand_instruction(quote! {
        impl AddImm {
            #[ir]
            fn operation(&self, isa: &Probe) { #body }
            #[encoding(0b0001110, imm3[3], Rn[3], Rd[3])]
            fn t1(imm3: u32, Rn: u32, Rd: u32) -> Decoded<Self> { Ok(Self { d: Rd, n: Rn, imm32: imm3 }) }
        }
    }))
}

// ---- #[derive(CoreState)] ----

#[test]
fn a_core_state_is_a_struct_with_named_fields() {
    let message = "`CoreState` derives on a struct with named fields";
    assert_eq!(
        error(state::expand(quote!(
            enum S {
                A,
            }
        ))),
        message
    );
    assert_eq!(
        error(state::expand(quote!(
            struct S(Word);
        ))),
        message
    );
    assert_eq!(
        error(state::expand(quote!(
            struct S;
        ))),
        message
    );
}

#[test]
fn a_core_state_has_no_generic_parameters() {
    assert_eq!(
        error(state::expand(quote!(
            struct S<T> {
                x: T,
            }
        ))),
        "a core state has no generic parameters"
    );
}

#[test]
fn an_array_field_is_a_register_file_of_16_entries() {
    let message = "an array field is a register file of 16 entries: `[T; 16]`";
    assert_eq!(
        error(state::expand(quote!(
            struct S {
                r: [Word; 15],
            }
        ))),
        message
    );
    assert_eq!(
        error(state::expand(quote!(
            struct S {
                r: [Word; N],
            }
        ))),
        message
    );
}

#[test]
fn a_core_state_gives_each_field_its_slot_and_counts_them() {
    let out = expanded(state::expand(quote! {
        struct S { mode: Word, r: [Word; 16], n: Bool, it: Bits<8> }
    }));
    for fragment in [
        quote!(
            pub const MODE: ::sim::desc::Slot<Word> = ::sim::desc::Slot::new(0u16);
        ),
        quote!(
            pub const R: ::sim::desc::RegisterFile<Word> = ::sim::desc::RegisterFile::new(1u16);
        ),
        quote!(
            pub const N: ::sim::desc::Slot<Bool> = ::sim::desc::Slot::new(17u16);
        ),
        quote! { pub const IT: ::sim::desc::Slot<Bits<8> > = ::sim::desc::Slot::new(18u16); },
        quote!(
            const SLOTS: usize = 19usize;
        ),
    ] {
        assert!(out.contains(&fragment.to_string()), "{fragment} in {out}");
    }
}

// ---- #[encoding] ----

/// `#[encoding(pattern)]` on `item`.
fn expand_encoding(pattern: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    encoding::expand(pattern, item)
}

#[test]
fn fixed_bits_are_a_binary_literal() {
    let message = "fixed bits are a binary literal `0b...`";
    for pattern in [
        quote!(0x1F, Rd[11]),
        quote!(5, Rd[13]),
        quote!(0b01u8, Rd[14]),
    ] {
        let out = expand_encoding(
            pattern,
            quote!(
                fn t1(Rd: u32) -> Decoded<Self> {
                    todo!()
                }
            ),
        );
        assert_eq!(error(out), message);
    }
}

#[test]
fn a_field_is_a_name_and_its_width() {
    let out = expand_encoding(
        quote!(0b0001110, Rd, imm[6]),
        quote!(
            fn t1(Rd: u32, imm: u32) -> Decoded<Self> {
                todo!()
            }
        ),
    );
    assert_eq!(
        error(out),
        "a field is `name[width]`, fixed bits a binary literal `0b...`"
    );
}

#[test]
fn a_field_is_1_to_32_bits_wide() {
    let out = expand_encoding(
        quote!(0b0001110000000000, Rd[0]),
        quote!(
            fn t1(Rd: u32) -> Decoded<Self> {
                todo!()
            }
        ),
    );
    assert_eq!(error(out), "a field is 1 to 32 bits wide");
}

#[test]
fn a_pattern_has_16_or_32_bits() {
    let out = expand_encoding(
        quote!(0b001110, imm3[3], Rn[3], Rd[3], imm16[16]),
        quote!(
            fn t1(imm3: u32, Rn: u32, Rd: u32, imm16: u32) -> Decoded<Self> {
                todo!()
            }
        ),
    );
    assert_eq!(
        error(out),
        "the pattern of `t1` has 31 bits; an encoding has 16 or 32"
    );
}

#[test]
fn a_field_appears_once_in_a_pattern() {
    let out = expand_encoding(
        quote!(0b0001110000, Rn[3], Rn[3]),
        quote!(
            fn t1(Rn: u32) -> Decoded<Self> {
                todo!()
            }
        ),
    );
    assert_eq!(error(out), "the field `Rn` appears twice in the pattern");
}

#[test]
fn the_parameters_are_the_fields_by_name_and_order() {
    let message = "the parameters are the pattern's fields in order: `imm3, Rn, Rd`";
    for item in [
        quote!(
            fn t1(imm3: u32, Rd: u32, Rn: u32) -> Decoded<Self> {
                todo!()
            }
        ),
        quote!(
            fn t1(imm3: u32, Rn: u32) -> Decoded<Self> {
                todo!()
            }
        ),
        quote!(
            fn t1(imm3: u32, Rn: u32, Rd: u32, x: u32) -> Decoded<Self> {
                todo!()
            }
        ),
        quote!(
            fn t1(imm3: u32, Rm: u32, Rd: u32) -> Decoded<Self> {
                todo!()
            }
        ),
    ] {
        let out = expand_encoding(quote!(0b0001110, imm3[3], Rn[3], Rd[3]), item);
        assert_eq!(error(out), message);
    }
}

#[test]
fn a_field_parameter_is_an_identifier_of_type_u32() {
    let pattern = quote!(0b0001110, imm3[3], Rn[3], Rd[3]);
    let out = expand_encoding(
        pattern.clone(),
        quote!(
            fn t1(imm3: u8, Rn: u32, Rd: u32) -> Decoded<Self> {
                todo!()
            }
        ),
    );
    assert_eq!(error(out), "a field parameter is a `u32`");
    let out = expand_encoding(
        pattern,
        quote!(
            fn t1((imm3, Rn): (u32, u32), Rd: u32) -> Decoded<Self> {
                todo!()
            }
        ),
    );
    assert_eq!(error(out), "a field parameter is an identifier");
}

#[test]
fn an_encoding_takes_no_self() {
    let out = expand_encoding(
        quote!(0b0001110, imm3[3], Rn[3], Rd[3]),
        quote!(
            fn t1(&self, imm3: u32, Rn: u32, Rd: u32) -> Decoded<Self> {
                todo!()
            }
        ),
    );
    assert_eq!(
        error(out),
        "an encoding takes no `self`: its parameters are the pattern's fields"
    );
}

#[test]
fn an_encoding_is_on_a_decode_function() {
    let out = expand_encoding(
        quote!(0b0001110, imm9[9]),
        quote!(
            const T1: u32 = 0;
        ),
    );
    assert_eq!(error(out), "`#[encoding]` is on a decode function");
}

#[test]
fn an_encoding_expects_the_lints_its_field_names_and_count_raise() {
    let out = expanded(expand_encoding(
        quote!(
            0b11110, i[1], 0b0, 0b1000, S[1], Rn[4], 0b0, imm3[3], Rd[4], imm8[8]
        ),
        quote!(
            fn t3(i: u32, S: u32, Rn: u32, imm3: u32, Rd: u32, imm8: u32) -> Decoded<Self> {
                todo!()
            }
        ),
    ));
    assert!(out.contains("clippy :: too_many_arguments"), "{out}");
    assert!(out.contains("non_snake_case"), "{out}");
    let out = expanded(expand_encoding(
        quote!(0b00110, rdn[3], imm8[8]),
        quote!(
            fn t2(rdn: u32, imm8: u32) -> Decoded<Self> {
                todo!()
            }
        ),
    ));
    assert!(!out.contains("expect"), "{out}");
}

// ---- #[instruction] ----

/// An instruction with the operation and the encodings of `items`.
fn add_imm(items: TokenStream) -> TokenStream {
    quote!(impl AddImm { #items })
}

/// A valid operation.
fn operation() -> TokenStream {
    quote! {
        #[ir]
        fn operation(&self, isa: &Probe) {
            isa.state.r[self.d] = isa.state.r[self.n] + self.imm32;
        }
    }
}

/// A valid encoding.
fn t1() -> TokenStream {
    quote! {
        #[encoding(0b0001110, imm3[3], Rn[3], Rd[3])]
        fn t1(imm3: u32, Rn: u32, Rd: u32) -> Decoded<Self> {
            Ok(Self { d: RegNotPc::new(Rd).ok_or(Decode::Unpredictable)?, n: Reg::new(Rn), imm32: Word::from(imm3) })
        }
    }
}

#[test]
fn an_instruction_takes_its_isa() {
    let message = "`#[instruction]` takes the ISA: `#[instruction(isa = I)]`";
    let (op, t1) = (operation(), t1());
    let item = add_imm(quote!(#op #t1));
    for attr in [quote!(), quote!(cost = 1), quote!(isa)] {
        assert_eq!(
            error(instruction::expand(attr, item.clone())),
            message,
            "{item}"
        );
    }
}

#[test]
fn an_instruction_is_on_the_impl_of_its_struct() {
    let message = "`#[instruction]` is on the `impl` of an instruction's struct";
    assert_eq!(
        error(expand_instruction(quote!(
            struct AddImm {
                d: Reg,
            }
        ))),
        message
    );
    let (op, t1) = (operation(), t1());
    assert_eq!(
        error(expand_instruction(
            quote!(impl Instruction for AddImm { #op #t1 })
        )),
        message
    );
}

#[test]
fn an_instruction_has_no_generic_parameters() {
    let (op, t1) = (operation(), t1());
    assert_eq!(
        error(expand_instruction(quote!(impl<T> AddImm<T> { #op #t1 }))),
        "an instruction has no generic parameters"
    );
}

#[test]
fn an_instruction_has_an_ir_operation() {
    let t1 = t1();
    assert_eq!(
        error(expand_instruction(add_imm(quote!(#t1)))),
        "an instruction has an `#[ir] fn operation(&self, isa: &I)`"
    );
    let out = expand_instruction(add_imm(quote! {
        fn operation(&self, isa: &Probe) {}
        #t1
    }));
    assert_eq!(error(out), "the operation is an `#[ir]` function");
}

#[test]
fn the_operation_takes_self_and_the_isa() {
    let message = "the operation is `fn operation(&self, isa: &I)`";
    let t1 = t1();
    for signature in [
        quote!(fn operation(&self)),
        quote!(fn operation(isa: &Probe)),
        quote!(fn operation(&self, isa: &Probe, x: Word)),
        quote!(fn operation(&self, isa: Probe)),
        quote!(fn operation(&self, isa: &Probe) -> Word),
    ] {
        let out = expand_instruction(add_imm(quote! { #[ir] #signature {} #t1 }));
        assert_eq!(error(out), message, "{signature}");
    }
}

#[test]
fn an_instruction_has_an_encoding() {
    let op = operation();
    assert_eq!(
        error(expand_instruction(add_imm(quote!(#op)))),
        "an instruction has at least one `#[encoding]` function"
    );
}

#[test]
fn every_encoding_returns_self() {
    let message = "an encoding returns `Decoded<Self>`";
    let op = operation();
    for output in [quote!(), quote!(-> Decoded<AddReg>), quote!(-> Self)] {
        let out = expand_instruction(add_imm(quote! {
            #op
            #[encoding(0b0001110, imm3[3], Rn[3], Rd[3])]
            fn t1(imm3: u32, Rn: u32, Rd: u32) #output { todo!() }
        }));
        assert_eq!(error(out), message, "{output}");
    }
}

#[test]
fn an_instructions_impl_holds_only_its_operation_and_encodings() {
    let message = "an instruction's `impl` holds its operation and its `#[encoding]` functions";
    let (op, t1) = (operation(), t1());
    for other in [
        quote!(
            const X: u32 = 1;
        ),
        quote!(
            fn helper(x: u32) -> u32 {
                x
            }
        ),
    ] {
        let out = expand_instruction(add_imm(quote!(#op #t1 #other)));
        assert_eq!(error(out), message, "{other}");
    }
}

#[test]
fn an_operation_reads_at_most_eight_fields() {
    let t1 = t1();
    let out = expand_instruction(add_imm(quote! {
        #[ir]
        fn operation(&self, isa: &Probe) {
            isa.state.r[self.a] = self.b + self.c + self.d + self.e + self.f + self.g + self.h + self.i;
        }
        #t1
    }));
    assert_eq!(
        error(out),
        "an operation reads at most 8 fields: a record holds 8 words"
    );
}

#[test]
fn an_instruction_implements_instruction_with_its_entry() {
    let (op, t1) = (operation(), t1());
    let out = expanded(expand_instruction(quote! {
        /// ADD (immediate) [DDI0553 rB.z §C2.4.5 p.537]
        impl AddImm { #op #t1 }
    }));
    for fragment in [
        quote!(impl ::sim::desc::Instruction for AddImm),
        quote!(
            type Isa = Probe;
        ),
        quote!(const OPERATION: ::sim::desc::Ir<Probe, AddImm, ()>),
        quote!(const ENTRY: ::sim::desc::InstructionEntry<Probe>),
        quote!(::sim::desc::__private::Pattern::new(
            65024u32, 7168u32, 16u8
        )),
        quote!("ADD (immediate)"),
        quote!("T1"),
    ] {
        assert!(out.contains(&fragment.to_string()), "{fragment} in {out}");
    }
}

#[test]
fn the_operation_reads_its_fields_as_arguments_in_order_of_first_use() {
    let t1 = t1();
    let out = expanded(expand_instruction(add_imm(quote! {
        #[ir]
        fn operation(&self, isa: &Probe) {
            isa.state.r[self.d] = isa.state.r[self.n] + self.imm32 + self.imm32;
        }
        #t1
    })));
    for fragment in [
        quote!(::sim::desc::__private::ops::arg(__b, 0u8, |s: &AddImm| &s.d)),
        quote!(::sim::desc::__private::ops::arg(__b, 1u8, |s: &AddImm| &s.n)),
        quote!(::sim::desc::__private::ops::arg(__b, 2u8, |s: &AddImm| &s.imm32)),
        quote!([
            ::sim::desc::IrType::to_word(*((|s: &AddImm| &s.d) as fn(&AddImm) -> &_)(&x)),
            ::sim::desc::IrType::to_word(*((|s: &AddImm| &s.n) as fn(&AddImm) -> &_)(&x)),
            ::sim::desc::IrType::to_word(*((|s: &AddImm| &s.imm32) as fn(&AddImm) -> &_)(&x)),
            0,
            0,
            0,
            0,
            0
        ]),
    ] {
        assert!(out.contains(&fragment.to_string()), "{fragment} in {out}");
    }
}

#[test]
fn an_encodings_wrapper_extracts_its_fields_and_gives_the_length() {
    let op = operation();
    let out = expanded(expand_instruction(add_imm(quote! {
        #op
        #[encoding(0b11110, i[1], 0b0, 0b1000, S[1], Rn[4], 0b0, imm3[3], Rd[4], imm8[8])]
        fn t3(i: u32, S: u32, Rn: u32, imm3: u32, Rd: u32, imm8: u32) -> Decoded<Self> { todo!() }
    })));
    for fragment in [
        quote!(::sim::desc::__private::Pattern::new(
            4225794048u32,
            4043309056u32,
            32u8
        )),
        quote!((insn >> 26u32) & 1u32),
        quote!((insn >> 8u32) & 15u32),
        quote!(insn & 255u32),
        quote!(4u32),
    ] {
        assert!(out.contains(&fragment.to_string()), "{fragment} in {out}");
    }
}

#[test]
fn an_instruction_reports_its_encodings_errors_once() {
    let op = operation();
    let out = expand_instruction(add_imm(quote! {
        #op
        #[encoding(0b001110, imm3[3], Rn[3], Rd[3])]
        fn t1(imm3: u32, Rn: u32, Rd: u32) -> Decoded<Self> { todo!() }
    }));
    let out = expanded(out);
    assert!(!out.contains("Pattern :: new"), "{out}");
    assert!(out.contains("encoding"), "{out}");
}

#[test]
fn an_instruction_without_a_title_is_named_after_its_struct() {
    let (op, t1) = (operation(), t1());
    let out = expanded(expand_instruction(quote!(impl AddImm { #op #t1 })));
    assert!(out.contains(&quote!("AddImm").to_string()), "{out}");
}

// ---- #[ir] ----

#[test]
fn ir_takes_no_arguments() {
    let out = ir::expand(
        &quote!(root),
        quote!(
            fn helper(&self) {}
        ),
    );
    assert_eq!(error(out), "`#[ir]` takes no arguments");
}

#[test]
fn ir_is_on_a_function_or_a_method() {
    assert_eq!(
        error(expand_ir(quote!(
            const X: u32 = 1;
        ))),
        "`#[ir]` is on a function or a method"
    );
}

#[test]
fn an_ir_function_has_no_generic_parameters() {
    assert_eq!(
        error(expand_ir(quote!(
            fn helper<T>(&self, x: T) -> T {
                x
            }
        ))),
        "an IR function has no generic parameters"
    );
}

#[test]
fn an_ir_method_takes_self_by_reference() {
    let message = "an IR method takes `&self`";
    for receiver in [quote!(&mut self), quote!(self), quote!(mut self)] {
        let out = expand_ir(quote!(fn helper(#receiver, x: Word) -> Word { x }));
        assert_eq!(error(out), message, "{receiver}");
    }
}

#[test]
fn an_ir_parameter_is_an_identifier_with_a_value_type() {
    assert_eq!(
        error(expand_ir(quote!(
            fn helper(&self, (x, y): (Word, Word)) -> Word {
                x
            }
        ))),
        "a parameter is an identifier"
    );
    assert_eq!(
        error(expand_ir(quote!(
            fn helper(&self, x: &Word) -> Word {
                x
            }
        ))),
        "a parameter is a value of the IR, not a reference"
    );
}

#[test]
fn a_root_is_a_method_without_a_value_that_takes_ir_arguments_and_values() {
    assert_eq!(
        error(expand_ir(quote!(
            fn reset() {}
        ))),
        "a root is a method of the ISA: `fn reset(&self)`"
    );
    let out = expanded(expand_ir(quote!(
        fn step(&self, operation: Ir<Self, (), ()>, length: Word) {
            operation();
            self.state.n = length == 2;
        }
    )));
    for fragment in [
        quote!(const STEP: ::sim::desc::Ir<Self, (Ir<Self, (), ()>, Word,), ()>),
        quote!(let length = ::sim::desc::__private::ops::input(__b, 0u8);),
        quote!(::sim::desc::__private::ops::call(__b, 0u8);),
    ] {
        assert!(out.contains(&fragment.to_string()), "{fragment} in {out}");
    }
    assert_eq!(
        error(expand_ir(quote!(
            fn reset(&self) {
                self.state.n
            }
        ))),
        "a root has no value; end it with `;`"
    );
    assert_eq!(
        error(expand_ir(quote!(
            fn reset(&self) -> Word {
                0
            }
        ))),
        "a root has no value"
    );
}

#[test]
fn a_function_with_a_value_ends_with_it() {
    assert_eq!(
        error(expand_ir(quote!(
            fn helper(&self, x: Word) -> Word {
                let y = x;
            }
        ))),
        "the function ends with its value"
    );
}

#[test]
fn match_is_not_supported() {
    assert_eq!(
        ir_error(quote!(match x {
            _ => x,
        })),
        "`match` isn't supported in IR; write an `if`/`else` chain"
    );
}

#[test]
fn only_for_over_a_literal_range_is_supported() {
    let message = "only `for` over a literal range is supported in IR (it is unrolled)";
    assert_eq!(ir_error(quote!(while x == 0 {} x)), message);
    assert_eq!(ir_error(quote!(loop {} x)), message);
    assert_eq!(
        ir_error(quote!(for i in xs {} x)),
        "a `for` runs over a literal range `a..b` (it is unrolled)"
    );
    assert_eq!(
        ir_error(quote!(for i in 0..n {} x)),
        "a `for` bound is an integer literal"
    );
    assert_eq!(
        ir_error(quote!(for i in ..4 {} x)),
        "a `for` bound is an integer literal"
    );
    assert_eq!(
        ir_error(quote!(for (i, j) in 0..4 {} x)),
        "a `for` binds one identifier"
    );
    assert_eq!(
        ir_error(quote!(for i in 0..4 { i } x)),
        "a `for` body has no value"
    );
}

#[test]
fn an_unknown_name_is_an_error() {
    assert_eq!(ir_error(quote!(reslt)), "unknown name `reslt` in IR");
}

#[test]
fn only_let_mut_variables_and_the_state_are_assigned() {
    assert_eq!(
        ir_error(quote!(let y = x; y = x; y)),
        "`y` isn't a `let mut` variable"
    );
    assert_eq!(
        ir_error(quote!(x.y = x; x)),
        "an assignment is to a `let mut` variable or to the state"
    );
    assert_eq!(
        ir_error(quote!(let mut y = x; y += x; y)),
        "compound assignment isn't supported in IR; write `x = x + y`"
    );
}

#[test]
fn an_if_with_a_value_needs_an_else() {
    assert_eq!(
        ir_error(quote!(let y = if x == 0 { x }; y)),
        "an `if` with a value needs an `else`"
    );
    assert_eq!(
        ir_error(quote!(if x == 0 { x } x)),
        "an `if` statement's branch has no value; end it with `;`"
    );
    assert_eq!(
        ir_error(quote!(let y = if x == 0 { x } else { let z = x; }; y)),
        "a branch of an `if` with a value ends with its value"
    );
    assert_eq!(
        ir_error(quote!(if let Some(y) = x { y } else { x })),
        "`if let` isn't supported in IR"
    );
}

#[test]
fn unsupported_expressions_are_errors() {
    for (body, message) in [
        (
            quote!(return x),
            "`return` isn't supported in IR; end the function with its value",
        ),
        (quote!(let f = |y| y; x), "closures aren't supported in IR"),
        (
            quote!(x as Word),
            "`as` isn't supported in IR; use `word(x)` or `bits::<N>(x)`",
        ),
        (quote!(*x), "`*` isn't supported in IR"),
        (quote!(x % 2), "the operator `%` isn't supported in IR"),
        (quote!(x / 2), "the operator `/` isn't supported in IR"),
        (
            quote!(let t = (x, x); x),
            "a tuple is only a function's or a branch's value",
        ),
        (
            quote!(x[1]),
            "indexing reads a register file: `isa.state.r[n]`",
        ),
        (
            quote!(let s = "text"; x),
            "only integer and bool literals are supported in IR",
        ),
        (quote!(println!("x"); x), "macros aren't supported in IR"),
        (quote! { fn inner() {} x }, "items aren't supported in IR"),
        (quote!(x..x), "this expression isn't supported in IR"),
    ] {
        assert_eq!(ir_error(body.clone()), message, "{body}");
    }
}

#[test]
fn a_let_binds_names_to_a_value() {
    assert_eq!(ir_error(quote!(let y; x)), "a `let` needs a value");
    assert_eq!(
        ir_error(quote!(let Some(y) = x else { x }; y)),
        "`let ... else` isn't supported in IR"
    );
    assert_eq!(
        ir_error(quote!(let Pair { a, b } = x; a)),
        "a `let` binds an identifier or a tuple of identifiers"
    );
    assert_eq!(
        ir_error(quote!(let (mut a, b) = self.pair(x); a)),
        "`mut` inside a tuple pattern isn't supported"
    );
}

#[test]
fn fields_are_instruction_fields_or_the_state() {
    let message = "a field is an instruction's `self.<field>` or the state's `isa.state.<field>`";
    assert_eq!(ir_error(quote!(x.low)), message);
    assert_eq!(ir_error(quote!(self.mode)), message);
    assert_eq!(ir_error(quote!(self.state.0)), message);
}

#[test]
fn an_operation_reaches_the_state_through_isa() {
    let message = "a field is an instruction's `self.<field>` or the state's `isa.state.<field>`";
    assert_eq!(operation_error(quote!(isa.mode = true;)), message);
    assert_eq!(operation_error(quote!(isa.state.n = self.d.low;)), message);
    assert_eq!(
        operation_error(quote!(isa.state.n = other.state.n;)),
        "unknown name `other` in IR"
    );
}

#[test]
fn a_method_call_is_a_helper_of_the_isa() {
    assert_eq!(
        ir_error(quote!(x.count_ones())),
        "a method call is a helper of the ISA: `isa.f(..)` or `self.f(..)`"
    );
}

#[test]
fn calls_name_their_function() {
    assert_eq!(
        ir_error(quote!((self.f)(x))),
        "only named functions can be called in IR"
    );
    let out = expand_ir(quote! {
        fn step(&self, operation: Ir<Probe, (), ()>) { operation(1); }
    });
    assert_eq!(error(out), "an IR argument is called without arguments");
}

#[test]
fn an_operations_field_typo_is_reported_by_rust_at_the_closure() {
    let t1 = t1();
    let out = expanded(expand_instruction(add_imm(quote! {
        #[ir]
        fn operation(&self, isa: &Probe) { isa.state.r[self.d] = self.immm32; }
        #t1
    })));
    assert!(
        out.contains(&quote!(|s: &AddImm| &s.immm32).to_string()),
        "{out}"
    );
}

#[test]
fn an_operation_outside_its_instruction_uses_no_self_fields() {
    assert_eq!(
        error(expand_ir(quote!(
            fn helper(x: Word) -> Word {
                self.state.n
            }
        ))),
        "a free IR function has no `self`"
    );
}

#[test]
fn a_helper_becomes_a_const_fn_on_the_builder() {
    let out = expand_ir(quote!(
        fn add_one(&self, x: Word) -> Word {
            x + 1
        }
    ));
    let expected = quote! {
        const fn add_one(__b: &mut ::sim::desc::__private::Builder, x: ::sim::desc::__private::V<Word>) -> ::sim::desc::__private::V<Word> {
            let __t1 = ::sim::desc::__private::ops::lit(__b, 1u32);
            let __t2 = ::sim::desc::__private::ops::add(__b, x, __t1);
            __t2
        }
    };
    assert_eq!(expanded(out), expected.to_string());
}

#[test]
fn a_root_becomes_a_constant_of_its_name() {
    let out = expanded(expand_ir(quote! {
        fn step(&self, operation: Ir<Self, (), ()>) {
            if self.state.n { operation(); }
        }
    }));
    for fragment in [
        quote!(const STEP: ::sim::desc::Ir<Self, (Ir<Self, (), ()>,), ()>),
        quote!(::sim::desc::__private::ops::call(__b, 0u8)),
        quote!(::sim::desc::__private::ops::get(
            __b,
            <<Self as ::sim::desc::Isa>::State>::N
        )),
    ] {
        assert!(out.contains(&fragment.to_string()), "{fragment} in {out}");
    }
    let out = expanded(expand_ir(quote!(
        fn reset(&self) {
            self.state.n = false;
        }
    )));
    assert!(
        out.contains(&quote!(const RESET: ::sim::desc::Ir<Self, (), ()>).to_string()),
        "{out}"
    );
}

/// Every construct the language supports, each once: the expansion succeeds.
#[test]
fn every_supported_construct_expands() {
    let bodies = [
        quote!(let y = x + 1; y),
        quote!(let (a, b) = self.pair(x); a ^ b),
        quote!(let mut y = x; y = y << 1; y),
        quote!(if x == 0 { self.state.n = true; } x),
        quote!(if x == 0 { self.state.n = true; } else if x == 1 { self.state.n = false; } else { self.state.z = true; } x),
        quote!(let y = if x == 0 { 1 } else { 2 }; y),
        quote!(let y = if x == 0 { let z = x + 1; z } else if x == 1 { x } else { self.f(x) }; y),
        quote!(let (a, b) = if x == 0 { (x, true) } else { self.pair(x) }; if b { a } else { x }),
        quote!(let mut y = x; for i in 0..4 { y = y + i; } for j in 0..=1 { y = y - j; } y),
        quote!(!x & (x | 3) ^ (x >> 2) - -x * 2),
        quote!(let c = x < 1 || x <= 2 && x > 3 || x >= 4 || x != 5; word(c)),
        quote!(asr(x, 31) + word(bits::<4>(x)) + mul_high_unsigned(x, x) + mul_high_signed(x, x)),
        quote!(div_unsigned(x, 3) + div_signed(x, 3) + word(less_signed(x, 0))),
        quote!(let mut y = x; for i in 0..15 { self.state.r[i] = y; y = self.state.r[i]; } y),
        quote!(let v = load(x, Width::W32, Align::Natural); store(x, v, Width::W8, Align::Any); v),
        quote!(if x == 0 { raise(Exception::UndefInstr); } else { unpredictable(); } x),
        quote!(self.state.r[3] = x; self.state.mode = self.state.r[15]; x),
        quote!(self.state.shift = SRType::Lsl; if self.state.shift == SRType::Asr { x } else { true_value(x) }),
        quote!({
            let y = x;
            y
        }),
        quote!((x)),
        quote!(free_helper(x)),
        quote!(self.state.n = true && !false; x),
    ];
    for body in bodies {
        expanded(expand_ir(
            quote!(fn helper(&self, x: Word) -> Word { #body }),
        ));
    }
    expanded(expand_ir(quote!(
        fn effect(&self) {
            self.state.n = true
        }
    )));
    expanded(expand_ir(quote!(
        fn pair(&self, x: Word) -> (Word, Bool) {
            (x, x == 0)
        }
    )));
    expanded(expand_ir(quote!(
        fn pair(&self, x: Word) -> (Word, Bool) {
            self.pair2(x)
        }
    )));
    expanded(expand_ir(quote!(
        pub(crate) fn free(x: Word) -> Word {
            x
        }
    )));
}

#[test]
fn an_operation_reaches_the_isa_through_its_parameter() {
    let t1 = t1();
    let out = expanded(expand_instruction(add_imm(quote! {
        #[ir]
        fn operation(&self, isa: &Probe) {
            let (result, carry) = isa.add_with_carry(isa.state.r[self.n], self.imm32, false);
            isa.state.r[self.d] = result;
            isa.state.c = carry;
        }
        #t1
    })));
    for fragment in [
        quote!(<Probe>::add_with_carry),
        quote!(::sim::desc::__private::ops::set),
        quote!(<<Probe as ::sim::desc::Isa>::State>::C),
        quote!(::sim::desc::__private::ops::set_register),
        quote!(<<Probe as ::sim::desc::Isa>::State>::R),
        quote!(::sim::desc::__private::ops::get_register),
    ] {
        assert!(out.contains(&fragment.to_string()), "{fragment} in {out}");
    }
}

#[test]
fn a_literal_15_is_no_register_a_state_write_takes() {
    let message = "register 15 is the pc: a state write takes a `RegNotPc`, 0 to 14";
    assert_eq!(
        operation_error(quote! { isa.state.r[15] = isa.state.n; }),
        message
    );
    assert_eq!(
        ir_error(quote!(for i in 0..16 { self.state.r[i] = x; } x)),
        message
    );
    expanded(expand_ir(quote!(
        fn helper(&self, x: Word) -> Word {
            self.state.r[14] = self.state.r[15];
            x
        }
    )));
}

#[test]
fn statements_blocks_types_and_parentheses_expand() {
    for body in [
        quote! { { self.state.n = true; } x },
        quote! { x + 1; x },
        quote! { let y: Word = x; y },
        quote! { let y = if x == 0 { (x) } else { 1 }; y },
    ] {
        expanded(expand_ir(
            quote!(fn helper(&self, x: Word) -> Word { #body }),
        ));
    }
}

#[test]
fn the_isa_writes_r15_through_its_slot() {
    let out = expanded(expand_ir(quote! {
        fn reset(&self) { self.state.r[15] = 0; }
    }));
    let fragment = quote!(::sim::desc::__private::ops::set(
        __b,
        <<Self as ::sim::desc::Isa>::State>::R.slot(::sim::desc::Reg::new(15)),
        __t1
    ));
    assert!(out.contains(&fragment.to_string()), "{fragment} in {out}");
    assert_eq!(
        ir_error(quote!(self.state.r[15] = reslt; x)),
        "unknown name `reslt` in IR"
    );
}

#[test]
fn more_places_that_are_not_the_state_are_errors() {
    assert_eq!(
        ir_error(quote! { self.state.n.x = x; x }),
        "an assignment is to a `let mut` variable or to the state"
    );
    assert_eq!(
        ir_error(quote! { let y = { let z = x; }; y }),
        "a block value ends with its value"
    );
    let message = "a field is an instruction's `self.<field>` or the state's `isa.state.<field>`";
    assert_eq!(ir_error(quote! { (self).state.n }), message);
    assert_eq!(ir_error(quote! { self.0.x }), message);
    assert_eq!(
        ir_error(quote! { if x == 0 && let Some(y) = x { y } else { x } }),
        "`if let` isn't supported in IR"
    );
}

#[test]
fn an_instruction_without_a_doc_title_or_a_pattern_list() {
    let (op, t1) = (operation(), t1());
    let out = expanded(expand_instruction(quote! {
        #[doc(hidden)]
        #[doc = concat!("AddImm")]
        impl AddImm { #op #t1 }
    }));
    assert!(out.contains(&quote!("AddImm").to_string()), "{out}");
    let out = expanded(expand_instruction(add_imm(quote! {
        #op
        #[encoding]
        fn t1(imm3: u32) -> Decoded<Self> { todo!() }
    })));
    assert!(!out.contains("Pattern :: new"), "{out}");
    let out = expand_instruction(add_imm(quote! {
        #op
        #[encoding(0b0001110, imm3[3], Rn[3], Rd[3])]
        fn t1(imm3: u32, Rn: u32, Rd: u32) -> [Self; 1] { todo!() }
    }));
    assert_eq!(error(out), "an encoding returns `Decoded<Self>`");
}

/// The syntax `syn` never parses from source but a macro may build: a group, and an `else` that is no block.
#[test]
fn built_syntax_is_translated_or_rejected() {
    use crate::translate::{Context, Tx};
    let mut tx = Tx::new(Context::Isa);
    let x: syn::Ident = syn::parse_quote!(x);
    tx.value(&x);
    let group = syn::Expr::Group(syn::ExprGroup {
        attrs: Vec::new(),
        group_token: syn::token::Group::default(),
        expr: Box::new(syn::parse_quote!(x)),
    });
    assert_eq!(
        tx.expr(&group).map(|t| t.to_string()).ok(),
        Some("x".to_owned())
    );
    let mut e: syn::ExprIf = syn::parse_quote!(if x == 0 { load(x, W, A) } else { x });
    let (_, other) = e.else_branch.as_mut().expect("an else");
    **other = syn::parse_quote!(x);
    let message = tx.expr(&syn::Expr::If(e)).err().map(|e| e.to_string());
    assert_eq!(message.as_deref(), Some("an `else` is a block or an `if`"));
}

/// An error inside each construct reaches the expansion: every place a construct translates a part.
#[test]
fn an_error_inside_a_construct_is_its_error() {
    for body in [
        quote! { if x == 0 { match x { _ => x } } x },
        quote! { if x == 0 { y = x } x },
        quote! { let (a, b) = if x == 0 { (x, x) }; a },
        quote! { { match x { _ => x }; } x },
        quote! { self.state.0 = x; x },
        quote! { x[1] = x; x },
        quote! { let mut y = x; y = reslt; y },
        quote! { self.state.n = reslt; x },
        quote! { self.state.r[99999999999] = x; x },
        quote! { if reslt {} x },
        quote! { if x == 0 {} else { reslt; } x },
        quote! { let y = if x == 0 { reslt } else { 1 }; y },
        quote! { let y = if x == 0 { 1 } else { reslt }; y },
        quote! { let (a, b) = if reslt { (x, x) } else { (x, x) }; a },
        quote! { let (a, b) = if x == 0 { (reslt, x) } else { (x, x) }; a },
        quote! { let (a, b) = if x == 0 { println!("x"); (x, x) } else { (x, x) }; a },
        quote! { let (a, b) = if x == 0 { reslt } else { (x, x) }; a },
        quote! { let y = { println!("x"); x }; y },
        quote! { let y = { reslt }; y },
        quote! { x + 99999999999 },
        quote! { self.state.r[reslt] },
        quote! { reslt + x },
        quote! { !reslt },
        quote! { -reslt },
        quote! { free_helper(reslt) },
        quote! { asr(reslt, 1) },
        quote! { self.f(reslt) },
        quote! { let (a, Pair { b }) = self.pair(x); a },
        quote! { self.state.r[1] = reslt; x },
    ] {
        let out = expand_ir(quote!(fn helper(&self, x: Word) -> Word { #body }));
        assert!(out.is_err(), "{body}");
    }
    let message = "this expression isn't supported in IR";
    assert_eq!(
        error(expand_ir(quote!(
            fn helper(&self) {
                x..x
            }
        ))),
        message
    );
    let out = expand_ir(quote!(
        fn step(&self, (a, b): (Word, Word)) {}
    ));
    assert_eq!(error(out), "a parameter is an identifier");
}

#[test]
fn tokens_that_are_no_item_are_errors() {
    for out in [
        expand_ir(quote!(fn)),
        expand_instruction(quote!(impl)),
        state::expand(quote!(fn)),
        expand_encoding(quote!(0b0), quote!(fn)),
    ] {
        assert!(out.is_err());
    }
    let isa = instruction::expand(quote!(isa = +), add_imm(quote!()));
    assert_eq!(
        error(isa),
        "`#[instruction]` takes the ISA: `#[instruction(isa = I)]`"
    );
}

#[test]
fn a_pattern_parses_its_parts() {
    let item = quote!(
        fn t1(Rd: u32) -> Decoded<Self> {
            todo!()
        }
    );
    for pattern in [
        quote!(0b0000000000000, Rd[x]),
        quote!(0b0000000000000, Rd[99999999999]),
        quote!(0b000000000000, +),
        quote!(0b0000000000000 Rd[3]),
    ] {
        assert!(
            expand_encoding(pattern.clone(), item.clone()).is_err(),
            "{pattern}"
        );
    }
}

#[test]
fn the_operation_takes_self_by_reference_and_an_encodings_parameters_are_its_fields() {
    let t1 = t1();
    for receiver in [quote!(self), quote!(&mut self)] {
        let out = expand_instruction(add_imm(quote! {
            #[ir]
            fn operation(#receiver, isa: &Probe) {}
            #t1
        }));
        assert_eq!(
            error(out),
            "the operation is `fn operation(&self, isa: &I)`"
        );
    }
    let op = operation();
    let out = expanded(expand_instruction(add_imm(quote! {
        #op
        #[encoding(0b0001110, imm3[3], Rn[3], Rd[3])]
        fn t1(imm3: u32, Rd: u32, Rn: u32) -> Decoded<Self> { todo!() }
    })));
    assert!(!out.contains("Pattern :: new"), "{out}");
    let out = expand_instruction(add_imm(quote! {
        #op
        #[encoding(0b0001110, imm3[3], Rn[3], Rd[3])]
        fn t1(imm3: u32, Rn: u32, Rd: u32) -> Decoded<Self, Other> { todo!() }
    }));
    assert_eq!(error(out), "an encoding returns `Decoded<Self>`");
}

#[test]
fn wildcards_references_and_plain_negations() {
    expanded(expand_ir(
        quote! { fn helper(&self, x: Word) -> Word { let (a, _) = self.pair(x); a } },
    ));
    expanded(expand_ir(
        quote! { fn helper(&self, x: Bool) -> Bool { if x { !x } else { x } } },
    ));
    for body in [
        quote! { let (a, b) = if x == 0 { (x, x, x) } else { (x, x) }; a },
        quote! { let y = if x == 0 { load(x, W, A) } else { reslt }; y },
        quote! { let ref y = x; y },
    ] {
        assert!(
            expand_ir(quote!(fn helper(&self, x: Word) -> Word { #body })).is_err(),
            "{body}"
        );
    }
}

#[test]
fn values_of_a_tail_propagate_errors_and_a_parenthesized_branch_is_plain() {
    use crate::translate::{Context, Tx};
    let mut tx = Tx::new(Context::Isa);
    let x: syn::Ident = syn::parse_quote!(x);
    tx.value(&x);
    let unknown: syn::Expr = syn::parse_quote!(reslt);
    assert!(tx.values(&unknown, 1).is_err());
    assert!(tx.values(&unknown, 2).is_err());
    let select: syn::Expr = syn::parse_quote!(if x == 0 { (x) } else { 1 });
    let out = tx.expr(&select).map(|t| t.to_string()).unwrap_or_default();
    assert!(out.starts_with("__t"), "{out}");
    let body = tx.finish();
    assert!(quote!(#(#body)*).to_string().contains("select"));
}

#[test]
fn a_tuple_tail_of_an_if_and_a_plain_binary_branch_expand() {
    expanded(expand_ir(quote! {
        fn pair(&self, x: Word) -> (Word, Bool) { if x == 0 { (x, true) } else { (x, false) } }
    }));
    expanded(expand_ir(quote! {
        fn helper(&self, x: Word) -> Word { if x == 0 { x + 1 } else { -x } }
    }));
}
