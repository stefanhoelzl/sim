use sim_machine::{
    BuildError, Exit, InputLog, Machine, MachineError, PinError, ReplayError, Snapshot,
    SnapshotError, StopHandle,
};

fn send<T: Send>() {}
fn send_sync<T: Send + Sync>() {}
fn error<T: std::error::Error + Send + Sync + 'static>() {}
fn debug<T: std::fmt::Debug>() {}

fn main() {
    send::<Machine>();
    send_sync::<StopHandle>();
    send_sync::<Snapshot>();
    send_sync::<Exit>();
    send::<InputLog>();
    error::<BuildError>();
    error::<MachineError>();
    error::<SnapshotError>();
    error::<PinError>();
    error::<ReplayError>();
    debug::<Machine>();
    debug::<StopHandle>();
    debug::<Snapshot>();
    debug::<InputLog>();
    debug::<Exit>();
}
