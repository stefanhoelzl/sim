//! The build of a machine's interconnects (memory-access.md "Interconnects"): an output to a part outside the
//! description is a build error, and so is an output to a part that answers no access. A memory an output places
//! gets its guest memory at the output's address; an output of another size, or a second output at another address,
//! is a build error.

use sim_cortex_m::{CorePort, CortexM, CortexMSpec};
use sim_machine::{BuildError, BusMatrix, Composite, Machine, Memory, MemoryBlock};
use sim_periph::Freq;
use sim_periph_generic::FixedClock;

/// A master with one port.
#[sim_regs_macro::model]
pub mod dev {
    use sim_periph::middleware::MasterPorts;

    /// The master.
    pub struct Dev {}

    struct Model {}

    impl MasterPorts for Model {
        type Port = ();
    }
}

/// A model without registers.
#[sim_regs_macro::model]
pub mod bare {
    /// The bare model.
    pub struct Bare {}

    struct Model {}
}

use bare::Bare;
use dev::Dev;

/// Where the outputs of the tests lead, and another address.
const AT: u32 = 0x2000_0000;
const OTHER: u32 = 0x3000_0000;

/// A board: a core and a master on a bus matrix, and the part `target` the matrix may lead to.
macro_rules! board {
    ($name:ident, $target:ty) => {
        #[derive(Composite)]
        struct $name {
            cpu: CortexM,
            hclk: FixedClock,
            target: $target,
            dev: Dev,
            matrix: BusMatrix,
        }

        impl $name {
            /// The board with `target`, the core's ports and the master's on the matrix.
            fn new(target: $target) -> Self {
                let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
                let hclk = FixedClock::builder()
                    .freq(Freq::hz(1_000_000).unwrap())
                    .build();
                hclk.clock().to(cpu.processor_clock());
                let (dev, matrix) = (Dev::default(), BusMatrix::new());
                matrix.input(cpu.port(CorePort::CAhb));
                matrix.input(cpu.port(CorePort::SAhb));
                matrix.input(dev.port(()));
                Self {
                    cpu,
                    hclk,
                    target,
                    dev,
                    matrix,
                }
            }
        }
    };
}

board!(BareBoard, Bare);
board!(MemoryBoard, MemoryBlock);

#[test]
fn an_output_to_a_part_outside_the_description_is_unreachable() {
    let board = BareBoard::new(Bare::default());
    let outside = MemoryBlock::new(Memory::ram(0x100));
    board.matrix.output(AT..AT + 0x100).to(&outside);
    let err = Machine::build(&board).err();
    assert!(
        matches!(&err, Some(BuildError::Unreachable { from, part })
            if from == "matrix" && part.contains("MemoryBlock")),
        "{err:?}"
    );
}

#[test]
fn an_output_to_a_model_without_registers_is_unmapped() {
    let board = BareBoard::new(Bare::default());
    board.matrix.output(AT..AT + 4).to(&board.target);
    let err = Machine::build(&board).err();
    assert!(
        matches!(&err, Some(BuildError::Unmapped(name)) if name == "target"),
        "{err:?}"
    );
}

/// A memory that an interconnect output places gets its guest memory over the output's range, and no byte past it.
#[test]
fn a_memory_only_an_output_places_is_in_guest_memory() {
    let board = MemoryBoard::new(MemoryBlock::new(Memory::ram(0x1000)));
    board.matrix.output(AT..AT + 0x1000).to(&board.target);
    let mut m = Machine::build(&board).unwrap();
    assert!(m.write_memory(AT + 0xFFC, &[1, 2, 3, 4]));
    let mut bytes = [0; 4];
    assert!(m.read_memory(AT + 0xFFC, &mut bytes));
    assert_eq!(bytes, [1, 2, 3, 4]);
    assert!(!m.write_memory(AT + 0x1000, &[5]), "past the output");
    assert!(!m.write_memory(AT - 4, &[5]), "before the output");
}

/// A memory's output of another size than the memory is a placement error, and a second output at another address
/// is an alias.
#[test]
fn a_memory_output_of_another_size_or_address_is_a_build_error() {
    let board = MemoryBoard::new(MemoryBlock::new(Memory::ram(0x1000)));
    board.matrix.output(AT..AT + 0x800).to(&board.target);
    let err = Machine::build(&board).err();
    assert!(
        matches!(&err, Some(BuildError::Placement(name)) if name == "target"),
        "another size: {err:?}"
    );
    let board = MemoryBoard::new(MemoryBlock::new(Memory::ram(0x1000)));
    board.matrix.output(AT..AT + 0x1000).to(&board.target);
    board.matrix.output(OTHER..OTHER + 0x1000).to(&board.target);
    let err = Machine::build(&board).err();
    assert!(
        matches!(&err, Some(BuildError::MemoryAlias(name)) if name == "target"),
        "another address: {err:?}"
    );
}
