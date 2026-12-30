//! Programs of FP instructions in each form of the FP operations (specs/planned/floating-point/native-paths.md, "Tests
//! that decide done"): operations of ordinary values and of those at the borders of the guard, in and outside IT blocks,
//! among writes of FPSCR, moves of its flags, and accesses, which the native paths and the soft float end alike, in one
//! run and cut at every cycle. A program is drawn from the numbers of its index, so every run has the same ones.

use sim::FpForm;
use sim_engine::__private::with_fp_form;

use super::fp::{ARITHMETIC, FPCA, UNCONDITIONAL, built, halted, on};
use super::*;

/// The programs of a test, and the halfwords of each, at the least.
const PROGRAMS: u64 = 12;
const LENGTH: usize = 60;

/// VFMS and VFNMA of S0 to S2, whose exact zero valgrind gives the other sign than the CPU does (`any_zero` of the
/// crate's own tests of the paths): under it (`./x memcheck`) a program has VFMA and VFNMS, bit 6 of the word 0, in
/// their place.
const NEGATED: [[u16; 2]; 2] = [[0xEEA0, 0x0AC1], [0xEE90, 0x0AC1]];

/// The numbers of a program, `SplitMix64`'s.
struct Numbers(u64);

impl Numbers {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let z = (self.0 ^ self.0 >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let z = (z ^ z >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
        u32::try_from((z ^ z >> 31) >> 32).expect("32 bits")
    }

    /// One of `items`.
    fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        items[self.next() as usize % items.len()]
    }

    /// The number of S0 to S7.
    fn register(&mut self) -> u16 {
        u16::from(self.next().to_le_bytes()[0] & 7)
    }

    /// An instruction of `words`, of S0 with S1 and S2 or with S1, with other registers of S0 to S7: the words name S1
    /// by N or M, and the conversions of fixed point keep their one register.
    fn arithmetic(&mut self, words: &[[u16; 2]]) -> [u16; 2] {
        let word @ [hw1, hw2] = self.pick(words);
        let replaced =
            NEGATED.contains(&word) && std::env::var_os("SIM_WATCHDOG_MEMCHECK").is_some();
        let hw2 = hw2 & !(u16::from(replaced) << 6);
        let (d, n, m) = (self.register(), self.register(), self.register());
        let three = hw1 & 0x00B0 != 0x00B0;
        let fixed = hw1 & 0x00BA == 0x00BA && hw2 & 0x0040 != 0 && hw2 & 0x000E != 0;
        let hw1 = hw1 & !0x0040 | (d & 1) << 6;
        let hw2 = hw2 | (d >> 1) << 12;
        if three {
            let hw2 = hw2 & !0x00AF | (n & 1) << 7 | (m & 1) << 5 | m >> 1;
            [hw1 | n >> 1, hw2]
        } else if fixed {
            [hw1, hw2]
        } else {
            [hw1, hw2 & !0x002F | (m & 1) << 5 | m >> 1]
        }
    }

    /// The next instruction of a program, with its IT where it is in a block of one.
    fn instruction(&mut self) -> Vec<u16> {
        let (d, m) = (self.register(), self.register());
        let offset = self.register();
        match self.next() % 16 {
            0..=7 => self.arithmetic(&ARITHMETIC).to_vec(),
            8 => self.arithmetic(&UNCONDITIONAL).to_vec(),
            // VMSR FPSCR from R2, R3, or R4.
            9 => vec![0xEEE1, 0x0A10 | self.pick(&[2, 3, 4]) << 12],
            // VMRS APSR_nzcv, FPSCR, or into R5.
            10 => vec![0xEEF1, self.pick(&[0xFA10, 0x5A10])],
            // IT EQ, NE, MI, or GT, and an instruction under it.
            11 | 12 => {
                let it = 0xBF08 | self.pick(&[0, 1, 4, 12]) << 4;
                [&[it][..], &self.arithmetic(&ARITHMETIC)].concat()
            }
            // VMOV Sd, Sm.
            13 => vec![
                0xEEB0 | (d & 1) << 6,
                0x0A40 | (d >> 1) << 12 | (m & 1) << 5 | m >> 1,
            ],
            // VSTR and VLDR Sd, [r1, #4 x offset].
            14 => vec![0xED81 | (d & 1) << 6, 0x0A00 | (d >> 1) << 12 | offset],
            _ => vec![0xED91 | (d & 1) << 6, 0x0A00 | (d >> 1) << 12 | offset],
        }
    }

    /// A value: ordinary in 11 of 16, else a zero, a subnormal number or one next to it, one next to infinity, or one
    /// whose square is next to a border.
    fn value(&mut self) -> u32 {
        let exponent = match self.next() % 16 {
            0 => 0,
            1 => self.next() % 3,
            2 => 253 + self.next() % 3,
            3 => 63 + self.next() % 2,
            4 => 191,
            _ => 120 + self.next() % 16,
        };
        let fraction = if self.next().is_multiple_of(8) {
            0
        } else {
            self.next() & 0x007F_FFFF
        };
        self.next() & 1 << 31 | exponent << 23 | fraction
    }
}

/// The programs from the one of number `first` on end in the form `form` as by the soft float in one run, and cut at
/// every cycle: S0 to S31, FPSCR, the core's state, the memory, and the cycles.
fn check(form: FpForm, first: u64) {
    for index in first..first + PROGRAMS {
        let mut numbers = Numbers(index << 32);
        let mut code = Vec::new();
        while code.len() < LENGTH {
            code.extend(numbers.instruction());
        }
        code.push(BKPT);
        let s = core::array::from_fn(|_| numbers.value());
        // The first FPSCR, which IXC set lets the paths serve, and those that the program writes.
        let fpscr = numbers.pick(&[0, 1 << 4, 1 << 4, 1 << 24 | 1 << 4]);
        let any = numbers.next() & 0xF7C0_009F;
        let build = |form| {
            let mut m = built(&code, &[], |state| {
                on(state);
                state.control = FPCA;
                state.fp.set_fpscr(fpscr);
                state.fp.set_s(s);
                state.r[1..5].copy_from_slice(&[RAM, any, 1 << 4, 1 << 24 | 1 << 4]);
            });
            m.translator = with_fp_form(m.translator, form);
            m
        };
        let (ours, end) = halted(|| build(form));
        // The BKPT at its end: no instruction of it faults.
        let last = CODE + 2 * u32::try_from(code.len() - 1).expect("a short program");
        assert_eq!((end, ours.state().ipsr), (last, 0), "{index}: {code:04x?}");
        let mut soft = build(FpForm::Soft);
        assert_eq!(soft.halt(), end, "{index}: {code:04x?}");
        assert_eq!(ours.state(), soft.state(), "{index}: {code:04x?}");
        assert_eq!(ours.cycles, soft.cycles, "{index}: {code:04x?}");
        assert!(ours.core.bus() == soft.core.bus(), "{index}: {code:04x?}");
    }
}

sim_test_support::test_each!(check; [
    fma = sim::FpForm::Fma, no_fma = sim::FpForm::NoFma, soft = sim::FpForm::Soft
]; [
    first = 0, second = 100, third = 200, fourth = 300, fifth = 400, sixth = 500, seventh = 600, eighth = 700
]);
