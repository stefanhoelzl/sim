//! `BenchDma`'s 2D unit: its hand-worked cases (specs/architecture/bench-dma.md, "`BenchDma`'s 2D unit"), a test each,
//! in the table's order and with its values; then what the table leaves out, the C model's cases beyond it
//! (`tools/bench/peripherals/test_dma_2d.c`) among them.

use super::cases::Op::{H, L, M, R, S, W};
use super::cases::{END, Op, RAM, REFUSED, check, check_refused, counts, register, start_at};
use crate::DmaEvents;

const CTRL2D: u32 = 0xB100;
const STATUS2D: u32 = 0xB104;
const AREA: u32 = 0xB108;
const FGADDR: u32 = 0xB10C;
const FGOFF: u32 = 0xB110;
const BGADDR: u32 = 0xB114;
const BGOFF: u32 = 0xB118;
const OUTADDR: u32 = 0xB11C;
const OUTOFF: u32 = 0xB120;
const COLOR: u32 = 0xB124;
const ALPHA: u32 = 0xB128;

/// One pixel, from `FGADDR` at the RAM's start, unused by some modes, to 0x100, with `ctrl` at 0.
const fn pixel(ctrl: u32) -> [Op; 4] {
    [
        W(0, FGADDR, RAM),
        W(0, OUTADDR, RAM + 0x100),
        W(0, AREA, 0x1_0001),
        W(0, CTRL2D, ctrl),
    ]
}

/// A blend in RGB565 of the pixel `fg` at 0 over `bg` at 0x100, in place, `ALPHA` `alpha`; the pixel at 5 and at 6.
fn blended(name: &str, (fg, bg, alpha): (u32, u32, u32), want: u32) {
    check(
        name,
        &[
            &[S(0, 0, fg), S(0, 0x100, bg)],
            &[W(0, ALPHA, alpha), W(0, BGADDR, RAM + 0x100)],
            &pixel(0x621),
            &[H(5, 0x100, bg), H(6, 0x100, want)],
        ],
    );
}

#[test]
fn a_fill_of_2_x_2() {
    let ops = [
        W(0, OUTADDR, RAM + 0x100),
        W(0, OUTOFF, 1),
        W(0, AREA, 0x2_0002),
        W(0, COLOR, 0xF800),
        W(0, CTRL2D, 0x403),
        R(7, CTRL2D, 0x403),
        H(7, 0x108, 0),
        R(8, CTRL2D, 0x402),
        R(8, STATUS2D, 1),
        L(8, 0x100),
        H(8, 0x100, 0xF800),
        H(8, 0x102, 0xF800),
        H(8, 0x104, 0),
        H(8, 0x106, 0xF800),
        H(8, 0x108, 0xF800),
    ];
    check("a fill of 2 x 2", &[&ops]);
}

#[test]
fn a_copy_to_rgb565() {
    check(
        "a copy to RGB565",
        &[
            &[S(0, 0, 0xFF12_3456)],
            &pixel(0x411),
            &[H(4, 0x100, 0x11AA)],
        ],
    );
}

#[test]
fn rgb565_into_argb8888() {
    check(
        "RGB565 into ARGB8888",
        &[&pixel(0x111), &[R(0, STATUS2D, 2), R(0, CTRL2D, 0x110)]],
    );
}

/// Rounded to the nearest it would be 0x7AD8.
#[test]
fn a_blend_in_place() {
    blended("a blend in place", (0x8033_6699, 0xC25C, 0xFF), 0x7AB7);
}

/// The factor is 0x40.
#[test]
fn a_blend_with_alpha() {
    blended("a blend with ALPHA", (0x80FF_8040, 0x07E0, 0x80), 0x46E2);
}

/// The factor is 95; rounded to the nearest it would be 96.
#[test]
fn the_product_of_the_alphas() {
    check(
        "the product of the alphas",
        &[
            &[S(0, 0, 0xC0FF_0000)],
            &[W(0, ALPHA, 0x7F), W(0, BGADDR, RAM + 0x100)],
            &pixel(0x21),
            &[M(6, 0x100, 0xFF5F_0000)],
        ],
    );
}

#[test]
fn alpha_0() {
    blended("alpha 0", (0x0012_3456, 0xABCD, 0xFF), 0xABCD);
}

#[test]
fn a_constant_over_2_lines_in_place() {
    let ops = [
        S(0, 0x100, 0x1234_07E0),
        S(0, 0x104, 0xFFFF),
        W(0, BGADDR, RAM + 0x100),
        W(0, BGOFF, 1),
        W(0, OUTADDR, RAM + 0x100),
        W(0, OUTOFF, 1),
        W(0, COLOR, 0xFF_8040),
        W(0, ALPHA, 0x80),
        W(0, AREA, 0x1_0002),
        W(0, CTRL2D, 0x633),
        H(3, 0x100, 0x07E0),
        H(4, 0x100, 0x85E4),
        H(8, 0x104, 0xFDF3),
        H(8, 0x102, 0x1234),
    ];
    check("a constant over 2 lines, in place", &[&ops]);
}

#[test]
fn a_foreground_that_mode_3_doesn_t_read() {
    let ops = [
        S(0, 0x100, 0x07E0),
        W(0, FGADDR, RAM + 0x101),
        W(0, BGADDR, RAM + 0x100),
        W(0, OUTADDR, RAM + 0x100),
        W(0, COLOR, 0xFF_8040),
        W(0, ALPHA, 0x80),
        W(0, AREA, 0x1_0001),
        W(0, CTRL2D, 0x633),
        R(4, STATUS2D, 1),
        H(4, 0x100, 0x85E4),
    ];
    check("a foreground that MODE 3 doesn't read", &[&ops]);
}

#[test]
fn a_2d_address_that_isn_t_aligned() {
    let ops = [
        W(0, OUTADDR, RAM + 0x101),
        W(0, AREA, 0x1_0001),
        W(0, CTRL2D, 0x401),
        R(1, STATUS2D, 0),
        R(2, STATUS2D, 2),
    ];
    check("a 2D address that isn't aligned", &[&ops]);
}

/// The step is 1 - 2, -1 pixel.
#[test]
fn lines_that_go_backwards() {
    let ops = [
        W(0, OUTADDR, RAM + 0x104),
        W(0, OUTOFF, 0xFFFF_FFFE),
        W(0, AREA, 0x1_0002),
        W(0, COLOR, 7),
        W(0, CTRL2D, 1),
        M(2, 0x104, 7),
        M(3, 0x100, 0),
        M(4, 0x100, 7),
        R(4, STATUS2D, 1),
    ];
    check("lines that go backwards", &[&ops]);
}

/// `0x8000_0000` pixels of 4 bytes are 0.
#[test]
fn a_step_around_all_the_addresses() {
    let ops = [
        S(0, 0, 0x11),
        S(0, 4, 0x22),
        W(0, FGADDR, RAM),
        W(0, OUTADDR, RAM + 0x100),
        W(0, FGOFF, 0x7FFF_FFFF),
        W(0, AREA, 0x1_0003),
        W(0, CTRL2D, 0x11),
        M(4, 0x100, 0x11),
        M(8, 0x104, 0x11),
        M(12, 0x108, 0x11),
        R(12, STATUS2D, 1),
    ];
    check("a step around all the addresses", &[&ops]);
}

/// The second pixel lies past the RAM's last halfword.
#[test]
fn a_2d_error() {
    let ops = [
        W(0, OUTADDR, RAM + END - 2),
        W(0, AREA, 0x2_0001),
        W(0, CTRL2D, 0x405),
        R(2, STATUS2D, 0),
        R(4, STATUS2D, 2),
        L(4, 0x100),
    ];
    check("a 2D error", &[&ops]);
}

// Beyond the table.

/// 0 each, but `ALPHA`, 0xFF; and each register keeps its bits, `CTRL2D` without `START`.
#[test]
fn reset_and_the_registers_bits() {
    let registers = [
        (CTRL2D, 0),
        (STATUS2D, 0),
        (AREA, 0),
        (FGADDR, 0),
        (FGOFF, 0),
        (BGADDR, 0),
        (BGOFF, 0),
        (OUTADDR, 0),
        (OUTOFF, 0),
        (COLOR, 0),
        (ALPHA, 0xFF),
    ];
    check("reset", &[&registers.map(|(r, v)| R(0, r, v))]);
    let written = |r| 0xFFFF_FF00 | (r & 0xFE);
    let kept = |r| match r {
        CTRL2D => 0x700,
        STATUS2D => 0,
        ALPHA => 0x28,
        _ => written(r),
    };
    check(
        "the registers' bits",
        &[
            &registers.map(|(r, _)| W(0, r, written(r))),
            &registers.map(|(r, _)| R(1, r, kept(r))),
            &[W(1, CTRL2D, 0xFFFF_FFFE), R(1, CTRL2D, 0x736)],
        ],
    );
}

#[test]
fn an_area_with_a_0() {
    let ops = [
        W(0, AREA, 0x1_0000),
        W(0, CTRL2D, 5),
        R(0, STATUS2D, 2),
        R(0, CTRL2D, 4),
        L(0, 0x100),
        W(0, STATUS2D, 2),
        L(0, 0),
        W(0, AREA, 1),
        W(0, CTRL2D, 1),
        R(0, STATUS2D, 2),
    ];
    check("an AREA with a 0", &[&ops]);
}

/// Each input in RGB565 that the mode reads, with an ARGB8888 output, is an error at the start; one that it doesn't
/// read is none.
#[test]
fn an_input_that_would_grow() {
    for (ctrl, status) in [
        (0x301, 0), // a fill reads neither
        (0x111, 2), // a copy, the foreground
        (0x211, 0), // a copy doesn't read the background
        (0x121, 2), // a blend, either
        (0x221, 2), // a blend, either
        (0x131, 0), // a constant's blend doesn't read the foreground
        (0x231, 2), // but the background
        (0x721, 0), // into RGB565 none grows
    ] {
        check(
            &format!("CTRL2D {ctrl:#x}"),
            &[
                &[W(0, BGADDR, RAM + 0x100)],
                &pixel(ctrl),
                &[R(0, STATUS2D, status)],
            ],
        );
    }
}

/// While `START` is 1 only `STATUS2D` takes a write, and nothing stops the operation.
#[test]
fn writes_while_start_is_1() {
    let ops = [
        W(0, OUTADDR, RAM + 0x100),
        W(0, AREA, 0x4_0001),
        W(0, COLOR, 7),
        W(0, CTRL2D, 1),
        W(3, COLOR, 9),
        W(3, CTRL2D, 0),
        W(3, OUTADDR, RAM + 0x200),
        R(3, CTRL2D, 1),
        R(7, STATUS2D, 0),
        R(8, STATUS2D, 1),
        M(8, 0x10C, 7),
        R(8, OUTADDR, RAM + 0x100),
        L(8, 0),
        W(8, STATUS2D, 1),
        R(8, STATUS2D, 0),
    ];
    check("writes while START is 1", &[&ops]);
}

/// The enables of `CTRL2D` raise the line with a flag that is set already.
#[test]
fn an_enable_written_after_the_flag() {
    let ops = [
        L(2, 0),
        W(3, CTRL2D, 4),
        L(3, 0),
        W(3, CTRL2D, 2),
        L(3, 0x100),
        W(3, CTRL2D, 0),
        L(3, 0),
    ];
    check("an enable after the flag", &[&pixel(1), &ops]);
}

/// The same format keeps every bit, the alpha too, and `FGOFF` skips a pixel after each line.
#[test]
fn a_copy_of_argb8888_with_offsets() {
    let ops = [
        S(0, 0, 0x1234_5678),
        S(0, 4, 0xAAAA_AAAA),
        S(0, 8, 0x9ABC_DEF0),
        W(0, FGADDR, RAM),
        W(0, FGOFF, 1),
        W(0, OUTADDR, RAM + 0x100),
        W(0, AREA, 0x1_0002),
        W(0, CTRL2D, 0x11),
        M(4, 0x100, 0x1234_5678),
        M(7, 0x104, 0),
        M(8, 0x104, 0x9ABC_DEF0),
    ];
    check("a copy of ARGB8888 with offsets", &[&ops]);
}

/// A copy of RGB565 keeps its 16 bits.
#[test]
fn a_copy_of_rgb565() {
    check(
        "a copy of RGB565",
        &[
            &[S(0, 0, 0x5A5A_1235)],
            &pixel(0x511),
            &[M(4, 0x100, 0x1235)],
        ],
    );
}

/// R (255 x 128 + 0 x 127) / 255 = 128, G and B of the background 255 x 127 / 255 = 127; opaque.
#[test]
fn a_blend_to_argb8888() {
    check(
        "a blend to ARGB8888",
        &[
            &[S(0, 0, 0x80FF_0000), S(0, 0x200, 0x0000_FFFF)],
            &[W(0, BGADDR, RAM + 0x200)],
            &pixel(0x21),
            &[M(5, 0x100, 0), M(6, 0x100, 0xFF80_7F7F)],
        ],
    );
}

/// An RGB565 foreground counts as opaque, its channels grown by their high bits: over black with `ALPHA` 0xFF it is
/// itself.
#[test]
fn a_blend_of_an_rgb565_foreground() {
    blended_from_rgb565(0xFF, 0x8C51);
    // The factor 0x80 of the channels 140, 138, 140 is 70, 69, 70.
    blended_from_rgb565(0x80, 0x4228);
}

fn blended_from_rgb565(alpha: u32, want: u32) {
    check(
        "a blend of an RGB565 foreground",
        &[
            &[S(0, 0, 0x8C51)],
            &[W(0, ALPHA, alpha), W(0, BGADDR, RAM + 0x100)],
            &pixel(0x721),
            &[H(6, 0x100, want)],
        ],
    );
}

/// The second pixel's write is refused by its target's state: the one before it stays.
#[test]
fn a_refusal_by_state() {
    let ops = [
        W(0, OUTADDR, RAM + REFUSED - 4),
        W(0, AREA, 0x4_0001),
        W(0, COLOR, 7),
        W(0, CTRL2D, 5),
        R(2, STATUS2D, 0),
        R(4, STATUS2D, 2),
        R(4, CTRL2D, 4),
        L(4, 0x100),
        M(4, REFUSED - 4, 7),
    ];
    let bus = check_refused("a refusal by state", &[&ops]);
    assert_eq!(counts(&bus, 4).pixels, 1);
}

/// Memory only, though `BenchPort` would take the word.
#[test]
fn a_2d_address_in_the_window() {
    let ops = [
        W(0, OUTADDR, register(0x3008)),
        W(0, AREA, 0x1_0001),
        W(0, CTRL2D, 1),
        R(2, STATUS2D, 2),
        R(2, 0x3008, 0),
    ];
    check("a 2D address in the window", &[&ops]);
}

/// Each surface that the mode reads is checked, and none that it doesn't read.
#[test]
fn an_unaligned_input() {
    for (register, ctrl, status) in [
        (FGADDR, 0x411, 2),
        (FGADDR, 0x621, 2),
        (FGADDR, 0x401, 1),
        (BGADDR, 0x621, 2),
        (BGADDR, 0x631, 2),
        (BGADDR, 0x411, 1),
        (BGADDR, 0x401, 1),
    ] {
        let ops = [
            W(0, FGADDR, RAM),
            W(0, BGADDR, RAM),
            W(0, register, RAM + 1),
            W(0, OUTADDR, RAM + 0x100),
            W(0, AREA, 0x1_0001),
            W(0, CTRL2D, ctrl),
            R(6, STATUS2D, status),
        ];
        check(&format!("{register:#x} with CTRL2D {ctrl:#x}"), &[&ops]);
    }
}

/// A beat at a pixel's instant comes first: the pixel's 9 stays.
#[test]
fn a_channel_before_the_2d_unit() {
    let ops = [
        W(0, OUTADDR, RAM + 0x100),
        W(0, AREA, 0x2_0001),
        W(0, COLOR, 9),
        W(0, CTRL2D, 1),
        M(4, 0x104, 9),
    ];
    check(
        "a channel before the 2D unit",
        &[
            &[S(0, 0, 5)],
            &start_at(0, 0xB000, 0x401, (RAM, RAM + 0x104, 1)),
            &ops,
        ],
    );
}

#[test]
fn the_counts_of_a_fill() {
    let ops = [
        W(0, OUTADDR, RAM + 0x100),
        W(0, AREA, 0x3_0002),
        W(0, CTRL2D, 0x401),
        R(12, STATUS2D, 1),
    ];
    let bus = check("the counts of a fill", &[&ops]);
    let want = DmaEvents {
        pixels: 6,
        pixel_bytes: 12,
        ..DmaEvents::default()
    };
    assert_eq!(counts(&bus, 12), want);
}
