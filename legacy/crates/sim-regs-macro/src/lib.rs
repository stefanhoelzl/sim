//! Proc-macros of the peripheral API: the model module `#[model]` (specs/architecture/peripheral-model.md) and the
//! derives that go with it.
//!
//! - `#[model]` turns a module holding a description and its private `struct Model` into a model: the typestate
//!   builder, the cells, the register block of the register list `svd2regs` emits, the hidden trait of the read and
//!   write methods, the port handles, and the description's implementation of the framework's hidden model trait.
//! - `#[derive(ModelWarning)]`, `#[derive(ResetKind)]`, and `#[derive(PortIndex)]` derive a model's warnings, its
//!   reset kinds, and the named ports of a port group.
//! - `#[derive(Element)]` describes a path element of the unified memory access.
//!
//! The register block of a model is the expansion of the module's register list: the storage (a
//! `sim_periph::regs::RegStorage`), a `RegId` constant per register and a `RegArray` constant per register array,
//! the descriptor tables, and the field cells (one cell per field, at its lowest bit, in storage order). Its checks:
//! word-aligned offsets, a non-zero multiple of 4 as stride, at least one element, field masks that share no bit, no
//! name or element offset declared twice, and a register image of at most 65 536 slots.
#![forbid(unsafe_code)]

mod block;
mod element;
mod module;
mod warning;

use proc_macro::TokenStream;

/// A path element of the unified memory access (memory-access.md "The element derive").
///
/// The derive generates an `impl sim_periph::__private::Element`
/// with the element's capabilities, found by the trait probe on a concrete type; a generic type lists them,
/// `#[element(guard, timing)]`. An element without a capability is a build error.
#[proc_macro_derive(Element, attributes(element))]
pub fn derive_element(item: TokenStream) -> TokenStream {
    element::derive(item.into()).into()
}

/// A model's own warnings: a fieldless enum, one variant per warning.
///
/// The derive generates `impl From<E> for sim_periph::Warning`, which converts a variant into
/// `Warning::Model { model, name }` with the enum's and the variant's names, so a model raises it with
/// `fx.warn(UsartWarning::BrrWhileEnabled)` and a test compares
/// `Warning::from(UsartWarning::BrrWhileEnabled)`. A struct, a union, and a variant with fields are refused.
#[proc_macro_derive(ModelWarning)]
pub fn derive_model_warning(item: TokenStream) -> TokenStream {
    warning::derive(item.into()).into()
}

/// A model module (model.md "The model module").
///
/// The module holds the description, a `pub struct` named after the module, and the private `struct Model`;
/// `#[model(regs = <x>_regs)]` takes the register list from `<x>_regs!`, which `svd2regs` emits.
/// The list's `window <bytes>;` sizes the window (the peripheral's boundary, at least the list's extent) for a
/// placement that gives no size, such as a harness's `.at(addr, d)`. A byte, halfword or unaligned access inside a
/// word acts on its byte lanes, as the hardware does.
/// `check = <method>` names the window's access check, a `&self` method `fn(&self, Option<RegId>, Attrs,
/// AccessDir) -> Result<(), BusError>`: it decides every bus access before the register's methods or storage, and an
/// access to an offset without a register (`None`); an `Err` ends the access, and the register image serves no
/// access of the window. `unmapped = <variant>` answers an offset without a register by that `Unmapped` (default
/// `RazWi`). The register list's constants, a `RegId` per register and a `RegArray` per register array, are in a
/// module named after the list (`<x>_regs::CR1`), for the check to compare with.
/// `#[access(REG.FIELD, REG, REG[n], ..)]` on a `&self` method `fn(&self, &NeutralAttrs) -> RegisterAccess<E>` makes
/// it an access rule over the fields it names (`REG`: all of a register's fields), run after the check and before
/// the register's methods or storage: `Allow`, `Hide` (the fields read 0, and a write leaves them), or `Refuse(e)`.
/// A rule over register arrays may take the element as a third parameter, of the arrays' index type. A rule decides
/// from the attributes and the model's state, and a rule over some fields of a register with a register read or
/// write method doesn't compile. The register image serves no access of a register under a rule.
/// A `Deferral` field with a `#[catch_up]` method makes the model a deferred writer.
///
/// Generates the description's typestate builder (`X::builder()`, `build()` once every required parameter is set,
/// `Default` without required parameters), `Model`'s read-only parameters, its constructor and reset
/// (`self.reset()`, or `self.reset(kind)` with a `#[derive(ResetKind)]` enum), the field cells of the register
/// fields (`*self.cr1.ue`), the register accessors (`self.isr()`), and the hidden trait of the read and write
/// methods: `#[read(REG.FIELD)]` and `#[write(REG.FIELD)]` for a field, `#[read(REG)]` and `#[write(REG)]` for a
/// whole register. Only the bus calls them.
///
/// The field write methods of one register write read the register's fields as before the write, their own
/// included, and the write's changes take effect together after the last one; a register write method
/// (`#[write(REG)]`) sees its own stores. A write method that needs the written value
/// takes its write request: a field's `FieldWrite<<Description><Reg>, V>`, whose `written()` is the field's value
/// and `register()` the whole written register, or a register's `<Description><Reg>Write`, whose `written()` is the
/// whole written register; a written register has a getter per field (the stored word in the byte lanes the access
/// doesn't cover). A read method takes its read request, a field's `FieldRead<<Description><Reg>>` or a register's
/// `<Description><Reg>Request`, which has no `written()`.
///
/// ```
/// macro_rules! lamp_regs {
///     (@model { $($args:tt)* } { $($module:tt)* }) => {
///         ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
///             CR @ 0x0 reset 0x0 { EN @ 0 rw; MODE @ 1:2 rw; }
///         } }
///     };
/// }
///
/// #[sim_regs_macro::model(regs = lamp_regs)]
/// mod lamp {
///     use sim_periph::FieldWrite;
///
///     pub struct Lamp {}
///
///     struct Model {}
///
///     impl Model {
///         /// `EN` takes only with a mode: the mode the same write brings, not the stored one.
///         #[write(CR.EN)]
///         fn en(&mut self, req: FieldWrite<LampCr, bool>) {
///             *self.cr.en = req.written() && req.register().mode() != 0;
///         }
///     }
/// }
/// # fn main() {}
/// ```
#[proc_macro_attribute]
pub fn model(attr: TokenStream, item: TokenStream) -> TokenStream {
    module::model(&attr.into(), item.into()).into()
}

/// Implementation detail of `#[model]`: the module with the register list a `<x>_regs!` macro appended.
#[doc(hidden)]
#[proc_macro]
pub fn __model(input: TokenStream) -> TokenStream {
    module::callback(input.into()).into()
}

/// The reset kinds of a model (model.md "Reset"): a fieldless enum of one to 64 kinds.
///
/// Implements `sim_periph::model::ResetKind` and `Clone`, `Copy`, `PartialEq`, `Eq`, `PartialOrd`, `Ord`, `Debug`.
#[proc_macro_derive(ResetKind)]
pub fn derive_reset_kind(item: TokenStream) -> TokenStream {
    module::derive_reset_kind(item.into()).into()
}

/// Named ports of a port group (ports.md "Port arrays"): a fieldless enum of one or more ports, whose variant names
/// are the names on the port handles.
///
/// Implements `sim_periph::model::PortIndex` and `Clone`, `Copy`, `PartialEq`, `Eq`, `PartialOrd`, `Ord`, `Debug`.
/// A middleware's position enum derives it too; the model declares the handles of its positions, each a
/// `#[position] pub fn` (memory-access.md "Positions").
#[proc_macro_derive(PortIndex)]
pub fn derive_port_index(item: TokenStream) -> TokenStream {
    module::derive_port_index(item.into()).into()
}
