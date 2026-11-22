//! The description of a model module (model.md "Building a description"): the `pub struct` named after the module,
//! whose fields are the parameters, and its typestate builder.
//!
//! `Usart { synchronous: Feature, smartcard: Feature, #[default(Feature::Present)] erratum: Feature }` becomes
//! `Usart { params: UsartParams }`, with `Usart::builder()` returning `UsartBuilder<(__MissingSynchronous,
//! __MissingSmartcard)>`. The builder's state holds the required parameters in declaration order, each one its
//! missing marker until set; `build()` exists only on `UsartBuilder<Complete>`, `Complete = (Feature, Feature)`, and
//! `Default` only where no parameter is required.

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{Attribute, Error, Expr, Fields, Ident, ItemStruct, Type, Visibility};

/// The description's name for module `module`: `usart` -> `Usart`, `gpio_port` -> `GpioPort`.
pub(super) fn name_of(module: &Ident) -> Ident {
    let mut out = String::new();
    let mut upper = true;
    for c in module.to_string().trim_start_matches("r#").chars() {
        if c == '_' {
            upper = true;
        } else if upper {
            out.extend(c.to_uppercase());
            upper = false;
        } else {
            out.push(c);
        }
    }
    Ident::new(&out, module.span())
}

/// One parameter: a field of the description.
pub(super) struct Param {
    pub(super) attrs: Vec<Attribute>,
    pub(super) name: Ident,
    pub(super) ty: Type,
    /// The default of an optional parameter (`#[default(expr)]`); `None` for a required one.
    pub(super) default: Option<Expr>,
}

/// The description struct and its parameters.
pub(super) struct Description {
    attrs: Vec<Attribute>,
    pub(super) vis: Visibility,
    pub(super) name: Ident,
    pub(super) params: Vec<Param>,
}

impl Description {
    pub(super) fn of(item: &ItemStruct) -> syn::Result<Self> {
        if !item.generics.params.is_empty() {
            return Err(Error::new_spanned(
                &item.generics,
                "a description has no generics",
            ));
        }
        let fields = match &item.fields {
            Fields::Named(named) => named
                .named
                .iter()
                .filter_map(|f| f.ident.clone().map(|name| (name, f)))
                .collect(),
            Fields::Unit => Vec::new(),
            Fields::Unnamed(_) => {
                return Err(Error::new_spanned(
                    &item.fields,
                    "the parameters of a description are named fields",
                ));
            }
        };
        let params = fields.into_iter().map(param).collect::<syn::Result<_>>()?;
        Ok(Self {
            attrs: item.attrs.clone(),
            vis: item.vis.clone(),
            name: item.ident.clone(),
            params,
        })
    }

    /// The parameter struct's name: `UsartParams`.
    pub(super) fn params_name(&self) -> Ident {
        format_ident!("{}Params", self.name)
    }

    fn builder_name(&self) -> Ident {
        format_ident!("{}Builder", self.name)
    }

    fn required(&self) -> impl Iterator<Item = &Param> {
        self.params.iter().filter(|p| p.default.is_none())
    }

    fn optional(&self) -> impl Iterator<Item = &Param> {
        self.params.iter().filter(|p| p.default.is_some())
    }

    pub(super) fn generate(&self) -> TokenStream {
        let structs = self.structs();
        let builder = self.builder();
        let setters = self.setters();
        let build = self.build();
        quote!(#structs #builder #setters #build)
    }

    /// The description, its parameter struct, and the missing markers of the required parameters.
    fn structs(&self) -> TokenStream {
        let Self {
            attrs, vis, name, ..
        } = self;
        let params = self.params_name();
        let fields = self.params.iter().map(|p| {
            let Param {
                attrs, name, ty, ..
            } = p;
            quote!(#(#attrs)* #name: #ty,)
        });
        let markers = self.required().map(|p| {
            let marker = missing(&p.name);
            let doc = format!(" The parameter `{}` isn't set yet.", p.name);
            quote!(#[doc = #doc] #[doc(hidden)] #[derive(Debug)] pub struct #marker;)
        });
        let text = name.to_string();
        quote! {
            #(#attrs)*
            #vis struct #name {
                params: #params,
                part: ::std::rc::Rc<::sim_periph::describe::PartState>,
            }

            impl ::core::fmt::Debug for #name {
                fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                    f.debug_struct(#text).finish_non_exhaustive()
                }
            }

            #[doc(hidden)]
            pub struct #params {
                #(#fields)*
            }

            #(#markers)*
        }
    }

    /// The builder struct and `Complete`.
    fn builder_struct(&self) -> TokenStream {
        let Self { vis, name, .. } = self;
        let builder = self.builder_name();
        let (names, types): (Vec<_>, Vec<_>) = self.optional().map(|p| (&p.name, &p.ty)).unzip();
        let complete = self.required().map(|p| &p.ty);
        let doc =
            format!(" The builder of a `{name}`; `S` holds the required parameters set so far.");
        let debug = debug(&quote!(<S>), &quote!(#builder<S>), &builder.to_string());
        quote! {
            #[doc = #doc]
            #vis struct #builder<S> {
                required: S,
                #(#names: #types,)*
            }

            #debug

            /// The builder's state with every required parameter set: the one where `build()` exists.
            pub type Complete = (#(#complete,)*);
        }
    }

    /// The builder struct, `Complete`, and `builder()`.
    fn builder(&self) -> TokenStream {
        let Self { vis, name, .. } = self;
        let builder = self.builder_name();
        let names = self.optional().map(|p| &p.name);
        let defaults = self.optional().map(|p| &p.default);
        let unset: Vec<Ident> = self.required().map(|p| missing(&p.name)).collect();
        let builder_struct = self.builder_struct();
        quote! {
            #builder_struct

            impl #name {
                /// The builder, with every optional parameter at its default.
                #[must_use]
                #vis fn builder() -> #builder<(#(#unset,)*)> {
                    #builder {
                        required: (#(#unset,)*),
                        #(#names: #defaults,)*
                    }
                }
            }
        }
    }

    /// One setter per parameter, on a builder of any state.
    fn setters(&self) -> TokenStream {
        let vis = &self.vis;
        let builder = self.builder_name();
        let states: Vec<Ident> = (0..self.required().count())
            .map(|i| format_ident!("S{}", i))
            .collect();
        let required = self
            .required()
            .enumerate()
            .map(|(i, p)| self.required_setter(i, p, &states));
        let optional = self.optional().map(|p| {
            let Param { name, ty, .. } = p;
            let doc = format!(" Sets the parameter `{name}`.");
            quote! {
                #[doc = #doc]
                #[must_use]
                #vis fn #name(self, #name: #ty) -> Self {
                    Self { #name, ..self }
                }
            }
        });
        quote! {
            impl<#(#states),*> #builder<(#(#states,)*)> {
                #(#required)*
                #(#optional)*
            }
        }
    }

    /// The setter of required parameter `p`, at position `i` of the builder's state `states`.
    fn required_setter(&self, i: usize, p: &Param, states: &[Ident]) -> TokenStream {
        let vis = &self.vis;
        let builder = self.builder_name();
        let Param { name, ty, .. } = p;
        let kept = |j: usize| {
            let v = format_ident!("s{}", j);
            quote!(#v)
        };
        let after = pick(states.len(), i, &quote!(#ty), &|j| {
            let s = &states[j];
            quote!(#s)
        });
        let binds = pick(states.len(), i, &quote!(_), &kept);
        let fields = pick(states.len(), i, &quote!(#name), &kept);
        let optional = self.optional().map(|p| &p.name);
        let doc = format!(" Sets the parameter `{name}`.");
        quote! {
            #[doc = #doc]
            #[must_use]
            #vis fn #name(self, #name: #ty) -> #builder<(#(#after,)*)> {
                let (#(#binds,)*) = self.required;
                #builder {
                    required: (#(#fields,)*),
                    #(#optional: self.#optional,)*
                }
            }
        }
    }

    /// `build()` on the complete builder, and `Default` without required parameters.
    fn build(&self) -> TokenStream {
        let Self { vis, name, .. } = self;
        let builder = self.builder_name();
        let params = self.params_name();
        let required: Vec<&Ident> = self.required().map(|p| &p.name).collect();
        let optional = self.optional().map(|p| &p.name);
        let all = self.params.iter().map(|p| &p.name);
        let default = (required.is_empty()).then(|| {
            quote! {
                /// The description with every parameter at its default.
                impl ::core::default::Default for #name {
                    fn default() -> Self {
                        Self::builder().build()
                    }
                }
            }
        });
        let doc = format!(" The `{name}` with the parameters set: a new part each call.");
        quote! {
            impl #builder<Complete> {
                #[doc = #doc]
                #[must_use]
                #vis fn build(self) -> #name {
                    let (#(#required,)*) = self.required;
                    #(let #optional = self.#optional;)*
                    #name {
                        params: #params { #(#all,)* },
                        part: ::sim_periph::describe::PartState::new(),
                    }
                }
            }

            #default
        }
    }
}

/// The marker of the unset required parameter `name`: `__MissingSynchronous`.
fn missing(name: &Ident) -> Ident {
    let camel = name_of(name);
    format_ident!("__Missing{}", camel)
}

/// A field of the description as a parameter: `#[default(expr)]` makes it optional.
fn param((name, field): (Ident, &syn::Field)) -> syn::Result<Param> {
    let mut default = None;
    let mut attrs = Vec::new();
    for attr in &field.attrs {
        if attr.path().is_ident("default") {
            if default.is_some() {
                return Err(Error::new_spanned(
                    attr,
                    "a parameter has at most one `#[default]`",
                ));
            }
            default = Some(attr.parse_args()?);
        } else {
            attrs.push(attr.clone());
        }
    }
    Ok(Param {
        attrs,
        name,
        ty: field.ty.clone(),
        default,
    })
}

/// The `len` positions of a builder state with position `i` replaced by `set` and every other `j` by `kept(j)`.
fn pick(
    len: usize,
    i: usize,
    set: &TokenStream,
    kept: &dyn Fn(usize) -> TokenStream,
) -> Vec<TokenStream> {
    (0..len)
        .map(|j| if i == j { set.clone() } else { kept(j) })
        .collect()
}

/// `Debug` for `ty` (with the generics `generics`), showing only its name `text`: its parts need not be `Debug`.
pub(super) fn debug(generics: &TokenStream, ty: &TokenStream, text: &str) -> TokenStream {
    quote! {
        impl #generics ::core::fmt::Debug for #ty {
            fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                f.debug_struct(#text).finish_non_exhaustive()
            }
        }
    }
}
