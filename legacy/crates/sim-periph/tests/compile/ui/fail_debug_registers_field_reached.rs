// The guest registers lent apart from a core's instance serve only the debugger's register transfers
// (`DebugTransfer::after_debug_access`): an owner cannot reach them through the field.
use sim_periph::DebugRegisters;
use sim_types::CoreModel;

fn reach<C: CoreModel>(lent: &mut DebugRegisters<C>) -> &mut C::Registers {
    &mut lent.0
}

fn main() {}
