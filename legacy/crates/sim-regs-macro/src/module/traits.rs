//! The framework's traits of a model module: the description is a `Description` that creates its
//! `Model` (the machine registers it as a part); `Model` is a `ModelDef` (the members of the ports and the time follow
//! with those).

use proc_macro2::TokenStream;
use quote::{ToTokens, quote};
use syn::Ident;

use super::describe::Description;
use super::fields::Regs;
use super::outputs::Outputs;
use super::react::Reactions;

/// The register table of a model with the registers `regs` (`None` without); the description's `extent` is the
/// default one, the table's.
fn registers(regs: &Regs) -> TokenStream {
    if regs.is_empty() {
        return quote!(::core::option::Option::None);
    }
    quote!(::core::option::Option::Some(
        ::sim_periph::__private::registers::<Self>()
    ))
}

/// The access rules of a model with the registers `regs`: its register table's, which a chain's walk runs in front
/// of the window's fields; the trait's default (none) without registers.
fn rules(regs: &Regs) -> TokenStream {
    if regs.is_empty() {
        return TokenStream::new();
    }
    quote! {
        const RULES: ::core::option::Option<
            fn(
                &Self,
                usize,
                &::sim_periph::access::NeutralAttrs,
            ) -> ::core::option::Option<::core::result::Result<u32, ::sim_periph::BusError>>,
        > = <Self as ::sim_periph::__private::RegisterMethods>::RULES;
    }
}

/// The `Description` of the description `d` with the members of its pin pairs `pins` (their drive types and the ends
/// of every pin element, [`super::handles::pin_members`]) and the member `visit_part` of a core.
fn description(d: &Description, (pins, visit_part): (&TokenStream, &TokenStream)) -> TokenStream {
    let name = &d.name;
    let params = d.params_name();
    let text = name.to_string();
    quote! {
        impl ::sim_periph::model::Description for #name {
            type Model = Model;
            type Params = #params;
            #pins
            const NAME: &'static str = #text;

            fn part(&self) -> &::std::rc::Rc<::sim_periph::describe::PartState> {
                &self.part
            }

            fn params(&self) -> &#params {
                &self.params
            }

            fn create(&self) -> Model {
                Model::__create(&self.params)
            }

            #visit_part
        }
    }
}

/// The parts of the trait impls the other generators make.
pub(super) struct Members<'a> {
    /// The store of the kept inputs.
    pub(super) inputs: &'a TokenStream,
    /// The port table, with its guards.
    pub(super) ports: &'a TokenStream,
    /// The value outputs: their enum, their store, and `ModelDef::output`.
    pub(super) outputs: &'a Outputs,
    /// The members of the anchors and the clocks ([`super::continuous`]).
    pub(super) time: &'a TokenStream,
    /// The description's members of the pin pairs ([`super::handles::pin_members`]).
    pub(super) pins: &'a TokenStream,
    /// The deferred writer ([`super::deferred`]).
    pub(super) deferred: &'a TokenStream,
    /// The members of a core ([`super::cores`]): the description's `visit_part` and its `CoreType`.
    pub(super) core: &'a super::cores::Core,
    /// What the module's trait implementations give: whether it implements `MasterPorts`, whose master ports
    /// it lists ([`super::handles::master_ports`]), and `Selector` ([`super::handles::is_selector`]).
    pub(super) traits: &'a super::handles::Traits,
}

/// The selector of a model that implements `Selector` (memory-access.md "Selectors"): its wiring, which the machine
/// computes through the model's instance; the trait's default (none) without one.
fn selector(selects: bool) -> TokenStream {
    if !selects {
        return TokenStream::new();
    }
    quote! {
        const SELECTOR: ::core::option::Option<::sim_periph::__private::Select<Self>> =
            ::core::option::Option::Some(::sim_periph::__private::select::<Self>);
    }
}

/// The trait impls of the description `d` and its `Model`, with the registers `regs`, the reset kinds `reset`, the
/// reactions `reactions`, and the members `members` the other generators make.
pub(super) fn generate(
    d: &Description,
    regs: &Regs,
    reset: Option<&Ident>,
    reactions: &Reactions,
    members: &Members<'_>,
) -> TokenStream {
    let Members {
        inputs,
        ports,
        outputs,
        time,
        pins,
        deferred,
        core,
        traits,
    } = members;
    let name = &d.name;
    let (registers, rules) = (registers(regs), rules(regs));
    let (master_ports, selector) = (
        super::handles::master_ports(traits.master),
        selector(traits.selector),
    );
    let description = description(d, (pins, &core.visit_part));
    let core_type = &core.core_type;
    let reset = reset.map_or_else(|| quote!(()), ToTokens::to_token_stream);
    let (reaction, react, master) = (reactions.name(), reactions.react(), reactions.masters());
    let trigger = reactions.trigger();
    let (output, store, method) = (outputs.name(), outputs.store(), outputs.method());
    quote! {
        #description
        #core_type

        impl ::sim_periph::model::ModelDef for Model {
            type Description = #name;
            type Reset = #reset;
            type Reaction = #reaction;
            type Output = #output;
            type Inputs = #inputs;
            type Outputs = #store;
            const REGISTERS: ::core::option::Option<::sim_periph::__private::MappedMemory<Self>> = #registers;
            #rules
            #selector

            #react
            #trigger
            #ports
            #method

            fn reset_cells(&mut self, kind: #reset) {
                self.__reset_cells(kind);
            }

            fn reset_request(
                &mut self,
            ) -> ::core::option::Option<&mut ::sim_periph::model::ResetRequest> {
                ::core::option::Option::Some(&mut self.__reset)
            }

            fn visit_cells<V: ::sim_periph::model::ModelCellVisitor>(&mut self, visitor: &mut V) {
                self.__visit_cells(visitor);
            }

            fn save_cells<V: ::sim_periph::model::CellReader>(&self, reader: &mut V) {
                self.__save_cells(reader);
            }

            #time

            #deferred

            const BUS_MASTER: bool = #master;

            #master_ports
        }
    }
}
