//! The macros on `proc_macro2` token streams: every error path with its message, and the expansions that succeed
//! (coverage doesn't count trybuild or the macros' runs inside rustc). The decode tables an expansion feeds are
//! checked at run time in `sim`'s tests (`tests/unit/desc.rs`).

#![expect(
    clippy::needless_pass_by_value,
    reason = "the test helpers take the tokens a test quotes for them"
)]

use proc_macro2::TokenStream;
use quote::quote;

use crate::{encoding, instruction};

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

/// `#[instruction(isa = Probe)]` on `item`.
fn expand_instruction(item: TokenStream) -> syn::Result<TokenStream> {
    instruction::expand(quote!(isa = Probe), item)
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
        quote!(0x1F, Rd: Reg[11]),
        quote!(5, Rd: Reg[13]),
        quote!(0b01u8, Rd: Reg[14]),
    ] {
        let out = expand_encoding(
            pattern,
            quote!(
                fn t1(Rd: Reg) -> Decoded<Self> {
                    todo!()
                }
            ),
        );
        assert_eq!(error(out), message);
    }
}

#[test]
fn a_field_is_a_name_its_type_and_its_width() {
    let out = expand_encoding(
        quote!(0b0001110, Rd, imm: Imm[6]),
        quote!(
            fn t1(Rd: Reg, imm: Imm) -> Decoded<Self> {
                todo!()
            }
        ),
    );
    assert_eq!(
        error(out),
        "a field is `name: Type[width]`, a later part of it `name[width]`, fixed bits a binary literal `0b...`"
    );
}

#[test]
fn a_field_is_1_to_32_bits_wide() {
    let out = expand_encoding(
        quote!(0b0001110000000000, Rd: Reg[0]),
        quote!(
            fn t1(Rd: Reg) -> Decoded<Self> {
                todo!()
            }
        ),
    );
    assert_eq!(error(out), "a field is 1 to 32 bits wide");
}

#[test]
fn a_pattern_has_16_or_32_bits() {
    let out = expand_encoding(
        quote!(0b001110, imm3: Imm[3], Rn: Reg[3], Rd: Reg[3], imm16: Imm[16]),
        quote!(
            fn t1(imm3: Imm, Rn: Reg, Rd: Reg, imm16: Imm) -> Decoded<Self> {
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
fn the_first_part_of_a_field_has_its_type() {
    let out = expand_encoding(
        quote!(0b0001110000, Rn[3], Rd: Reg[3]),
        quote!(
            fn t1(Rn: Reg, Rd: Reg) -> Decoded<Self> {
                todo!()
            }
        ),
    );
    assert_eq!(
        error(out),
        "the first part of the field `Rn` has its type: `Rn: Type[width]`"
    );
}

#[test]
fn a_later_part_of_a_field_has_no_type() {
    let out = expand_encoding(
        quote!(0b0001110000, Rn: Reg[3], Rn: Reg[3]),
        quote!(
            fn t1(Rn: Reg) -> Decoded<Self> {
                todo!()
            }
        ),
    );
    assert_eq!(
        error(out),
        "a later part of the field `Rn` has no type: `Rn[width]`"
    );
}

#[test]
fn the_parameters_are_the_fields_by_name_and_order() {
    let message = "the parameters are the pattern's fields in order: `imm3, Rn, Rd`";
    for item in [
        quote!(
            fn t1(imm3: Imm, Rd: Reg, Rn: Reg) -> Decoded<Self> {
                todo!()
            }
        ),
        quote!(
            fn t1(imm3: Imm, Rn: Reg) -> Decoded<Self> {
                todo!()
            }
        ),
        quote!(
            fn t1(imm3: Imm, Rn: Reg, Rd: Reg, x: Imm) -> Decoded<Self> {
                todo!()
            }
        ),
        quote!(
            fn t1(imm3: Imm, Rm: Reg, Rd: Reg) -> Decoded<Self> {
                todo!()
            }
        ),
    ] {
        let out = expand_encoding(
            quote!(0b0001110, imm3: Imm[3], Rn: Reg[3], Rd: Reg[3]),
            item,
        );
        assert_eq!(error(out), message);
    }
}

#[test]
fn a_field_parameter_is_an_identifier_of_its_fields_type() {
    let pattern = quote!(0b0001110, imm3: Imm<3>[3], Rn: Reg[3], Rd: Reg[3]);
    let out = expand_encoding(
        pattern.clone(),
        quote!(
            fn t1(imm3: Imm<4>, Rn: Reg, Rd: Reg) -> Decoded<Self> {
                todo!()
            }
        ),
    );
    assert_eq!(
        error(out),
        "the parameter `imm3` has its field's type `Imm<3>`"
    );
    let out = expand_encoding(
        pattern,
        quote!(
            fn t1((imm3, Rn): (Imm<3>, Reg), Rd: Reg) -> Decoded<Self> {
                todo!()
            }
        ),
    );
    assert_eq!(error(out), "a field parameter is an identifier");
}
#[test]
fn an_encoding_takes_no_self() {
    let out = expand_encoding(
        quote!(0b0001110, imm3: Imm[3], Rn: Reg[3], Rd: Reg[3]),
        quote!(
            fn t1(&self, imm3: Imm, Rn: Reg, Rd: Reg) -> Decoded<Self> {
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
        quote!(0b0001110, imm9: Imm[9]),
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
            0b11101011000, S: Flag[1], Rn: Reg[4], z: Zero[1], imm5: Amount[3], Rd: Reg[4], imm5[2],
            sr_type: Shift[2], Rm: Reg[4]
        ),
        quote!(
            fn t3(
                S: Flag,
                Rn: Reg,
                z: Zero,
                imm5: Amount,
                Rd: Reg,
                sr_type: Shift,
                Rm: Reg,
            ) -> Decoded<Self> {
                todo!()
            }
        ),
    ));
    assert!(out.contains("clippy :: too_many_arguments"), "{out}");
    assert!(out.contains("non_snake_case"), "{out}");
    let out = expanded(expand_encoding(
        quote!(0b00110, rdn: Reg[3], imm8: Imm[8]),
        quote!(
            fn t2(rdn: Reg, imm8: Imm) -> Decoded<Self> {
                todo!()
            }
        ),
    ));
    assert!(!out.contains("expect"), "{out}");
}

// ---- #[instruction] ----

/// An instruction with the translation and the encodings of `items`.
fn add_imm(items: TokenStream) -> TokenStream {
    quote!(impl AddImm { #items })
}

/// A valid translation.
fn translation() -> TokenStream {
    quote! {
        fn emit(&self, x: &mut Emitter) {}
        fn effects(&self) -> Effects { Effects }
        fn cost(&self) -> CostClass { CostClass::Alu }
    }
}

/// A valid encoding.
fn t1() -> TokenStream {
    quote! {
        #[encoding(0b0001110, imm3: Imm[3], Rn: Reg[3], Rd: Reg[3])]
        fn t1(imm3: Imm, Rn: Reg, Rd: Reg) -> Decoded<Self> {
            Ok(Self { d: RegNotPc::new(Rd).ok_or(Decode::Unpredictable)?, n: Reg::new(Rn), imm32: imm3 })
        }
    }
}

#[test]
fn an_instruction_takes_its_isa() {
    let message = "`#[instruction]` takes the ISA: `#[instruction(isa = I)]`";
    let (tr, t1) = (translation(), t1());
    let item = add_imm(quote!(#tr #t1));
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
    let (tr, t1) = (translation(), t1());
    assert_eq!(
        error(expand_instruction(
            quote!(impl Instruction for AddImm { #tr #t1 })
        )),
        message
    );
}

#[test]
fn an_instruction_has_no_generic_parameters() {
    let (tr, t1) = (translation(), t1());
    assert_eq!(
        error(expand_instruction(quote!(impl<T> AddImm<T> { #tr #t1 }))),
        "an instruction has no generic parameters"
    );
}

#[test]
fn an_instruction_has_an_encoding() {
    let tr = translation();
    assert_eq!(
        error(expand_instruction(add_imm(quote!(#tr)))),
        "an instruction has at least one `#[encoding]` function"
    );
}

#[test]
fn every_encoding_returns_self() {
    let message = "an encoding returns `Decoded<Self>`";
    let tr = translation();
    for output in [quote!(), quote!(-> Decoded<AddReg>), quote!(-> Self)] {
        let out = expand_instruction(add_imm(quote! {
            #tr
            #[encoding(0b0001110, imm3: Imm[3], Rn: Reg[3], Rd: Reg[3])]
            fn t1(imm3: Imm, Rn: Reg, Rd: Reg) #output { todo!() }
        }));
        assert_eq!(error(out), message, "{output}");
    }
}

#[test]
fn an_instructions_impl_holds_only_its_translation_and_encodings() {
    let message = "an instruction's `impl` holds its `emit`, `effects`, `cost`, `facts`, and `#[encoding]` functions";
    let (tr, t1) = (translation(), t1());
    for other in [
        quote!(
            const X: u32 = 1;
        ),
        quote!(
            fn helper(x: u32) -> u32 {
                x
            }
        ),
        quote!(
            fn operation(&self, isa: &Probe) {}
        ),
    ] {
        let out = expand_instruction(add_imm(quote!(#tr #t1 #other)));
        assert_eq!(error(out), message, "{other}");
    }
}

#[test]
fn an_instruction_implements_instruction_with_its_entry() {
    let (tr, t1) = (translation(), t1());
    let out = expanded(expand_instruction(quote! {
        /// ADD (immediate) [DDI0553 rB.z §C2.4.5 p.537]
        impl AddImm { #tr #t1 }
    }));
    for fragment in [
        quote!(impl ::sim::desc::Instruction for AddImm),
        quote!(
            type Isa = Probe;
        ),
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
fn an_encodings_wrapper_joins_its_fields_parts_and_gives_the_length() {
    let tr = translation();
    let out = expanded(expand_instruction(add_imm(quote! {
        #tr
        #[encoding(0b11110, imm12: ModImm[1], 0b0, 0b1000, S: Flag[1], Rn: Reg[4], 0b0, imm12[3], Rd: Reg[4], imm12[8])]
        fn t3(imm12: ModImm, S: Flag, Rn: Reg, Rd: Reg) -> Decoded<Self> { todo!() }
    })));
    for fragment in [
        quote!(::sim::desc::__private::Pattern::new(
            4225794048u32,
            4043309056u32,
            32u8
        )),
        quote!(<ModImm as ::sim::desc::Field<Probe, 12>>::from_bits(
            ((insn >> 26u32) & 1u32) << 11u32 | ((insn >> 12u32) & 7u32) << 8u32 | insn & 255u32
        )),
        quote!(<Flag as ::sim::desc::Field<Probe, 1>>::from_bits(
            (insn >> 20u32) & 1u32
        )),
        quote!(<Reg as ::sim::desc::Field<Probe, 4>>::from_bits(
            (insn >> 8u32) & 15u32
        )),
        quote!(::sim::desc::__private::EncodingField::new(
            "imm12",
            &[(26u32, 1u32), (12u32, 3u32), (0u32, 8u32)],
            <ModImm as ::sim::desc::Field<Probe, 12>>::KIND,
        )),
        quote!(::sim::desc::__private::EncodingField::new(
            "Rd",
            &[(8u32, 4u32)],
            <Reg as ::sim::desc::Field<Probe, 4>>::KIND,
        )),
        quote!(4u32),
    ] {
        assert!(out.contains(&fragment.to_string()), "{fragment} in {out}");
    }
}

#[test]
fn an_instruction_reports_its_encodings_errors_once() {
    let tr = translation();
    let out = expand_instruction(add_imm(quote! {
        #tr
        #[encoding(0b001110, imm3: Imm[3], Rn: Reg[3], Rd: Reg[3])]
        fn t1(imm3: Imm, Rn: Reg, Rd: Reg) -> Decoded<Self> { todo!() }
    }));
    let out = expanded(out);
    assert!(!out.contains("Pattern :: new"), "{out}");
    assert!(out.contains("encoding"), "{out}");
}

#[test]
fn an_instruction_without_a_title_is_named_after_its_struct() {
    let (tr, t1) = (translation(), t1());
    let out = expanded(expand_instruction(quote!(impl AddImm { #tr #t1 })));
    assert!(out.contains(&quote!("AddImm").to_string()), "{out}");
}

#[test]
fn an_instruction_without_a_doc_title_or_a_pattern_list() {
    let (tr, t1) = (translation(), t1());
    let out = expanded(expand_instruction(quote! {
        #[doc(hidden)]
        #[doc = concat!("AddImm")]
        impl AddImm { #tr #t1 }
    }));
    assert!(out.contains(&quote!("AddImm").to_string()), "{out}");
    let out = expanded(expand_instruction(add_imm(quote! {
        #tr
        #[encoding]
        fn t1(imm3: Imm) -> Decoded<Self> { todo!() }
    })));
    assert!(!out.contains("Pattern :: new"), "{out}");
    let out = expand_instruction(add_imm(quote! {
        #tr
        #[encoding(0b0001110, imm3: Imm[3], Rn: Reg[3], Rd: Reg[3])]
        fn t1(imm3: Imm, Rn: Reg, Rd: Reg) -> [Self; 1] { todo!() }
    }));
    assert_eq!(error(out), "an encoding returns `Decoded<Self>`");
}

#[test]
fn tokens_that_are_no_item_are_errors() {
    for out in [
        expand_instruction(quote!(impl)),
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
        fn t1(Rd: Reg) -> Decoded<Self> {
            todo!()
        }
    );
    for pattern in [
        quote!(0b0000000000000, Rd[x]),
        quote!(0b0000000000000, Rd[99999999999]),
        quote!(0b000000000000, +),
        quote!(0b0000000000000 Rd[3]),
        quote!(0b0000000000000, Rd: [3]),
    ] {
        assert!(
            expand_encoding(pattern.clone(), item.clone()).is_err(),
            "{pattern}"
        );
    }
}

#[test]
fn an_encodings_parameters_are_its_fields() {
    let tr = translation();
    let out = expanded(expand_instruction(add_imm(quote! {
        #tr
        #[encoding(0b0001110, imm3: Imm[3], Rn: Reg[3], Rd: Reg[3])]
        fn t1(imm3: Imm, Rd: Reg, Rn: Reg) -> Decoded<Self> { todo!() }
    })));
    assert!(!out.contains("Pattern :: new"), "{out}");
    let out = expand_instruction(add_imm(quote! {
        #tr
        #[encoding(0b0001110, imm3: Imm[3], Rn: Reg[3], Rd: Reg[3])]
        fn t1(imm3: Imm, Rn: Reg, Rd: Reg) -> Decoded<Self, Other> { todo!() }
    }));
    assert_eq!(error(out), "an encoding returns `Decoded<Self>`");
}

// ---- A SEE: `name: Type[width] != 0b...`, a field value that is another encoding ----

/// A field's SEE gives the pattern's `see`: the field's bits and the value, which hands those words to the next
/// pattern.
#[test]
fn a_fields_see_gives_the_patterns_see() {
    let tr = translation();
    let out = expanded(expand_instruction(add_imm(quote! {
        #tr
        #[encoding(0b111110000101, Rn: Reg[4] != 0b1111, Rt: Reg[4], 0b1110, imm8: Imm[8])]
        fn t1(Rn: Reg, Rt: Reg, imm8: Imm) -> Decoded<Self> { todo!() }
    })));
    let fragment = quote!(
        ::sim::desc::__private::Pattern::new(4293922560u32, 4165996032u32, 32u8).see(15u16, 15u16)
    );
    assert!(out.contains(&fragment.to_string()), "{fragment} in {out}");
    // A later part of a field may have the SEE.
    let out = expanded(expand_instruction(add_imm(quote! {
        #tr
        #[encoding(0b010001, imm: Imm[2], Rd: Reg[4], imm[4] != 0b1111)]
        fn t1(imm: Imm, Rd: Reg) -> Decoded<Self> { todo!() }
    })));
    let fragment =
        quote!(::sim::desc::__private::Pattern::new(64512u32, 17408u32, 16u8).see(15u16, 15u16));
    assert!(out.contains(&fragment.to_string()), "{fragment} in {out}");
    let out = expanded(expand_encoding(
        quote!(0b01000110, Rd: Reg[4] != 0b1111, Rm: Reg[4]),
        quote!(
            fn t1(Rd: Reg, Rm: Reg) -> Decoded<Self> {
                todo!()
            }
        ),
    ));
    assert!(out.contains("fn t1"), "{out}");
}

/// A SEE is a binary literal of its part's width, one per pattern, and of a 32-bit pattern in its first halfword.
#[test]
fn a_see_is_one_value_of_its_part_in_the_first_halfword() {
    let item = quote!(
        fn t1(Rn: Reg, Rt: Reg, imm8: Imm) -> Decoded<Self> {
            todo!()
        }
    );
    let width = "a SEE is a binary literal `0b...` of its part's width";
    let cases = [
        (
            quote!(0b111110000101, Rn: Reg[4] != 0b111, Rt: Reg[4], 0b1110, imm8: Imm[8]),
            width,
        ),
        (
            quote!(0b111110000101, Rn: Reg[4] != 15, Rt: Reg[4], 0b1110, imm8: Imm[8]),
            width,
        ),
        (
            quote!(0b111110000101, Rn: Reg[4] != 0b1111, Rt: Reg[4] != 0b1111, 0b1110, imm8: Imm[8]),
            "a pattern has one SEE",
        ),
        (
            quote!(0b111110000101, Rn: Reg[4], Rt: Reg[4] != 0b1111, 0b1110, imm8: Imm[8]),
            "a SEE of a 32-bit pattern lies in its first halfword",
        ),
    ];
    for (pattern, message) in cases {
        assert_eq!(error(expand_encoding(pattern, item.clone())), message);
    }
}

/// A SEE's value is a literal: another token after `!=` is an error.
#[test]
fn a_see_is_a_literal() {
    let out = expand_encoding(
        quote!(0b111110000101, Rn: Reg[4] != Fifteen, Rt: Reg[4], 0b1110, imm8: Imm[8]),
        quote!(
            fn t1(Rn: Reg, Rt: Reg, imm8: Imm) -> Decoded<Self> {
                todo!()
            }
        ),
    );
    assert_eq!(error(out), "expected integer literal");
}
