//! A derive's templates: the scanner reads the `quote!` bodies, so an emitted check needs its reason there.
pub fn layout(cond: TokenStream) -> TokenStream {
    quote! {
        const _: () = ::core::assert!(#cond, "no reason");
    }
}

pub fn probe(cond: TokenStream, name: Ident) -> TokenStream {
    quote! {
        const _: () = {
            // compile-time: the derive cannot see trait impls; its capability probe is const
            ::core::assert!(#cond);
        };
    }
}

pub fn writable(name: Ident, path: TokenStream) -> TokenStream {
    quote_spanned!(name.span()=> const _: () = ::core::assert!(#path.writable);)
}

pub fn clock(model: Ident) -> TokenStream {
    quote! {
        impl #model {
            fn own_clock(&self) -> u32 {
                ::core::unreachable!("no own clock")
            }
        }
    }
}

pub fn counted(model: Ident, state: TokenStream) -> TokenStream {
    quote! {
        #(#state)*
        const _: () = ::core::assert!(#model::COUNT < 8);
    }
}
