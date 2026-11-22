//! The description of a core (`#[model(core)]`, core-model.md): it hands itself to the build as a core
//! (`Description::visit_part`), with the model's processor clock input, and names the core for the machine's typed
//! view of it (`sim_periph::CoreType`). The model implements `sim_periph::Cpu` by hand; the generated code needs it.
//!
//! ```text
//!  #[model(core)] mod cpu {
//!      pub struct Cpu {..}  struct Model { pub processor_clock: Polled<Clock>, .. }
//!  }
//!        │
//!        ▼
//!  impl Description for Cpu { fn visit_part(v) { v.core(Model::__input_processor_clock()) } .. }
//!  impl CoreType for Cpu {}
//! ```

use proc_macro2::TokenStream;
use quote::quote;
use syn::{Error, Ident};

use super::ports::Input;

/// The name of a core's processor clock input.
const PROCESSOR_CLOCK: &str = "processor_clock";

/// The members of a model module that the `core` argument adds: the description's `visit_part` and its `CoreType`
/// impl, both empty for any other model.
pub(super) struct Core {
    /// The `visit_part` member of the description's `Description` impl.
    pub(super) visit_part: TokenStream,
    /// The `CoreType` impl of the description.
    pub(super) core_type: TokenStream,
}

impl Core {
    /// The members of the description `name` whose model has the inputs `inputs`, for a core if `core`: an error for
    /// a core whose model has no single polled input `processor_clock`.
    pub(super) fn of(core: bool, name: &Ident, inputs: &[Input]) -> syn::Result<Self> {
        if !core {
            return Ok(Self {
                visit_part: TokenStream::new(),
                core_type: TokenStream::new(),
            });
        }
        Ok(Self {
            visit_part: visit_part(name, inputs)?,
            core_type: core_type(name),
        })
    }
}

/// The `visit_part` member of the description `name` of a core whose inputs are `inputs`: an error for a model
/// without a single polled input `processor_clock`.
fn visit_part(name: &Ident, inputs: &[Input]) -> syn::Result<TokenStream> {
    let clock = inputs.iter().find(|i| i.name == PROCESSOR_CLOCK);
    if !clock.is_some_and(|i| !i.sampled && i.group.is_none()) {
        return Err(Error::new(
            name.span(),
            "the model of a `#[model(core)]` description has its processor clock as `pub processor_clock: \
             Polled<Clock>`",
        ));
    }
    Ok(quote! {
        fn visit_part<V: ::sim_periph::model::PartVisitor<Self>>(visitor: V) -> V::Out {
            visitor.core(Model::__input_processor_clock())
        }
    })
}

/// The `CoreType` of the description `name` of a core.
fn core_type(name: &Ident) -> TokenStream {
    quote! {
        impl ::sim_periph::CoreType for #name {}
    }
}
