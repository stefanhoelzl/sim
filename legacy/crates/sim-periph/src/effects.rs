//! What a model reports to the framework besides its ports: trace [`Warning`]s, raised through the
//! [`crate::model::Effects`] of its action (`fx.warn(w)`). The framework takes them after every handler; they are
//! not ports.

/// A trace warning raised by a peripheral.
///
/// Guest behavior the hardware tolerates but the reference manual does not define or forbids (for example, a write
/// to a field that is read-only while the peripheral is enabled). The machine routes warnings to the trace sinks;
/// they never change the simulation. A model raises its own through the [`crate::model::Effects`] of its action
/// ([`crate::model::Effects::warn`]); the register-policy layer in front of the window ([`crate::PolicyLayer`])
/// raises the policy warning of its register window ([`Warning::Unmapped`]) straight into its owner's log, at the
/// access time; a path element raises its own from its Observe handler ([`crate::element::Observe`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Warning {
    /// An access to an offset without a register, read as zero / write ignored (policy `RazWi`).
    Unmapped {
        /// Offset of the access within the peripheral window.
        offset: u32,
    },
    /// The first access to a register of a Default Stub (an unmodeled peripheral, peripheral-model.md "Default
    /// stub"): the register is served as SVD reset-value storage, without its behavior. Raised once per
    /// register.
    Unmodeled {
        /// Offset of the register within the peripheral window.
        offset: u32,
    },
    /// A model-specific warning: a variant of the model's warning enum, converted by `#[derive(ModelWarning)]`
    /// (crate `sim-regs-macro`).
    Model {
        /// The name of the model's warning enum, such as `UsartWarning`.
        model: &'static str,
        /// The name of the variant, such as `BrrWhileEnabled`.
        name: &'static str,
    },
    /// A framework warning: the guest's configuration, such as a mux's selection, closed a cycle of derivations
    /// through polled inputs (ports.md "Wires"). The machine stops the cycle's delivery at its canonical edge, the
    /// net out of the cycle's first output in slot and port order, an output of `model`: that net's receiver keeps
    /// the value it had before.
    DerivationCycle {
        /// The name of the model whose output's net the machine stopped.
        model: &'static str,
    },
}
