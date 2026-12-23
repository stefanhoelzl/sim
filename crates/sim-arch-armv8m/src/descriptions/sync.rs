//! Synchronization: the exclusive loads and stores LDREX(B/H), STREX(B/H), the acquire-release forms LDA(B/H),
//! STL(B/H), LDAEX(B/H), STLEX(B/H), and CLREX. The local monitor is the `exclusive` field, 1 exclusive and 0 open;
//! the Cortex-M33's tags no address, its granule the whole memory, so a store passes after a load of any address or
//! size [100230 r1p0-08 §C.9 p.125]. In a single-core model acquire and release order nothing more than the
//! accesses do; each access is aligned (`MemA`, `MemO`).

#![expect(
    clippy::many_single_char_names,
    reason = "the registers are the pseudocode's d, n, t; the emitter is x"
)]

use sim::Align;
use sim::desc::{Decode, Decoded, RegNotPc, encoding, instruction, x86};
use sim::memory::Width;

use crate::facts::{self, Access, Facts, Monitor, Transfer};
use crate::fields::{Base, Dst, Imm, Register, ShouldBe, Src};
use crate::translate::field;
use crate::translate::{Effects, Emitter, Extend, Offset, Rd};
use crate::{Armv8m, CostClass, Unpredictable};

/// The address `R[n] + imm32` in a scratch register.
fn address(x: &mut Emitter, n: RegNotPc, imm32: u32) -> Rd {
    let base = x.reg(n.into());
    x.address(base, Offset::Imm(imm32.cast_signed()))
}

/// The alignment of every access here, its size's (`MemA[]`, `MemO[]`).
const ALIGN: Align = Align::Natural;

/// The width of a load and whether it is exclusive.
type Shape = (Width, bool);

/// The facts of the access of `transfer` at `R[n] + imm32`, exclusive where it does `monitor` to the monitor.
fn access(transfer: Transfer, (n, imm32): (RegNotPc, u32), monitor: Option<Monitor>) -> Facts {
    let access = Access {
        transfer,
        exclusive: monitor.is_some(),
        align: ALIGN,
        base: facts::Base::Register(n.number()),
        offset: facts::Offset::Immediate(imm32.cast_signed()),
        writeback: false,
        post: false,
    };
    Facts {
        monitor,
        ..Facts::accessing(access)
    }
    .with_stack()
}

/// The effects of a load.
fn memory() -> Effects {
    Effects {
        memory: true,
        ..Effects::default()
    }
}

/// The effects of a store.
fn store() -> Effects {
    Effects {
        writes_memory: true,
        ..memory()
    }
}

/// The arguments of a load: `R[t] = MemA[R[n] + imm32]`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Load {
    t: RegNotPc,
    n: RegNotPc,
    imm32: u32,
}

impl Load {
    /// `t IN {13,15}` or `n` 15 UNPREDICTABLE [DDI0553 rB.z §C2.4.87 p.687, §C2.4.68 p.647].
    fn new(rt: Dst<4>, rn: Base<4>, imm32: u32) -> Decoded<Self> {
        let t = rt.not_sp_or_pc()?;
        Ok(Self {
            t,
            n: rn.not_pc()?,
            imm32,
        })
    }

    /// The aligned load of `width`, then `R[t]`, then the monitor exclusive if `exclusive` (`SetExclusiveMonitors`
    /// [DDI0553 rB.z §E2.1.364 p.2068]).
    fn emit(self, x: &mut Emitter, (width, exclusive): Shape) {
        let a = address(x, self.n, self.imm32);
        let data = x.load(width, Extend::Zero, ALIGN, a);
        x.write(self.t, data);
        if exclusive {
            let monitor = field!(exclusive);
            x86!(x; mov DWORD [r14 + monitor], 1);
        }
    }

    /// The facts of the load of `width`, which sets the monitor if `exclusive`.
    fn facts(self, (width, exclusive): Shape) -> Facts {
        let monitor = exclusive.then_some(Monitor::Set);
        access(Transfer::load(width), (self.n, self.imm32), monitor)
    }
}

/// The arguments of a store: `MemA[R[n] + imm32] = R[t]`, the status into `R[d]` for the exclusive ones.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Store {
    t: RegNotPc,
    n: RegNotPc,
    imm32: u32,
}

impl Store {
    /// `t IN {13,15}` or `n` 15 UNPREDICTABLE [DDI0553 rB.z §C2.4.216 p.896].
    fn new(rt: Src<4>, rn: Base<4>, imm32: u32) -> Decoded<Self> {
        let t = rt.not_sp_or_pc()?;
        Ok(Self {
            t,
            n: rn.not_pc()?,
            imm32,
        })
    }

    /// The aligned store.
    fn emit(self, x: &mut Emitter, width: Width) {
        let a = address(x, self.n, self.imm32);
        let value = x.reg(self.t.into());
        x.store(width, ALIGN, a, value);
    }

    /// The facts of the store of `width`.
    fn facts(self, width: Width) -> Facts {
        access(Transfer::store(width), (self.n, self.imm32), None)
    }
}

/// The arguments of an exclusive store.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Exclusive {
    d: RegNotPc,
    store: Store,
}

impl Exclusive {
    /// `d IN {13,15}` UNPREDICTABLE, and `d` as `n` or `t` the case [`Unpredictable::StatusOverlap`] [DDI0553 rB.z
    /// §C2.4.218 p.898], which the Cortex-M33 executes: the alignment checked first, the registers' values stored,
    /// then the status written [NUCLEO-U575ZI-Q, `DBGMCU_IDCODE` `0x2001_6482`, tests/vectors/results/strex.txt;
    /// hw-oracle feature 4's verification]; the store's registers as [`Store::new`].
    fn new(rd: Dst<4>, rt: Src<4>, rn: Base<4>, imm32: u32) -> Decoded<Self> {
        let d = rd.not_sp_or_pc()?;
        Ok(Self {
            d,
            store: Store::new(rt, rn, imm32)?,
        })
    }

    /// The case of a status register that is the base or the transfer register.
    fn case(self) -> Option<Unpredictable> {
        let Store { t, n, .. } = self.store;
        let overlaps = self.d == t || self.d == n;
        overlaps.then_some(Unpredictable::StatusOverlap)
    }

    /// The facts of the store of `width`, which checks the monitor.
    fn facts(self, width: Width) -> Facts {
        let Store { n, imm32, .. } = self.store;
        access(Transfer::store(width), (n, imm32), Some(Monitor::Check))
    }

    /// `ExclusiveMonitorsPass` [DDI0553 rB.z §E2.1.125 p.1976]: an address that isn't aligned faults UNALIGNED
    /// whatever the monitor, so the store path takes it too and faults there; an aligned one with the monitor
    /// open writes the status 1 and accesses nothing (no MPU validates it); else the store, the status 0, and the
    /// monitor open. Every register write follows the access; the address is a copy of its own where the status is
    /// the base.
    fn emit(self, x: &mut Emitter, width: Width) {
        let Store { t, n, imm32 } = self.store;
        let a = address(x, n, imm32);
        let a = if self.d == n { x.owned(a) } else { a };
        let low = width.bytes().cast_signed() - 1;
        let monitor = field!(exclusive);
        let passes = |x: &mut Emitter| {
            let s = x.scratch();
            let (i, r) = (s.id(), a.id());
            x.clobbers_flags(|f| {
                x86!(f
                    ; mov Rd(i), Rd(r)
                    ; and Rd(i), low
                    ; or Rd(i), DWORD [r14 + monitor]
                );
            });
            s
        };
        let d = self.d;
        let open = passes(x);
        x.if_zero(open, true, |x| status(x, d, 1));
        let stores = passes(x);
        x.if_zero(stores, false, |x| {
            let value = x.reg(t.into());
            x.store(width, ALIGN, a, value);
            status(x, d, 0);
            x86!(x; mov DWORD [r14 + monitor], 0);
        });
    }
}

/// `R[d] = status`.
fn status(x: &mut Emitter, d: RegNotPc, status: i32) {
    let s = x.scratch();
    x86!(x; mov Rd(s.id()), status);
    x.write(d, s);
    x.free(s);
}

/// The loads: each struct, its title, its encoding's `op` (hw2\[7:4\]), its width, whether it is exclusive, and its
/// class.
macro_rules! loads {
    ($($ty:ident, $doc:tt, $op:tt, $width:ident, $exclusive:tt, $class:ident;)*) => {
        $(
            #[derive(Clone, Copy, Debug)]
            pub(crate) struct $ty(Load);

            #[doc = $doc]
            #[instruction(isa = Armv8m)]
            impl $ty {
                fn emit(&self, x: &mut Emitter<'_>) {
                    self.0.emit(x, (Width::$width, $exclusive));
                }

                fn facts(&self) -> Facts {
                    self.0.facts((Width::$width, $exclusive))
                }

                fn effects(&self) -> Effects {
                    memory()
                }

                fn cost(&self) -> CostClass {
                    CostClass::$class
                }

                #[encoding(0b111010001101, Rn: Base<4>[4], Rt: Dst<4>[4], z1: ShouldBe<0b1111>[4], $op, z2: ShouldBe<0b1111>[4])]
                fn t1(Rn: Base<4>, Rt: Dst<4>, z1: ShouldBe<0b1111>, z2: ShouldBe<0b1111>) -> Decoded<Self> {
                    let _ = (z1, z2);
                    Load::new(Rt, Rn, 0).map(Self)
                }
            }
        )*
    };
}

loads! {
    Ldrexb, "LDREXB [DDI0553 rB.z §C2.4.88 p.688]", 0b0100, W8, true, LoadExclusive;
    Ldrexh, "LDREXH [DDI0553 rB.z §C2.4.89 p.689]", 0b0101, W16, true, LoadExclusive;
    Lda, "LDA [DDI0553 rB.z §C2.4.68 p.647]", 0b1010, W32, false, Load;
    Ldab, "LDAB [DDI0553 rB.z §C2.4.69 p.648]", 0b1000, W8, false, Load;
    Ldah, "LDAH [DDI0553 rB.z §C2.4.73 p.652]", 0b1001, W16, false, Load;
    Ldaex, "LDAEX [DDI0553 rB.z §C2.4.70 p.649]", 0b1110, W32, true, LoadExclusive;
    Ldaexb, "LDAEXB [DDI0553 rB.z §C2.4.71 p.650]", 0b1100, W8, true, LoadExclusive;
    Ldaexh, "LDAEXH [DDI0553 rB.z §C2.4.72 p.651]", 0b1101, W16, true, LoadExclusive;
}

/// LDREX.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ldrex(Load);

impl Ldrex {
    /// A word, exclusive: the shape `emit` and `facts` read.
    const SHAPE: Shape = (Width::W32, true);
}

/// LDREX [DDI0553 rB.z §C2.4.87 p.687]
#[instruction(isa = Armv8m)]
impl Ldrex {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Self::SHAPE);
    }

    fn facts(&self) -> Facts {
        self.0.facts(Self::SHAPE)
    }

    fn effects(&self) -> Effects {
        memory()
    }

    fn cost(&self) -> CostClass {
        CostClass::LoadExclusive
    }

    #[encoding(0b111010000101, Rn: Base<4>[4], Rt: Dst<4>[4], z: ShouldBe<0b1111>[4], imm8: Imm<8>[8])]
    fn t1(Rn: Base<4>, Rt: Dst<4>, z: ShouldBe<0b1111>, imm8: Imm<8>) -> Decoded<Self> {
        let _ = z;
        Load::new(Rt, Rn, imm8.value() << 2).map(Self)
    }
}

/// The release stores: each struct, its title, its `op`, and its width.
macro_rules! releases {
    ($($ty:ident, $doc:tt, $op:tt, $width:ident;)*) => {
        $(
            #[derive(Clone, Copy, Debug)]
            pub(crate) struct $ty(Store);

            #[doc = $doc]
            #[instruction(isa = Armv8m)]
            impl $ty {
                fn emit(&self, x: &mut Emitter<'_>) {
                    self.0.emit(x, Width::$width);
                }

                fn facts(&self) -> Facts {
                    self.0.facts(Width::$width)
                }

                fn effects(&self) -> Effects {
                    store()
                }

                fn cost(&self) -> CostClass {
                    CostClass::Store
                }

                #[encoding(0b111010001100, Rn: Base<4>[4], Rt: Src<4>[4], z1: ShouldBe<0b1111>[4], $op, z2: ShouldBe<0b1111>[4])]
                fn t1(Rn: Base<4>, Rt: Src<4>, z1: ShouldBe<0b1111>, z2: ShouldBe<0b1111>) -> Decoded<Self> {
                    let _ = (z1, z2);
                    Store::new(Rt, Rn, 0).map(Self)
                }
            }
        )*
    };
}

releases! {
    Stl, "STL [DDI0553 rB.z §C2.4.216 p.896]", 0b1010, W32;
    Stlb, "STLB [DDI0553 rB.z §C2.4.217 p.897]", 0b1000, W8;
    Stlh, "STLH [DDI0553 rB.z §C2.4.221 p.904]", 0b1001, W16;
}

/// The exclusive stores of a byte, a halfword, or a word without offset: each struct, its title, its `op`, and its
/// width.
macro_rules! exclusives {
    ($($ty:ident, $doc:tt, $op:tt, $width:ident;)*) => {
        $(
            #[derive(Clone, Copy, Debug)]
            pub(crate) struct $ty(Exclusive);

            #[doc = $doc]
            #[instruction(isa = Armv8m)]
            impl $ty {
                fn emit(&self, x: &mut Emitter<'_>) {
                    self.0.emit(x, Width::$width);
                }

                fn facts(&self) -> Facts {
                    self.0.facts(Width::$width)
                }

                fn effects(&self) -> Effects {
                    Effects {
                        case: self.0.case(),
                        ..store()
                    }
                }

                fn cost(&self) -> CostClass {
                    CostClass::StoreExclusive
                }

                #[encoding(0b111010001100, Rn: Base<4>[4], Rt: Src<4>[4], z: ShouldBe<0b1111>[4], $op, Rd: Dst<4>[4])]
                fn t1(Rn: Base<4>, Rt: Src<4>, z: ShouldBe<0b1111>, Rd: Dst<4>) -> Decoded<Self> {
                    let _ = z;
                    Exclusive::new(Rd, Rt, Rn, 0).map(Self)
                }
            }
        )*
    };
}

exclusives! {
    Strexb, "STREXB [DDI0553 rB.z §C2.4.231 p.926]", 0b0100, W8;
    Strexh, "STREXH [DDI0553 rB.z §C2.4.232 p.928]", 0b0101, W16;
    Stlex, "STLEX [DDI0553 rB.z §C2.4.218 p.898]", 0b1110, W32;
    Stlexb, "STLEXB [DDI0553 rB.z §C2.4.219 p.900]", 0b1100, W8;
    Stlexh, "STLEXH [DDI0553 rB.z §C2.4.220 p.902]", 0b1101, W16;
}

/// STREX.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Strex(Exclusive);

impl Strex {
    /// A word: the width `emit` and `facts` read.
    const WIDTH: Width = Width::W32;
}

/// STREX [DDI0553 rB.z §C2.4.230 p.924]
#[instruction(isa = Armv8m)]
impl Strex {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Self::WIDTH);
    }

    fn facts(&self) -> Facts {
        self.0.facts(Self::WIDTH)
    }

    fn effects(&self) -> Effects {
        Effects {
            case: self.0.case(),
            ..store()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::StoreExclusive
    }

    /// Rt 15 is TT of the Security Extension, which isn't described: UNDEFINED here.
    #[encoding(0b111010000100, Rn: Base<4>[4], Rt: Src<4>[4], Rd: Dst<4>[4], imm8: Imm<8>[8])]
    fn t1(Rn: Base<4>, Rt: Src<4>, Rd: Dst<4>, imm8: Imm<8>) -> Decoded<Self> {
        if Rt.number() == 15 {
            return Err(Decode::Undefined);
        }
        Exclusive::new(Rd, Rt, Rn, imm8.value() << 2).map(Self)
    }
}

/// CLREX.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Clrex;

/// CLREX [DDI0553 rB.z §C2.4.35 p.593]
#[instruction(isa = Armv8m)]
impl Clrex {
    /// The monitor open (`ClearExclusiveLocal` [DDI0553 rB.z §E2.1.51 p.1943]).
    fn emit(&self, x: &mut Emitter<'_>) {
        let monitor = field!(exclusive);
        x86!(x; mov DWORD [r14 + monitor], 0);
    }

    fn facts(&self) -> Facts {
        Facts {
            monitor: Some(Monitor::Clear),
            ..Facts::default()
        }
    }

    fn effects(&self) -> Effects {
        Effects::default()
    }

    fn cost(&self) -> CostClass {
        CostClass::Barrier
    }

    #[encoding(0b111100111011, z1: ShouldBe<0b1111>[4], 0b10, z2: ShouldBe<0>[1], 0b0, z3: ShouldBe<0b1111>[4], 0b0010, z4: ShouldBe<0b1111>[4])]
    fn t1(
        z1: ShouldBe<0b1111>,
        z2: ShouldBe<0>,
        z3: ShouldBe<0b1111>,
        z4: ShouldBe<0b1111>,
    ) -> Decoded<Self> {
        let _ = (z1, z3, z4);
        z2.fixed(1)?;
        Ok(Self)
    }
}
