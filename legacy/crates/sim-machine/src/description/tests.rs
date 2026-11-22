use super::*;

#[test]
fn memory_blocks_show_what_they_are() {
    let block = MemoryBlock::new(Memory::ram(0x1000));
    assert_eq!(
        format!("{block:?}"),
        "MemoryBlock(Memory { kind: Ram, size: 4096 })"
    );
}

/// A part that is no `#[model]` part (a memory, an interconnect) has no pin port, so no pin maker of any drive type.
#[test]
fn a_part_that_is_no_model_has_no_pin_maker() {
    let kind = TypeId::of::<sim_iface::Drive>();
    let block = MemoryBlock::new(Memory::ram(0x1000));
    assert!(block.0.pin_maker(kind).is_none(), "a memory");
    let matrix = BusMatrix::new();
    assert!(
        InterconnectNode::of::<BusMatrix>(matrix.state())
            .pin_maker(kind)
            .is_none(),
        "an interconnect"
    );
}
