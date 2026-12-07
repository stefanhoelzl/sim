//! The translation half of `#[instruction]`: an instruction's `emit`, `effects`, and `cost`, all three, become
//! its `Translation` implementation and a lowering per encoding; each error path at its span.

use proc_macro2::TokenStream;
use quote::quote;

use crate::instruction;

/// An instruction with the encoding `encoding` and `translation` in its impl.
fn expand(translation: &TokenStream, encoding: &TokenStream) -> syn::Result<TokenStream> {
    instruction::expand(
        quote!(isa = Probe),
        quote! {
            impl Nop {
                #translation
                #encoding
            }
        },
    )
}

/// An encoding without fields.
fn fixed() -> TokenStream {
    quote! {
        #[encoding(0b1011111100000000)]
        fn t1() -> Decoded<Self> { Ok(Self) }
    }
}

fn error(translation: &TokenStream) -> String {
    expand(translation, &fixed()).map_or_else(|e| e.to_string(), |t| t.to_string())
}

#[test]
fn the_three_functions_become_the_translation_and_each_encoding_a_lowering() {
    let out = error(&quote! {
        fn emit(&self, x: &mut Emitter) {}
        fn effects(&self) -> Effects { Effects }
        fn cost(&self) -> CostClass { CostClass::Alu }
    });
    assert!(
        out.contains(":: Translation < Emitter , Effects , CostClass > for Nop"),
        "{out}"
    );
    assert!(out.contains("LOWERINGS"), "{out}");
    // No field to extract: the lowering ignores the word.
    assert!(out.contains("| _ | Nop :: t1 ()"), "{out}");
}

#[test]
fn a_translated_instruction_has_all_three_functions() {
    let message = "an instruction has one `emit`, one `effects`, and one `cost`";
    assert_eq!(
        error(&quote!(
            fn emit(&self, x: &mut Emitter) {}
        )),
        message
    );
    let twice = quote! {
        fn emit(&self, x: &mut Emitter) {}
        fn effects(&self) -> Effects { Effects }
        fn cost(&self) -> CostClass { CostClass::Alu }
        fn cost(&self) -> CostClass { CostClass::Alu }
    };
    assert_eq!(error(&twice), message);
}

#[test]
fn the_emitter_is_a_mutable_reference() {
    let message = "the emitter is `fn emit(&self, x: &mut Emitter)`";
    for emit in [
        quote!(
            fn emit(&self, x: &Emitter) {}
        ),
        quote!(
            fn emit(&self) {}
        ),
    ] {
        let out = error(&quote! {
            #emit
            fn effects(&self) -> Effects { Effects }
            fn cost(&self) -> CostClass { CostClass::Alu }
        });
        assert_eq!(out, message);
    }
}

#[test]
fn effects_and_cost_return_a_value() {
    let message = "`effects` and `cost` return the ISA's effects and cost class";
    let effects = error(&quote! {
        fn emit(&self, x: &mut Emitter) {}
        fn effects(&self) {}
        fn cost(&self) -> CostClass { CostClass::Alu }
    });
    assert_eq!(effects, message);
    let cost = error(&quote! {
        fn emit(&self, x: &mut Emitter) {}
        fn effects(&self) -> Effects { Effects }
        fn cost(&self) {}
    });
    assert_eq!(cost, message);
}

/// An encoding with fields gives each its type's value of its bits from the word; one without ignores it.
#[test]
fn a_lowering_extracts_its_encodings_fields() {
    let translation = quote! {
        fn emit(&self, x: &mut Emitter) {}
        fn effects(&self) -> Effects { Effects }
        fn cost(&self) -> CostClass { CostClass::Alu }
    };
    let encoding = quote! {
        #[encoding(0b10111111, a: Imm[4], b: Imm[4])]
        fn t1(a: Imm, b: Imm) -> Decoded<Self> { Ok(Self) }
    };
    let out = expand(&translation, &encoding).map_or_else(|e| e.to_string(), |t| t.to_string());
    let call = quote!(|insn| Nop::t1(
        <Imm as ::sim::desc::Field<Probe, 4>>::from_bits((insn >> 4u32) & 15u32),
        <Imm as ::sim::desc::Field<Probe, 4>>::from_bits(insn & 15u32)
    ));
    assert!(out.contains(&call.to_string()), "{out}");
}
