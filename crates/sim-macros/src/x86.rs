//! `x86!(x; instructions...)`: x86-64 assembly in `dynasm!`'s syntax, written into `x`. An instruction that changes
//! the host flags (`add`, `cmp`, `test`, and the rest) is written only where `x` is a scope of an architecture that may
//! write them, its flag setter's or its flag-clobbering one (`sim::__private::AssembleFlags`); anywhere else it is a
//! compile error.

use proc_macro2::{TokenStream, TokenTree};
use quote::quote;
use syn::spanned::Spanned;

use crate::err;

/// The mnemonics that leave every status flag alone (Intel SDM vol. 2, each instruction's "Flags Affected": none);
/// every other mnemonic counts as one that changes them. Jumps (`j...`), `set...`, and `cmov...` read the flags
/// only.
const KEEP_FLAGS: [&str; 24] = [
    "bswap", "call", "cdq", "cdqe", "cqo", "int3", "lea", "mov", "movsx", "movsxd", "movzx",
    "mulx", "nop", "not", "pdep", "pext", "pop", "push", "ret", "rorx", "sarx", "shlx", "shrx",
    "xchg",
];

/// The flag-keeping families, by prefix.
const KEEP_FLAGS_PREFIXES: [&str; 3] = ["j", "set", "cmov"];

/// The instruction prefixes, which come before the mnemonic.
const PREFIXES: [&str; 6] = ["lock", "rep", "repe", "repz", "repne", "repnz"];

/// The code of `x86!(receiver; instructions...)`.
pub(crate) fn expand(input: &TokenStream) -> syn::Result<TokenStream> {
    let mut tokens = input.clone().into_iter();
    let mut receiver = TokenStream::new();
    for t in tokens.by_ref() {
        if is_semicolon(&t) {
            break;
        }
        receiver.extend([t]);
    }
    if receiver.is_empty() {
        return err(
            input.span(),
            "`x86!` takes its receiver first: `x86!(x; ...)`",
        );
    }
    let body: TokenStream = tokens.collect();
    let assembler = if writes_flags(&body) {
        quote!(::sim::__private::AssembleFlags::flags_assembler(#receiver))
    } else {
        quote!(::sim::__private::Assemble::assembler(#receiver))
    };
    Ok(quote! {{
        use ::dynasmrt::{DynasmApi as _, DynasmLabelApi as _};
        let assembler = #assembler;
        ::dynasmrt::dynasm!(assembler ; .arch x64 ; #body);
    }})
}

fn is_semicolon(t: &TokenTree) -> bool {
    matches!(t, TokenTree::Punct(p) if p.as_char() == ';')
}

/// Whether a statement of `body` is an instruction that may change the host flags: its mnemonic, after any
/// prefixes, isn't one of [`KEEP_FLAGS`] or their families. Labels and directives start with punctuation or end in
/// `:`.
fn writes_flags(body: &TokenStream) -> bool {
    let tokens: Vec<TokenTree> = body.clone().into_iter().collect();
    tokens.split(is_semicolon).any(|statement| {
        let words: Vec<String> = statement
            .iter()
            .map_while(|t| match t {
                TokenTree::Ident(word) => Some(word.to_string()),
                _ => None,
            })
            .collect();
        let label =
            matches!(statement.get(words.len()), Some(TokenTree::Punct(p)) if p.as_char() == ':');
        let mnemonic = words.iter().find(|w| !PREFIXES.contains(&w.as_str()));
        match mnemonic {
            Some(m) if !label => {
                !KEEP_FLAGS.contains(&m.as_str())
                    && !KEEP_FLAGS_PREFIXES.iter().any(|p| m.starts_with(p))
            }
            _ => false,
        }
    })
}

#[cfg(test)]
mod tests {
    use quote::quote;

    use super::expand;

    fn expanded(input: &proc_macro2::TokenStream) -> String {
        expand(input).map_or_else(|e| e.to_string(), |t| t.to_string())
    }

    #[test]
    fn an_instruction_that_keeps_the_flags_writes_through_assemble() {
        let out = expanded(&quote!(x; mov eax, 1; lea ecx, [rax + 1]; =>label; done: ; jns >done));
        assert!(out.contains(":: Assemble :: assembler (x)"), "{out}");
    }

    #[test]
    fn the_flag_readers_and_the_moves_of_every_kind_keep_the_flags() {
        let out =
            expanded(&quote!(x; cmove eax, ecx; seto al; jrcxz >done; mulx edx, eax, ecx; done:));
        assert!(out.contains(":: Assemble :: assembler (x)"), "{out}");
    }

    #[test]
    fn a_prefixed_or_unlisted_instruction_needs_a_flag_setter() {
        for body in [
            quote!(x; lock xadd DWORD [rax], ecx),
            quote!(x; ucomiss xmm0, xmm1),
            quote!(x; neg eax),
        ] {
            let out = expanded(&body);
            assert!(
                out.contains(":: AssembleFlags :: flags_assembler (x)"),
                "{out}"
            );
        }
    }

    #[test]
    fn an_instruction_that_writes_the_flags_needs_a_flag_setter() {
        let out = expanded(&quote!(f; mov eax, 1; add eax, 1));
        assert!(
            out.contains(":: AssembleFlags :: flags_assembler (f)"),
            "{out}"
        );
    }

    #[test]
    fn the_receiver_comes_first() {
        assert_eq!(
            expanded(&quote!(; mov eax, 1)),
            "`x86!` takes its receiver first: `x86!(x; ...)`"
        );
    }
}
