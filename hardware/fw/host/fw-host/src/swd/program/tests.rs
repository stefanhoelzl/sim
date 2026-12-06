use super::*;
use crate::swd::pio::{Form, Mov, OutTo, SetTo, When, bare, listing, side};

#[test]
fn the_program_fills_32_slots_from_slot_0_and_wraps_from_slot_27_to_the_answer() {
    let program = program();
    assert_eq!(program.code.len(), 32, "every slot");
    assert_eq!(
        program.origin, None,
        "out pc targets are absolute: the driver loads it at slot 0"
    );
    assert_eq!(
        (program.wrap.target, program.wrap.source),
        (ANSWER, WRAP_TOP)
    );
    assert!(program.side_set.optional());
    assert_eq!(
        program.side_set.bits(),
        2,
        "one side-set pin and the enable"
    );
}

#[test]
fn the_interpreters_listing_encodes_to_the_assembled_words() {
    let words = listing()
        .iter()
        .map(|instr| instr.encode())
        .collect::<Vec<_>>();
    assert_eq!(words, program().code.as_slice());
}

#[test]
fn the_slots_that_packets_jump_to_hold_their_first_instructions() {
    let listing = listing();
    assert_eq!(
        listing[usize::from(LEVELS)],
        bare(Form::Out(OutTo::Pindirs, 27))
    );
    assert_eq!(
        listing[usize::from(ENTRY)],
        side(Form::Out(OutTo::Pc, 5), false, 0)
    );
    assert_eq!(
        listing[usize::from(TRANSFER)],
        bare(Form::Set(SetTo::Pindirs, 1))
    );
    assert_eq!(
        listing[usize::from(WRITE_TURN)],
        side(Form::Mov(Mov::Nop), true, 1)
    );
    assert_eq!(listing[usize::from(DATA)], bare(Form::Out(OutTo::X, 13)));
    assert_eq!(
        listing[usize::from(IDLE)],
        bare(Form::Set(SetTo::Pindirs, 1))
    );
}

#[test]
fn the_answer_falls_into_the_entry_and_a_writes_turnaround_into_the_data_phase() {
    let listing = listing();
    assert_eq!(listing[usize::from(ANSWER)], bare(Form::InPins(32)));
    assert_eq!(ANSWER + 1, ENTRY);
    assert_eq!(
        listing[usize::from(WRITE_TURN) + 1],
        side(Form::Set(SetTo::Pindirs, 1), false, 0)
    );
    assert_eq!(WRITE_TURN + 2, DATA);
    assert_eq!(
        listing[usize::from(IDLE) + 1],
        bare(Form::Out(OutTo::X, 27)),
        "an idle packet drives SWDIO, then takes its count"
    );
}

#[test]
fn forced_instructions_encode_as_the_datasheet_tables_give() {
    let forced = [
        (NOP_HIGH, side(Form::Mov(Mov::Nop), true, 0)),
        (NOP_LOW, side(Form::Mov(Mov::Nop), false, 0)),
        (MOV_PINS_NULL, bare(Form::Mov(Mov::PinsNull))),
        (MOV_PINDIRS_NULL, bare(Form::Mov(Mov::PindirsNull))),
        (MOV_ISR_NULL, bare(Form::Mov(Mov::IsrNull))),
        (SET_PINS_LOW, bare(Form::Set(SetTo::Pins, 0))),
        (SET_PINDIRS_OUT, bare(Form::Set(SetTo::Pindirs, 1))),
        (JMP_ENTRY, bare(Form::Jmp(When::Always, ENTRY))),
        (SET_Y_OK, bare(Form::Set(SetTo::Y, 4))),
        (set_low(false), side(Form::Set(SetTo::Pins, 0), false, 0)),
        (set_low(true), side(Form::Set(SetTo::Pins, 1), false, 0)),
    ];
    for (word, instr) in forced {
        assert_eq!(word, instr.encode(), "{instr:?}");
    }
    assert_eq!(
        (NOP_HIGH, NOP_LOW, MOV_PINDIRS_NULL),
        (0xB842, 0xB042, 0xA063)
    );
    assert_eq!(
        mov(MovDestination::X, MovOperation::BitReverse, MovSource::ISR),
        bare(Form::Mov(Mov::XReversedIsr)).encode()
    );
}

#[test]
fn pinctrl_moves_only_set_base() {
    assert_eq!(pinctrl(Pin::MIN), 0x4468_C011);
    assert_eq!(pinctrl(Pin::new::<31>()) ^ pinctrl(Pin::MIN), 31 << 5);
}

#[test]
fn register_values_follow_the_datasheet_tables() {
    // EXECCTRL: SIDE_EN (30), WRAP_TOP 27 (16:12), WRAP_BOTTOM 1 (11:7).
    assert_eq!(EXECCTRL, 0x4001_B080);
    // SHIFTCTRL: OUT_SHIFTDIR (19), IN_SHIFTDIR (18), AUTOPULL (17), AUTOPUSH (16); thresholds 0 for 32.
    assert_eq!(SHIFTCTRL, 0x000F_0000);
    // PINCTRL: SIDESET_COUNT 2 (31:29), SET_COUNT 1 (28:26), OUT_COUNT 6 (25:20), IN_BASE 17 (19:15),
    // SIDESET_BASE 16 (14:10), SET_BASE 17 (9:5), OUT_BASE 17 (4:0).
    assert_eq!(PINCTRL, 0x4468_C231);
    assert_eq!(PINCTRL_SETUP, 0x4468_C211, "SET_BASE 16");
    // CTRL: SM_ENABLE (3:0), SM_RESTART (7:4).
    assert_eq!(
        (ctrl_run(0), ctrl_run(3), ctrl_restart(0), ctrl_restart(2)),
        (1, 8, 0x10, 0x40)
    );
    assert_eq!(CTRL_STOP, 0);
}

#[test]
fn the_setup_writes_the_registers_before_any_forced_instruction() {
    let divider = Divider::new(1000).expect("1000 kHz is a divider");
    assert_eq!(
        setup(divider, 1),
        [
            Write::Reg(Reg::ClkDiv, vec![36 << 16]),
            Write::Reg(Reg::ExecCtrl, vec![EXECCTRL]),
            Write::Reg(Reg::ShiftCtrl, vec![SHIFTCTRL]),
            Write::Reg(Reg::PinCtrl, vec![PINCTRL]),
            Write::Forced(vec![MOV_PINS_NULL, MOV_PINDIRS_NULL], Pacing::Now),
            Write::Reg(Reg::PinCtrl, vec![PINCTRL_SETUP]),
            Write::Forced(vec![SET_PINS_LOW, SET_PINDIRS_OUT], Pacing::Now),
            Write::Reg(Reg::PinCtrl, vec![PINCTRL]),
            Write::Reg(Reg::ShiftCtrl, vec![SHIFTCTRL | 1 << 31, SHIFTCTRL]),
            Write::Reg(Reg::Ctrl, vec![0x20]),
            Write::Forced(vec![JMP_ENTRY, SET_Y_OK], Pacing::Now),
        ]
    );
}

#[test]
fn the_divider_rounds_to_the_next_slower_clock_and_refuses_below_2_khz() {
    assert_eq!(Divider::new(0), None);
    assert_eq!(
        Divider::new(1),
        None,
        "a half bit would be 36000 x 2 system clocks, past a u16"
    );
    let slowest = Divider::new(2).expect("2 kHz is a divider");
    assert_eq!(
        (slowest, slowest.khz(), slowest.half_bit()),
        (Divider(18_000), 2, 36_000)
    );
    assert_eq!(Divider::new(1000).map(Divider::khz), Some(1000));
    assert_eq!(Divider::new(1000).map(Divider::clkdiv), Some(36 << 16));
    let ten = Divider::new(10_000).expect("10000 kHz is a divider");
    assert_eq!(
        (ten, ten.khz()),
        (Divider(4), 9000),
        "36000 / 10000 rounds up to 4"
    );
    assert_eq!(Divider::new(36_000), Some(Divider(1)));
    assert_eq!(Divider::new(36_001).map(Divider::khz), Some(36_000));
}

#[test]
fn a_batch_runs_within_250_ms_at_its_clock() {
    // 2000 PIO cycles at 125 us a cycle take 250 ms: 10 writes of 196 cycles.
    assert_eq!(
        Divider::new(2).expect("2 kHz is a divider").batch_cycles(),
        2000
    );
    assert_eq!(
        Divider::SLOWEST,
        Divider::new(2).expect("2 kHz is a divider")
    );
    assert_eq!(
        Divider::new(1000)
            .expect("1000 kHz is a divider")
            .batch_cycles(),
        1_000_000
    );
    assert_eq!(
        Divider::new(36_000)
            .expect("36000 kHz is a divider")
            .batch_cycles(),
        36_000_000
    );
}

#[test]
fn a_sequence_drives_swdio_clocks_each_bit_from_bit_0_and_jumps_to_the_entry() {
    assert_eq!(
        sequence(SequenceLen::try_from(1).expect("1 is a sequence length"), 1),
        [SET_PINDIRS_OUT, set_low(true), NOP_HIGH, JMP_ENTRY]
    );
    let bits = 0x8000_0001_u64 | 0x1234 << 40;
    let words = sequence(
        SequenceLen::try_from(32).expect("32 is a sequence length"),
        bits,
    );
    assert_eq!(words.len(), 2 + 2 * 32);
    assert_eq!(words[1..3], [set_low(true), NOP_HIGH]);
    assert_eq!(words[3..5], [set_low(false), NOP_HIGH]);
    assert_eq!(
        words[63..65],
        [set_low(true), NOP_HIGH],
        "bit 31; bits from 32 on stay out"
    );
    let all = sequence(
        SequenceLen::try_from(64).expect("64 is a sequence length"),
        u64::MAX << 63,
    );
    assert_eq!(all.len(), 130);
    assert_eq!(all[127..], [set_low(true), NOP_HIGH, JMP_ENTRY], "bit 63");
    assert!(
        all[1..127]
            .iter()
            .step_by(2)
            .all(|&word| word == set_low(false))
    );
}

#[test]
fn the_resume_and_the_restart_end_at_the_entry() {
    assert_eq!(resume(), [NOP_HIGH, NOP_LOW, MOV_ISR_NULL, JMP_ENTRY]);
    assert_eq!(restart(), [JMP_ENTRY, SET_Y_OK]);
    assert_eq!(ctrl(5), Write::Reg(Reg::Ctrl, vec![5]));
    assert_eq!(
        flush(),
        Write::Reg(Reg::ShiftCtrl, vec![0x800F_0000, SHIFTCTRL])
    );
}

#[test]
fn a_sequence_is_1_to_64_bits_long() {
    for len in [1, 2, 63, 64] {
        assert_eq!(SequenceLen::try_from(len), Ok(SequenceLen(len)));
    }
    for len in [0, 65, u8::MAX] {
        assert_eq!(SequenceLen::try_from(len), Err(OutOfRange), "{len}");
    }
}
