# GPIO model test plan

The model tests of the [GPIO requirements](spec.md): each test maps 1:1 onto calls of a `Harness` that holds the
port (`Gpio::of(port)`) at address 0, as in the USART test plan. The plan merges the two planners' test plans
(`archive/extractions/gpio/` at `922dd838`), aligned to the reconciled IDs, fixes
tests that contradicted a resolution, and fills gaps. Expected values come from RM0456 r7, the SVD, and
[pin.md](../../../../legacy/docs/reference/interfaces/pin.md) only. Origin: [A] / [B] / [A+B] / [R]. Targets:
[`tests/gpio/`](../../../../legacy/crates/sim-periph-stm32/tests/gpio/) (GPIO-048 in `pins.rs`) and [`tests/gpio_pins.rs`](../../../../legacy/crates/sim-periph-stm32/tests/gpio_pins.rs) (GPIO-046,
GPIO-047).
Tags: `[stub]` (policy P5). No test is blocked: CONFLICT-GPIO-09 and OPEN-T-GPIO-1 are decided
([conflicts.md](conflicts.md)).

## Fixture
- `poweron(p)`: fresh GPIO of port p (A..I) at t = 0; clock input `clock` driven at 4 MHz (`c` = 250 ns) unless stated;
  `reset` released; TZEN = 0; no external party on any pin. `sysreset()`: `reset` asserted 1 c, then released.
- `w(R, v)` / `r(R)`: 32-bit accesses at the port base; `w8/w16/r8/r16` sub-word; `w_as/r_as(R, attrs)` with attrs in
  {unprivileged, secure, non-secure, dma_master}. `adv(n)`: n cycles of `c`.
- `drive(y)@t`: the model's `pin_drive(y)` output (`Strong(H/L)`, `Weak(H/L)`, `Released`) at t; `hist(y)` its changes.
- `ext(y, d)`: the test core as the external party on the wire of pin y with `Drive` d (`Released` = removed),
  `h.drive(&pin, d)` on the port's pin pair; the wire resolves the model's drive and d per pin.md "Resolution".
- `warn()`: recorded trace warnings (`h.warnings()`, without instants).
- IDR read timing (GPIO-047-idr-sampling-delay, OPEN-T-GPIO-1 decided): in the machine every activity at one time is one instant, and an
  IDR read in the instant of a pin change returns the old value. A read made after a stimulus at the same time, but
  outside `same_instant`, would see the new value. Therefore every IDR read below that
  expects a new pin level is made at least 1 c after the change: `adv(1)` after an `ext(..)`, `adv(2)` after a
  register write that changes the model's own drive (drive applied at t_w + 1 c, GPIO-042-drive-timing). The same-instant case is
  asserted only in gpio_047, with `same_instant`.
- Port I (D-GPIO-3, GPIO-004-reserved-bits): pins 8..15 are reserved in every register; every per-port step below uses values
  within pins 0..7 on port I or expects the masked value.
- Fail on the unimplemented model (reads 0, ignores writes, drives nothing): every test has a non-zero read, a drive
  edge, or an anchor read of a non-zero reset value (MODER of port A, 0xABFF_FFFF).

## Instances, layout, access
- gpio_001_bases [A+B; port I fixed in attempt 2]: for n = 0..8, port base = 0x4202_0000 + 0x400 n:
  `w(base + 0x14, 0x0101 × (n+1))`; reads back at base and at base + 0x1000_0000 as 0x0101 × (n+1) for A..H and as the
  masked 0x0009 for port I (pins 8..15 reserved, GPIO-004-reserved-bits); a BSRR write through the secure alias
  (`w(sec + 0x18, 0x0080)`, pin 7, present on every port) sets ODR bit 7 seen at the non-secure base (A..H:
  0x0101 × (n+1) | 0x80; I: 0x0089); ODR of the other ports stays 0.
- gpio_002_offsets [A+B]: port A: `w(MODER, 0x5555_5555)`, `w(OTYPER, 0xA5)`, `w(OSPEEDR, 0x5555_5555)`, `w(PUPDR,
  0x5555_5555)`, `w(ODR, 0x5A5A)`, `w(AFRL, 0x7654_3210)`, `w(AFRH, 0xFEDC_BA98)`, `w(HSLVR, 0x0F0F)`, `w(LCKR, 0x1)`:
  each reads back at its offset; `w(BSRR, 1)`: ODR = 0x5A5B; `w(BRR, 1)`: ODR = 0x5A5A; after `adv(1)` with all pins
  output (open-drain bits 0, 2, 5, 7 hold ODR 0 → Strong(Low)): `adv(2)` after the last write (drives applied at
  +1 c, IDR shows them 1 c later): `r(0x10)` (IDR) = 0x5A5A.
- gpio_003_subword [A+B]: `w(MODER, 0xFFFF_FFFF)`; `w8(0x02, 0x55)` → MODER 0xFF55_FFFF; `w16(0x00, 0)` → 0xFF55_0000;
  `w8(0x15, 0xA5)` → ODR 0xA500; `w8(0x14, 0x5A)` → 0xA55A; `r16(0x14)` = 0xA55A; `r8(0x15)` = 0xA5. BSRR lanes from
  ODR = 0x00FF: `w8(0x1A, 0x20)` → 0x00DF; `w8(0x19, 0x81)` → 0x81DF; `w16(0x1A, 0x8000)` → 0x01DF; `w8(0x18, 0)` → no
  change.
- gpio_004_reserved_bits [A+B+R]: `w(OTYPER, 0xFFFF_FFFF)` → 0xFFFF; `w(ODR, 0xFFFF_0002)` → 0x0002; `w(HSLVR, 0xFFFF_0004)`
  → 0x0004; `w(ODR, 0xFFFF)`, `w(BRR, 0xFFFF_0002)` → ODR 0xFFFD; `w(LCKR, 0xFFFE_0001)` → 0x0001; MODER all 00, all 16 pins
  `ext(Strong(High))`: `r(IDR)` = 0x0000_FFFF. Port I: `w(MODER, 0xFFFF_FFFF)` → 0x0000_FFFF; `w(ODR, 0xFFFF)` → 0x00FF;
  `w(PUPDR, 0x5555_5555)` → 0x0000_5555.
- gpio_005_access_attributes [A]: `w_as(ODR, 0x10, unprivileged)`; `r_as(ODR, secure)` = 0x10; `w_as(ODR, 0x20, secure)`;
  `r_as(ODR, unprivileged)` = 0x20; `w_as(BSRR, 1, unprivileged non-secure)` → ODR 0x21.
- gpio_006_clock_domain [A+B]: clock at 8 MHz: PA5 output (`w(MODER, 0xABFF_F7FF)`, `adv(2)`); `w(BSRR, 0x20)` at t0:
  `drive(5)` Strong(High) exactly at t0 + 125 ns; clock changed to 1 MHz; `w(BRR, 0x20)` at t1: Strong(Low) exactly at
  t1 + 1 us, still Strong(High) at t1 + 999 ns.

## Reset
- gpio_010_reset_moder [A+B]: per port, dirty write (`reset ^ 1` within the port's mask; port I `0x0000_FFFE`), read back
  (precondition), `sysreset()`: A 0xABFF_FFFF, B 0xFFFF_FEBF, C..H 0xFFFF_FFFF, I 0x0000_FFFF (not 0xFFFF_FFFF).
- gpio_011_reset_ospeedr [A+B]: same pattern: A 0x0C00_0000, B 0x0000_00C0, C..I 0.
- gpio_012_reset_pupdr [A+B]: same pattern: A 0x6400_0000, B 0x0000_0100, C..I 0.
- gpio_013_reset_zero [A+B; port I fixed in attempt 2]: per port: write OTYPER 1, ODR 2, LCKR 1, AFRL 1, HSLVR 1 and read
  each back (precondition); ports A..H also AFRH 1, read back 1; port I: `w(AFRH, 1)` reads 0 (AFRH is pins 8..15,
  all reserved, GPIO-004-reserved-bits: a reserved-bit check, not a precondition); `sysreset()`: all read 0.
- gpio_014_seccfgr_raz_wi [B; replaces A's test that could not fail]: anchor `r(MODER)` = 0xABFF_FFFF; `r(SECCFGR)` = 0;
  `w(SECCFGR, 0xFFFF)`; `r(SECCFGR)` = 0 and `r(MODER)` = 0xABFF_FFFF.
- gpio_015_reset_input [B; reset instant stated in attempt 2]: `w(MODER, 0xABFF_F7FF)`, `w(ODR, 0x20)`, `w(PUPDR,
  0x6400_0400)`, `w(AFRL, 0x0070_0000)`; `adv(2)`: `drive(5)` = Strong(High). Assert `reset` at t_r for 10 c: the
  reset reaction at t_r (`*self = Self::new()`, GPIO-015-reset-input) changes the drive in that instant: `hist(5)` has exactly one
  change in [t_r, t_r + 10 c], at t_r to Released (analog, no pull); `drive(5)@t_r` = Released; after the release
  MODER = 0xABFF_FFFF, ODR = 0, PUPDR = 0x6400_0000, AFRL = 0.

## Configuration registers
- gpio_020_moder_rmw [A+B]: bench sequence from reset: `v = r(MODER)` = 0xABFF_FFFF; `w(MODER, (v & ~(3<<10)) | 1<<10)`;
  `r(MODER)` = 0xABFF_F7FF. Pins 0 and 15, each of the four codes via RMW: exact read-back, other 30 bits unchanged.
- gpio_021_otyper [A+B]: `w(OTYPER, 0x8001)` → 0x8001; `w(OTYPER, 0x0020)` → 0x0020.
- gpio_022_ospeedr_no_effect [A+B]: `w(OSPEEDR, 0x1B1B_1B1B)` → same; PA5 output ODR5 = 1: `drive(5)` = Strong(High) for
  every OSPEED5 code 00..11 (no extra change in `hist(5)`).
- gpio_023_pupdr_storage [A+B]: `w(PUPDR, 0x5555_5555)` → same; `w(PUPDR, 0xAAAA_AAAA)` → same; `w(PUPDR, 0x0000_0C00)`
  → 0x0000_0C00 (code 11 stored).
- gpio_024_afr [A+B]: `w(AFRL, 0x7654_3210)` → same; `w(AFRH, 0xFEDC_BA98)` → same, AFRL unchanged.
- gpio_025_hslvr_no_effect [A+B]: `w(HSLVR, 0x5A5A)` → 0x5A5A; drive of PA5 (output, ODR5 = 1) unchanged.

## Data registers
- gpio_030_odr [A+B]: `w(ODR, 0xFFFF_1234)` → 0x1234; `w(BSRR, 0x0004_0001)` (BR2, BS0) → 0x1231; `w(ODR, 0xA5A5)` →
  0xA5A5.
- gpio_031_bsrr_set [A+B]: for y in 0..15 from ODR = 0: `w(BSRR, 1<<y)` → `1<<y`; `w(BSRR, 0x8001)` from 0x20 → 0x8021.
- gpio_032_bsrr_reset [A+B]: for y in 0..15 from 0xFFFF: `w(BSRR, 1<<(16+y))` → `0xFFFF & ~(1<<y)`.
- gpio_033_bsrr_set_wins [A+B]: from 0: `w(BSRR, 0x0005_0005)` → 0x0005; from 0x00F0: `w(BSRR, 0x00F0_000F)` → 0x000F;
  from 0x20: `w(BSRR, 0x0020_0020)` → 0x20.
- gpio_034_bsrr_zero [A+B]: `w(ODR, 0x55AA)`; `w(BSRR, 0)` → 0x55AA.
- gpio_035_bsrr_one_shot [A+B]: `w(BSRR, 1)` → 1; `w(ODR, 0)` → 0; `w(BSRR, 1)` → 1; `w(ODR, 2)` → 2.
- gpio_036_bsrr_brr_read_zero [A+B]: `w(BSRR, 0x21)`: ODR = 0x21 (anchor), `r(BSRR)` = 0; `w(BRR, 1)`: ODR = 0x20,
  `r(BRR)` = 0.
- gpio_037_brr [A+B]: from 0xFFFF: `w(BRR, 0x0021)` → 0xFFDE; `w(BRR, 0xFFFF_0000)` → 0xFFDE.
- gpio_038_odr_any_mode [B]: PA5 analog (reset): `w(BSRR, 0x20)` → ODR 0x20 and `drive(5)` stays Released; PA5 input
  (`w(MODER, 0xABFF_F3FF)`): `w(BRR, 0x20)` → 0; `w(ODR, 0x20)` → 0x20, drive Released throughout.
- gpio_039_dma_master_write [A]: `w_as(BSRR, 0x20, dma_master)` → ODR 0x20; `w_as(ODR, 1, dma_master)` → 1;
  `w_as(BSRR, 0x0001_0000, dma_master)` → 0; bench S3 pattern: 10 alternating writes 0x20 / 0x0020_0000 with PA5 output
  give 20 drive changes in `hist(5)`, each 1 c after its write.
- gpio_040_idr_read_only [A+B]: MODER = 0, `ext(1, Strong(High))`; `adv(1)`: `r(IDR)` = 0x2; `w(IDR, 0xFFFF)`: still 0x2.

## Pins
- gpio_041_push_pull [A+B]: `w(MODER, 0xABFF_F7FF)` at t0: `drive(5)@t0` = Released, `@(t0 + 1 c)` = Strong(Low);
  `w(BSRR, 0x20)` at t1: Strong(High) at t1 + 1 c; `w(BSRR, 0x0020_0000)`: Strong(Low); `w(ODR, 0x20)`: Strong(High);
  `w(ODR, 0)`: Strong(Low). PA4 (analog) is never Strong. Bench S2 loop for i in 0..8 ends with ODR = 0, Strong(Low).
- gpio_042_write_to_drive_timing [A+B]: PA5 output; `w(BSRR, 0x20)` at t0 and `w(BSRR, 0x0020_0000)` at t0 + 2 c: `hist(5)`
  = [(t0 + 1 c, Strong(High)), (t0 + 3 c, Strong(Low))] exactly. From fresh models, each change appears exactly 1 c after
  the write: MODER analog → output (Released → Strong(Low)); ODR (→ Strong(High)); BRR (→ Strong(Low)); OTYPER push-pull →
  open-drain with ODR5 = 1 (→ Released); PUPDR on an input pin 00 → 01 (Released → Weak(High)).
- gpio_043_open_drain [A+B]: PA5 output, `w(OTYPER, 0x20)`: ODR5 = 0 → Strong(Low); `w(BSRR, 0x20)` → Released; with
  `w(PUPDR, 0x6400_0400)` → Weak(High); `w(BRR, 0x20)` → Strong(Low). With `ext(5, Strong(Low))` and ODR5 = 1: IDR bit 5 = 0
  (not ODR), read at least 2 c after the last write and 1 c after the `ext`.
- gpio_044_non_output_release [A+B]: PA5 output ODR5 = 1 (Strong(High)); `w(MODER, 0xABFF_F3FF)` (input) at t: Released at
  t + 1 c; output again, then `w(MODER, 0xABFF_FFFF)` (analog): Released; output again, then AF (`0xABFF_FBFF`): not
  Strong(High) (Released, no pull).
- gpio_045_pulls [B+A]: PA5 input: PUPDR5 = 01 → Weak(High), 10 → Weak(Low), 00 → Released; analog with 01 → Released,
  with 10 → Weak(Low); `ext(5, Strong(High))` with pull-down, `adv(1)`: IDR bit 5 = 1 (strong wins); reset drives of
  port A from t = 0 (initial outputs of the constructor, GPIO-015-reset-input) and unchanged at t = 0 + 1 c: PA15 Weak(High),
  PA14 Weak(Low), PA13 Weak(High), PA0..12 Released.
- gpio_045_pupdr_reserved_code [R] (CONFLICT-GPIO-09 decided 2026-10-20): PA5 input (`w(MODER, 0xABFF_F3FF)`),
  `w(PUPDR, 0x6400_0400)`, `adv(2)`: `drive(5)` = Weak(High) (anchor); `w(PUPDR, 0x6400_0C00)` at t_w: `drive(5)` =
  Weak(High) at t_w, Released at t_w + 1 c; then `w(PUPDR, 0x6400_0800)` (pull-down), `adv(2)`, `w(MODER,
  0xABFF_FFFF)` (analog) and `w(PUPDR, 0x6400_0C00)` at t_x: Weak(Low) at t_x, Released at t_x + 1 c (no pull in
  analog mode either).
- gpio_046_idr_reads_pin [A+B; read timing stated in attempt 2]: every read below follows the fixture rule (`adv(1)`
  after an `ext`, `adv(2)` after a mode or ODR write). PA3 input: `ext(3, Strong(High))` → bit 3 = 1; `ext(3,
  Strong(Low))` → 0; output push-pull ODR3 = 1, no external → 1; AF with `ext(3, Strong(High))` → 1; analog with
  `ext(3, Strong(High))` → 0. Non-clean: PA3 input, no pull, after a clean High, `ext(3, Released)`: IDR bit 3 = 1 (last
  clean level) and `warn()` has one floating warning for pin 3 for that read; output Strong(High) with `ext(3,
  Strong(Low))` (contention): bit 3 reads the last clean level and a warning is recorded.
- gpio_046 analog, no warning [R] (D-GPIO-7; unit test `a_floating_pin_in_analog_mode_reads_0_and_warns_nothing` in
  `src/gpio/tests.rs`): port C after reset (every pin analog), `ext(2, Strong(High))`, `adv(1)`, `ext(2, Released)`,
  `adv(1)`: `r(IDR)` = 0 and `warn()` is empty; `w(MODER, !(3 << 4))` (PC2 input), `adv(2)`: `r(IDR)` = 1 << 2 (last
  clean level) and `warn()` has one floating warning for pin 2.
- gpio_046_idr_lanes [R] (D-GPIO-7; `tests/gpio_pins.rs`): port C, every pin input without pull and floating but `ext(9, Strong(High))`, `adv(1)`: `r8(IDR + 1)` =
  0x02 and `warn()` has one floating warning for each of pins 8 and 10..15, none for pins 0..7.
- gpio_047_idr_latency [A+B; same-instant read added in attempt 2, OPEN-T-GPIO-1 decided]: PA3 input, `adv(2)`; a read
  at t_e - 1 c gives bit 3 = 0; at t_e, `same_instant(|h| { r(IDR); ext(3, Strong(High)) })` (machine order: the bus
  read in the instant's single pass, the pin net's resolution in the commit after it): that read gives bit 3 = 0 (old value); reads at
  t_e + 1 c and t_e + 2 c give 1; at t_f, `same_instant(|h| { r(IDR); ext(3, Strong(Low)) })`: that read gives 1 (old
  value), and reads from t_f + 1 c give 0.
- gpio_048_idr_after_reset [B+A]: nothing connected, `adv(1)`: port A `r(IDR)` = 0x0000_A000; port B `r(IDR)` = 0x0000_0010
  and one floating warning for PB3, none on port A (D-GPIO-4); ports C..I `r(IDR)` = 0 with anchor `r(MODER)` =
  0xFFFF_FFFF (port I 0x0000_FFFF); port A with `ext(0,
  Strong(High))` (PA0 analog): bit 0 = 0.

## Stub behavior
All tests of this section are `[stub]`.

- gpio_060_af_output [stub][A+B]: fixture peripheral output on PA9 AF7 = Strong(Low); `w(AFRH, 0x70)`, PA9 MODE = 10:
  `drive(9)` = Strong(Low) from +1 c; fixture → High: Strong(High); `w(AFRH, 0)`: not driven by the fixture.
- gpio_061_af_input [stub][B]: PA10 AF7, MODE 10: `ext(10, Strong(Low))` → fixture input Low; High → High; AF0: not
  delivered.
- gpio_062_lock_sequence [stub][A+B]: `w(LCKR, 0x0001_0021)`, `w(LCKR, 0x0000_0021)`, `w(LCKR, 0x0001_0021)`;
  `r(LCKR)` = 0x0001_0021.
- gpio_063_lock_persists [stub][B]: after the sequence `w(LCKR, 0)`: still 0x0001_0021; `sysreset()`: 0.
- gpio_064_locked_bits_frozen [stub][A+B]: lock pins 0 and 5 (port C): `w(MODER, 0)` → 0x0000_0C03; OTYPER bit 5, OSPEEDR
  [11:10], PUPDR [11:10], AFRL [23:20], HSLVR bit 5 ignore writes; pin 4 fields writable.
- gpio_065_lock_abort [stub][A+B]: `w(LCKR, 0x0001_0020)`, `w(LCKR, 0x0000_0021)`, `w(LCKR, 0x0001_0020)`: LCKK = 0 and MODE5
  writable; same with the middle step as a half-word write: LCKK = 0.
- gpio_066_seccfgr_tzen1 [stub][B]: board TZEN = 1: secure `r(SECCFGR)`: A..H 0x0000_FFFF, I 0x0000_00FF; non-secure
  `w(SECCFGR, 0)` ignored; secure `w(SECCFGR, 0)` → 0.
- gpio_067_secure_pins [stub][B]: TZEN = 1, SEC5 = 1: non-secure `r(MODER) >> 10 & 3` = 0; non-secure `w(MODER, ~0)` leaves
  MODE5; non-secure `w(BSRR, 0x20)` leaves ODR5; no bus error.
- gpio_068_exti_analog [stub][A]: PC0 with `ext(0, Strong(High))`: input mode → EXTI-side digital input of pin 0 = 1;
  analog mode → 0.

## Coverage
Requirements: 46 (GPIO-001-port-windows..GPIO-006-clock-timing, GPIO-010-moder-reset..GPIO-015-reset-input, GPIO-020-moder-storage..GPIO-025-hslvr-storage, GPIO-030-odr-readback..GPIO-040-idr-read-only, GPIO-041-push-pull-drive..GPIO-048-idr-idle-value `in` = 37; 060..068 `stub` = 9). Tests: 47
(one test per requirement, plus gpio_045_pupdr_reserved_code for CONFLICT-GPIO-09); none without a requirement. Every
test fails on the unimplemented model (gpio_014 and gpio_048 port C via anchor reads).
