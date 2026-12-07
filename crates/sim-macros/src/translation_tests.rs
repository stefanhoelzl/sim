//! The translation half of `#[instruction]`: an instruction's `emit`, `effects`, and `cost`, all three, and its `facts`
//! where it states them become its `Translation` implementation and a lowering per encoding, and each encoding gives a
//! word's facts; each error path at its span.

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
    let message =
        "an instruction has one `emit`, one `effects`, and one `cost`, and at most one `facts`";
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
    let facts_twice = quote! {
        fn emit(&self, x: &mut Emitter) {}
        fn effects(&self) -> Effects { Effects }
        fn cost(&self) -> CostClass { CostClass::Alu }
        fn facts(&self) -> Facts { Facts }
        fn facts(&self) -> Facts { Facts }
    };
    assert_eq!(error(&facts_twice), message);
}

/// The fourth function, `facts`, joins the translation where the instruction states it; each encoding gives a word's
/// facts through a wrapper that decodes the word again, outside the lowerings, whether the instruction states them or
/// takes the ISA's empty ones.
#[test]
fn the_facts_join_the_translation_and_each_encoding_gives_them() {
    let three = quote! {
        fn emit(&self, x: &mut Emitter) {}
        fn effects(&self) -> Effects { Effects }
        fn cost(&self) -> CostClass { CostClass::Alu }
    };
    let translation = quote!(::sim::desc::__private::Translation<Emitter, Effects, CostClass>);
    let spaceless = |s: String| s.replace(' ', "");
    let wrapper = quote!(|_| Nop::t1().map(|decoded| <Nop as #translation>::facts(&decoded)));
    let wrapper = spaceless(wrapper.to_string());
    let without = spaceless(error(&three));
    assert!(without.contains(&wrapper), "{without}");
    assert!(!without.contains("fnfacts"), "{without}");
    let stated = spaceless(error(&quote! {
        #three
        fn facts(&self) -> Facts { Facts }
    }));
    assert!(stated.contains(&wrapper), "{stated}");
    let function = spaceless(
        quote!(
            fn facts(&self) -> Facts {
                Facts
            }
        )
        .to_string(),
    );
    let lowerings = stated.find("LOWERINGS").unwrap_or(0);
    let at = stated.find(&function).unwrap_or(usize::MAX);
    assert!(at < lowerings, "{stated}");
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
