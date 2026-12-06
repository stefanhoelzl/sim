//! `PioStatus`, `DmaStatus`, and the LED's view of the state machines.

use super::fake::{Clock, Event};
use super::{Rig, bch};
use crate::bridge::{Machines, ReadReg};
use fw_protocol::{
    Block, Channel, ChannelState, ChannelStatus, ErrorFlag, Exec, Op, OpResult, PioStatus, SmState,
    SmStatus,
};

#[test]
fn a_pio_status_reports_the_blocks_registers() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    rig.hw.pio_ctrl[1] = 0b1010 | 0xF00;
    let sm_n = |n| fw_protocol::Sm::try_from(n).expect("sm n exists");
    rig.hw.regs = std::vec![
        (ReadReg::PioFlevel(Block::Pio1), 0x1234_5678),
        (ReadReg::PioFdebug(Block::Pio1), 0x0F00_0F00),
        (ReadReg::PioIrq(Block::Pio1), 0x1A5),
        (ReadReg::PioSmAddr(Block::Pio1, sm_n(1)), 0xFF),
        (ReadReg::PioSmAddr(Block::Pio1, sm_n(2)), 7),
        (ReadReg::PioSmExecCtrl(Block::Pio1, sm_n(3)), 1 << 31),
    ];
    let sm = |pc, state, exec| SmStatus { pc, state, exec };
    assert_eq!(
        rig.one(Op::PioStatus { block: Block::Pio1 }),
        OpResult::PioStatus(PioStatus {
            flevel: 0x1234_5678,
            fdebug: 0x0F00_0F00,
            irq: 0xA5,
            sms: [
                sm(0, SmState::Disabled, Exec::Clear),
                sm(31, SmState::Enabled, Exec::Clear),
                sm(7, SmState::Disabled, Exec::Clear),
                sm(0, SmState::Enabled, Exec::Stalled),
            ],
        })
    );
    assert!(
        rig.hw.take().iter().all(|e| matches!(e, Event::Read(_))),
        "only reads"
    );
}

#[test]
fn a_dma_status_reports_each_channels_state_count_and_error_flags() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    rig.hw.channels[2].ctrl = 1 << 30;
    rig.hw.channels[5].ctrl = 1 << 29;
    rig.hw.channels[5].busy_until = Some(u64::MAX);
    rig.hw.channels[5].remaining = 17;
    let channels = [2, 5]
        .map(|n| Channel::try_from(n).expect("channels 2 and 5 exist"))
        .into_iter()
        .collect();
    let status = |n, state, remaining, read_error, write_error| ChannelStatus {
        channel: Channel::try_from(n).expect("channel n exists"),
        state,
        remaining,
        read_error,
        write_error,
    };
    let report = [
        status(2, ChannelState::Idle, 0, ErrorFlag::Set, ErrorFlag::Clear),
        status(5, ChannelState::Busy, 17, ErrorFlag::Clear, ErrorFlag::Set),
    ];
    assert_eq!(
        rig.one(Op::DmaStatus { channels }),
        OpResult::DmaStatus(report.into_iter().collect())
    );
    assert_eq!(
        rig.hw.take(),
        [
            Event::Read(ReadReg::DmaCtrl(bch(2))),
            Event::Read(ReadReg::DmaTransCount(bch(2))),
            Event::Read(ReadReg::DmaCtrl(bch(5))),
            Event::Read(ReadReg::DmaTransCount(bch(5))),
        ]
    );
}

#[test]
fn a_state_machine_runs_when_any_blocks_sm_enable_bit_is_set() {
    assert_eq!(Machines::from_ctrl([0; 3]), Machines::Stopped);
    assert_eq!(
        Machines::from_ctrl([0xFFFF_FFF0; 3]),
        Machines::Stopped,
        "no SM_ENABLE bit"
    );
    assert_eq!(Machines::from_ctrl([0, 0, 1 << 3]), Machines::Running);
}
