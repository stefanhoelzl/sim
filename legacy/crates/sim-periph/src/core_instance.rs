//! [`CoreInstance`]: a CPU core as a model in its slot (core-machine.md "Concepts"), with its guest registers
//! beside it (core-machine.md "Registers in place"). The core
//! is a model with ports like any other, so it shares the bookkeeping of [`Instance`] (deliveries,
//! timers, outputs, instants); beyond that the machine needs the core itself for JIT execution, `on_event` and
//! helper calls. [`CoreInstance::with_core`] lends it to a closure: lending touches the core like any handler
//! entry, and when the closure returns, the core's effects are collected and booked through the lent host
//! ([`crate::RegisterHost::after`]), so they cannot be forgotten. Plain models have no such path.
//!
//! The core runs in the instance of its `#[model(core)]` model.
//!
//! The guest registers are not a field of the core model: its read and write methods, timers and input reactions run on
//! the model alone and cannot reach them. The calls that may change them get them as an argument: `on_event`
//! and the helpers in the closure of [`CoreInstance::with_core`], generated code in place
//! ([`CoreInstance::registers_mut`]), and a debugger's register transfer through a [`Halted`] token, which only
//! exists while the core is halted ([`CoreInstance::after_debug_access`], [`DebugRegisters`]).

use std::any::Any;
use std::fmt::{self, Debug};

use serde::{Deserialize, Serialize, Serializer};
use sim_types::{CoreModel, Instant, RunMode};

use crate::instance::InstanceOf;
use crate::model::{Description, Effects, ModelDef};
use crate::state::StateError;
use crate::{Bus, BusHost, Cpu, Env, Host, Instance, RunEnd};

/// A `#[model(core)]` core model in its instance, with its framework state and its guest registers.
///
/// It holds the core's instance,
/// reached as an [`Instance`] of its owner's host family for every rule-preserving operation
/// ([`CoreInstance::instance`], [`CoreInstance::instance_mut`]: a coercion, no type test), the register block
/// beside it, plus the typed views the machine runs the core with (the core, its register block, the core
/// lent for a call). Its snapshot (serde) holds both: the core and the registers.
pub struct CoreInstance<C: ModelDef + CoreModel> {
    instance: InstanceOf<C>,
    registers: DebugRegisters<C>,
}

/// A core's snapshot: the core's part and its guest registers.
///
/// The core's part is its instance's bytes. [`CoreInstance::into_snapshot`] gives it,
/// [`CoreInstance::restore_state`] takes it; it reads back from the serde form of a [`CoreInstance`].
#[derive(Debug, Deserialize)]
#[serde(bound = "")]
pub struct CoreSnapshot<C: CoreModel> {
    /// The core's part: its instance's bytes.
    pub core: Vec<u8>,
    /// Its guest registers.
    pub registers: C::Registers,
}

/// A [`CoreSnapshot`] that [`CoreInstance::check`] read back as the state of a core of model `C`: what
/// [`CoreInstance::restore_state`] takes, so a restore never meets bytes that don't read back.
pub struct CheckedCore<C: CoreModel> {
    core: Vec<u8>,
    registers: C::Registers,
}

impl<C: CoreModel> Debug for CheckedCore<C> {
    /// The size of the core's part; the guest registers are left out.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CheckedCore")
            .field("core", &self.core.len())
            .finish_non_exhaustive()
    }
}

/// The serde form of a [`CoreInstance`] by reference (the fields of [`CoreSnapshot`]).
#[derive(Serialize)]
#[serde(bound = "")]
struct SnapshotRef<'a, C: CoreModel> {
    core: Vec<u8>,
    registers: &'a C::Registers,
}

impl<C: ModelDef + CoreModel> Serialize for CoreInstance<C> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        SnapshotRef::<C> {
            core: self.instance.save_state(),
            registers: self.registers(),
        }
        .serialize(serializer)
    }
}

impl<C: ModelDef + CoreModel> Debug for CoreInstance<C> {
    /// The core's instance; the guest registers are left out.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CoreInstance")
            .field("instance", &self.instance)
            .finish_non_exhaustive()
    }
}

impl<C: ModelDef + CoreModel> CoreInstance<C> {
    /// The `#[model(core)]` model `core` in the slot of `row` as created (its cells at their reset values), nothing
    /// evaluated yet ([`Instance::start`] comes next), its guest registers at their power-on value.
    pub fn of_model(row: sim_types::track::Row, core: C) -> Self {
        Self {
            instance: InstanceOf::new(row, core),
            registers: DebugRegisters(C::Registers::default()),
        }
    }

    /// Restore in place at `now` (as [`Instance::restore_state`]): the core takes the part of `checked`, its guest
    /// registers its registers. Only [`CoreInstance::check`] makes a [`CheckedCore`], so the part reads back.
    pub fn restore_state(&mut self, checked: CheckedCore<C>, now: Instant) {
        let CheckedCore { core, registers } = checked;
        self.instance.restore_state(&core, now);
        self.registers.0 = registers;
    }

    /// `snapshot`, checked to read back as the core's state: what [`CoreInstance::restore_state`] takes. Checking
    /// changes nothing, so an owner checks every part of a snapshot before it restores the first.
    ///
    /// # Errors
    /// What does not read back.
    pub fn check(&mut self, snapshot: &CoreSnapshot<C>) -> Result<CheckedCore<C>, StateError> {
        self.instance.check_state(&snapshot.core)?;
        Ok(CheckedCore {
            core: snapshot.core.clone(),
            registers: snapshot.registers,
        })
    }

    /// The core's part and its guest registers, at a snapshot point; the instance goes.
    pub fn into_snapshot(self) -> CoreSnapshot<C> {
        CoreSnapshot {
            core: self.instance.save_state(),
            registers: self.registers.0,
        }
    }

    /// The core's instance, as an owner with host family `H` drives it.
    pub fn instance<H: Host>(&self) -> &dyn Instance<H> {
        &self.instance
    }

    /// The core's instance, as an owner with host family `H` drives it, mutable.
    pub fn instance_mut<H: Host>(&mut self) -> &mut dyn Instance<H> {
        &mut self.instance
    }

    /// The core's instance and, apart from it, its guest registers for the debugger's register transfers while
    /// the owner drives the instance ([`DebugTransfer`]).
    pub fn lend<H: Host>(&mut self) -> (&mut dyn Instance<H>, &mut DebugRegisters<C>) {
        (&mut self.instance, &mut self.registers)
    }

    /// The core.
    pub fn model(&self) -> &C {
        self.instance.model()
    }

    /// The guest registers (the program counter, privilege and translation inputs the machine reads; tools).
    pub const fn registers(&self) -> &C::Registers {
        &self.registers.0
    }

    /// The guest registers, for generated code working on them in place between handlers (no handler runs:
    /// register stores of translated code are plain state, never read by output views) and the program
    /// counter the machine sets after a run.
    pub const fn registers_mut(&mut self) -> &mut C::Registers {
        &mut self.registers.0
    }

    /// Runs `f` on the core, its effects, its guest registers, and the bus of `env` for one call of the machine
    /// (`on_event`, a helper call of translated code) at [`Env::now`], a handler of its instance: lending touches
    /// the core ([`crate::RegisterHost::touch`]); when `f` returns, the operation of the call closes and the core's
    /// effects (timer requests, outputs, the warnings `f` reports to its [`Effects`]) are collected and booked, as
    /// after a handler. `f`'s result.
    ///
    /// The bus carries the core's own bus accesses during the call (exception stacking, vector fetches), which
    /// reach memory and other slots' windows like any bus master's; the machine reaches the core's own window like
    /// any window, through the [`Instance`].
    #[inline]
    pub fn with_core<B: BusHost, R>(
        &mut self,
        env: &mut Env<'_, B>,
        f: impl FnOnce(&mut C, &mut Effects<'_>, &mut C::Registers, &mut dyn Bus) -> R,
    ) -> R {
        let registers = &mut self.registers.0;
        self.instance
            .lend(env, |core, fx, bus| f(core, fx, registers, bus))
    }

    /// After a debugger access to the core's window (an owner driving the window itself) at [`Env::now`]:
    /// completes the register transfers it requested ([`Cpu::debug_transfer`]) if the core is halted, as a
    /// handler of the core's instance (touched and booked like any handler).
    pub fn after_debug_access<B: BusHost>(&mut self, env: &mut Env<'_, B>)
    where
        C: Cpu,
    {
        transfer(&mut self.instance, &mut self.registers.0, env);
    }

    /// The run ended after `cycles` cycles of instructions, as `end` says ([`Cpu::run_ended`]), at [`Env::now`]:
    /// the core's run bookkeeping, in an operation of its instance. The call doesn't lend (touch) the core, but its
    /// effects are collected and booked through the host of `env` as after a handler: an output that reads what the
    /// hook wrote is evaluated again, and a change of it ends the block.
    pub fn run_ended<B: BusHost>(&mut self, cycles: u64, end: RunEnd, env: &mut Env<'_, B>)
    where
        C: Cpu,
    {
        self.instance.run_ended((cycles, end), env);
    }
}

/// The guest registers of a halted core (core-machine.md "Registers in place").
///
/// What a debugger's register transfer
/// ([`Cpu::debug_transfer`]) works on. Only the core's instance makes one, and only while the core is halted
/// ([`RunMode::Halted`]).
#[derive(Debug)]
pub struct Halted<'a, R>(&'a mut R);

impl<'a, R> Halted<'a, R> {
    /// The guest registers, for the transfer.
    #[must_use]
    pub fn registers(self) -> &'a mut R {
        self.0
    }
}

/// The debugger's register transfers of the core in `core` on `registers` (its own), if it is halted: a handler
/// of the instance at [`Env::now`], so the transfer's changes are collected and booked like any other's. Whether
/// it ran (the core is halted).
fn transfer<C: Cpu + ModelDef, B: BusHost>(
    core: &mut InstanceOf<C>,
    registers: &mut C::Registers,
    env: &mut Env<'_, B>,
) -> bool {
    let halted = core.model().run_mode() == RunMode::Halted;
    if halted {
        core.lend(env, |core, _, _| {
            core.debug_transfer(Halted(&mut *registers));
        });
    }
    halted
}

/// The guest registers of a core in its [`CoreInstance`], lent apart from its instance ([`CoreInstance::lend`]).
///
/// Lent while the owner drives the instance: [`DebugTransfer::after_debug_access`] completes a debugger's register
/// transfers with them (no other access).
pub struct DebugRegisters<C: CoreModel>(C::Registers);

impl<C: CoreModel> Debug for DebugRegisters<C>
where
    C::Registers: Debug,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("DebugRegisters").field(&self.0).finish()
    }
}

/// The debugger's register transfers of a core whose instance is driven elsewhere (as `dyn` [`Instance`]):
/// what an owner calls after every debugger access, with the core's instance.
pub trait DebugTransfer<H: Host>: 'static {
    /// After a debugger access to `core` (the instance lent with these registers) at [`Env::now`]: completes the
    /// register transfers it requested ([`Cpu::debug_transfer`]) if the core is halted, as a handler of `core`.
    /// Whether that handler ran (the core is halted).
    ///
    /// # Panics
    /// If `core` is not the instance these registers were lent with (a core of another type).
    fn after_debug_access(
        &mut self,
        core: &mut dyn Instance<H>,
        env: &mut Env<'_, H::Bus<'_>>,
    ) -> bool;
}

impl<C: Cpu + ModelDef, H: Host> DebugTransfer<H> for DebugRegisters<C> {
    fn after_debug_access(
        &mut self,
        core: &mut dyn Instance<H>,
        env: &mut Env<'_, H::Bus<'_>>,
    ) -> bool {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: debug-registers-lent the owner passes the instance lent with these \
                      registers"
        )]
        let typed: &mut InstanceOf<C> = (core as &mut dyn Any)
            .downcast_mut()
            .expect("the instance lent with these registers");
        transfer(typed, &mut self.0, env)
    }
}

/// What names a core for the machine's typed view of it (`Machine::core`): the description of a `#[model(core)]`
/// model, for which `#[model(core)]` implements it. The core model is the description's
/// ([`Description::Model`]).
#[doc(hidden)]
pub trait CoreType: Description<Model: Cpu> {}

#[cfg(test)]
#[path = "core_instance_tests.rs"]
mod tests;
