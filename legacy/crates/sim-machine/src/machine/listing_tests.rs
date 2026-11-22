use sim_cortex_m::{CorePort, CortexM, CortexMSpec};
use sim_periph::Freq;
use sim_periph_generic::FixedClock;
use std::any::type_name;

use super::*;
use crate::{BusMatrix, Composite, Memory, MemoryBlock};

/// The register list of [`One`]: one register.
macro_rules! one_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            DATA @ 0x0 reset 0x0 { V @ 0:8 rw; }
        } }
    };
}

/// A model with one plain register.
#[sim_regs_macro::model(regs = one_regs)]
pub mod one {
    /// The model's description.
    pub struct One {}

    struct Model {}
}

use one::One;

/// The size of each window of [`One`].
const KIB: u32 = 0x400;

fn listing(m: &Machine) -> Vec<(String, &'static str, Vec<WindowInfo>)> {
    m.parts()
        .map(|p| (p.name.to_owned(), p.model, p.windows().collect()))
        .collect()
}

#[test]
fn the_listing_has_every_part_in_description_order_with_its_type_and_windows() {
    let m = Machine::build(&on_matrix()).unwrap();
    let all = listing(&m);
    let names: Vec<&str> = all.iter().map(|(n, ..)| n.as_str()).collect();
    assert_eq!(
        names,
        ["cpu", "hclk", "late", "early"],
        "core first, field order"
    );
    assert_eq!(all[0].1, type_name::<CortexM>());
    assert_eq!(all[1].1, type_name::<FixedClock>());
    assert_eq!(all[2].1, type_name::<One>());
    let w = |base| WindowInfo { base, size: KIB };
    assert_eq!(all[1].2, [], "a part without a window");
    assert_eq!(all[2].2, [w(0x4000_8000)], "a part with one window");
    assert_eq!(
        all[3].2,
        [w(0x4000_0000), w(0x4000_4000)],
        "a part with several windows, by base"
    );
}

#[test]
fn every_listed_name_is_one_find_takes() {
    let m = Machine::build(&on_matrix()).unwrap();
    let ones: Vec<_> = m
        .parts()
        .filter(|p| p.model == type_name::<One>())
        .collect();
    assert_eq!(ones.len(), 2);
    for p in ones {
        assert!(m.find::<One>(p.name).is_some(), "{}", p.name);
    }
    let text = format!("{:?}", m.parts().nth(2).unwrap());
    assert!(
        text.contains("\"late\"") && text.contains("base: 1073774592"),
        "{text}"
    );
}

#[test]
fn a_model_part_lists_as_its_description() {
    let m = Machine::build(&on_matrix()).unwrap();
    let model = |name: &str| m.parts().find(|p| p.name == name).unwrap().model;
    assert_eq!(model("cpu"), type_name::<CortexM>(), "the core");
    assert_ne!(model("cpu"), type_name::<<CortexM as Description>::Model>());
    assert_eq!(model("late"), type_name::<One>(), "a `#[model]` part");
    assert_ne!(model("late"), type_name::<<One as Description>::Model>());
}

/// The snapshot's fingerprint keeps the slots' names and the types the listing gives them: a snapshot restores into
/// the same build.
#[test]
fn a_snapshot_of_a_machine_with_model_parts_restores_into_the_same_build() {
    let m = Machine::build(&on_matrix()).unwrap();
    let snapshot = m.snapshot().unwrap();
    let print = serde_json::to_value(&snapshot).unwrap()["fingerprint"].clone();
    let listed: Vec<String> = m
        .parts()
        .map(|p| format!("{}: {}", p.name, p.model))
        .collect();
    let slots = print.as_array().unwrap().iter().take(listed.len());
    assert_eq!(
        slots.map(|s| s.as_str().unwrap()).collect::<Vec<_>>(),
        listed
    );
    let mut again = Machine::build(&on_matrix()).unwrap();
    again.restore(&snapshot).unwrap();
}

/// `part_of` names the part of a master's slot, whatever the port's index; the debugger's port, a slot the machine
/// lacks, and the placeholder of an unissued request have none (`OD4-22`).
#[test]
fn a_master_port_names_the_part_of_its_slot_or_none() {
    use sim_periph::MasterId;
    use sim_periph::access::Request;
    let m = Machine::build(&on_matrix()).unwrap();
    let port = |slot, index| MasterPort::from(MasterId::with_port(slot, index));
    assert_eq!(m.part_of(port(0, 0)), Some("cpu"));
    assert_eq!(m.part_of(port(0, 1)), Some("cpu"), "the core's second port");
    assert_eq!(m.part_of(port(3, 0)), Some("early"));
    assert_eq!(m.part_of(port(4, 0)), None, "a slot this machine lacks");
    let debugger = MasterPort::from(crate::system::DEBUGGER.master);
    assert_eq!(m.part_of(debugger), None, "the debugger's port");
    assert_eq!(
        m.part_of(Request::read(0).master()),
        None,
        "the placeholder"
    );
}

/// The core, a clock (no window), flash, a model with one window, a model with a window and an alias below it, and a
/// bus matrix that attaches the core's two ports.
#[derive(Composite)]
struct OnMatrix {
    hclk: FixedClock,
    cpu: CortexM,
    flash: MemoryBlock,
    late: One,
    early: One,
    matrix: BusMatrix,
}

/// [`OnMatrix`]: both ports reach flash and `early` at two windows (an alias), S-AHB alone reaches `late`.
fn on_matrix() -> OnMatrix {
    let hclk = FixedClock::builder()
        .freq(Freq::hz(1_000_000).unwrap())
        .build();
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    hclk.clock().to(cpu.processor_clock());
    let flash = MemoryBlock::new(Memory::flash(0x1000));
    let (late, early) = (One::default(), One::default());
    let matrix = BusMatrix::new();
    matrix.input(cpu.port(CorePort::CAhb));
    let s_ahb = matrix.input(cpu.port(CorePort::SAhb));
    matrix.output(0x0800_0000..0x0800_1000).to(&flash);
    matrix
        .output(0x4000_8000..0x4000_8400)
        .to(&late)
        .from([s_ahb]);
    matrix.output(0x4000_4000..0x4000_4400).to(&early);
    matrix.output(0x4000_0000..0x4000_0400).to(&early);
    OnMatrix {
        hclk,
        cpu,
        flash,
        late,
        early,
        matrix,
    }
}

/// A window an interconnect output places lists as the core's ports reach it: once, even where both ports reach it,
/// by base among the part's other windows; the core's own window comes from the CPU's address table, and a memory
/// lists as no part's window.
#[test]
fn the_windows_of_the_core_s_ports_list_once_by_base() {
    let m = Machine::build(&on_matrix()).unwrap();
    let all = listing(&m);
    let w = |base| WindowInfo { base, size: KIB };
    let names: Vec<&str> = all.iter().map(|(n, ..)| n.as_str()).collect();
    assert_eq!(names, ["cpu", "hclk", "late", "early"]);
    assert_eq!(
        all[0].2,
        [WindowInfo {
            base: CortexM::BASE,
            size: CortexM::SIZE
        }],
        "the core's own window"
    );
    assert_eq!(all[1].2, [], "a part without a window");
    assert_eq!(all[2].2, [w(0x4000_8000)], "S-AHB's output");
    assert_eq!(
        all[3].2,
        [w(0x4000_0000), w(0x4000_4000)],
        "both ports reach each, listed once, by base"
    );
}
