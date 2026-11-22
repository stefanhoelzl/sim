//! Register blocks (generated storage + descriptors), access decoding and the access policies.

use super::{ImageVisitor, RegDesc, RegValue, WordCell};
use crate::{BusError, Size};
use sim_types::image::ImageWord;

/// What happens on an access to an offset without a register.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Unmapped {
    /// Read as zero, write ignored, trace warning.
    #[default]
    RazWi,
    /// Bus error [`BusError::Unmapped`].
    Fault,
}

/// A decoded bus access to one register: register index and the addressed byte lanes, less the hidden bits.
///
/// The access rules (model.md "Access rules") hide bits: a hidden bit is no addressed bit, so it reads 0 and a
/// write leaves it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Access {
    index: usize,
    /// The first addressed byte lane (0 to 3): a `u8`, so the hidden bits keep the access in 16 bytes, the size of
    /// the routes that hold one.
    lane: u8,
    size: Size,
    /// The bits the access rules hide, in register position. A decoded access has none, so an access that reaches
    /// the window with some carries the verdict of the rules in front of a chain's window target
    /// ([`access_hiding`]).
    hidden: u32,
}

impl Access {
    /// Index of the register in its block.
    #[must_use]
    pub const fn index(self) -> usize {
        self.index
    }

    /// The bit position of the first addressed byte lane.
    const fn shift(self) -> u32 {
        self.lane as u32 * 8
    }

    /// Mask of the addressed byte lanes in register position, less the hidden bits.
    #[must_use]
    pub const fn lanes(self) -> u32 {
        self.lanes_if(true)
    }

    /// The bus value moved into register position (bits outside the addressed lanes are 0, the hidden ones too).
    #[must_use]
    pub const fn place(self, value: u32) -> u32 {
        self.place_if(true, value)
    }

    /// The bus value of a register value (addressed lanes moved down to bit 0; a hidden bit reads 0).
    #[must_use]
    pub const fn extract(self, word: u32) -> u32 {
        self.extract_if(true, word)
    }

    /// [`Access::lanes`] of a model with access rules (`ruled`, a constant of the model type); of one without, the
    /// addressed lanes, which hide nothing.
    pub(crate) const fn lanes_if(self, ruled: bool) -> u32 {
        let lanes = self.size.lanes_at(self.lane as u32);
        if ruled { lanes & !self.hidden } else { lanes }
    }

    /// [`Access::place`] of a model with access rules (`ruled`); of one without, without the hidden bits.
    pub(crate) const fn place_if(self, ruled: bool, value: u32) -> u32 {
        let placed = (value & self.size.mask()) << self.shift();
        if ruled { placed & !self.hidden } else { placed }
    }

    /// [`Access::extract`] of a model with access rules (`ruled`); of one without, without the hidden bits.
    pub(crate) const fn extract_if(self, ruled: bool, word: u32) -> u32 {
        let word = if ruled { word & !self.hidden } else { word };
        (word >> self.shift()) & self.size.mask()
    }

    /// The bits the access rules hide, in register position, of a model with access rules (`ruled`, a constant of
    /// the model type); none of one without.
    #[must_use]
    pub(crate) const fn hidden_if(self, ruled: bool) -> u32 {
        if ruled { self.hidden } else { 0 }
    }

    /// The access with the bits `hidden` (register position) hidden as well.
    #[must_use]
    pub(crate) const fn hiding(self, hidden: u32) -> Self {
        Self {
            hidden: self.hidden | hidden,
            ..self
        }
    }

    /// Whether the rules in front of a chain's window target decided the access ([`access_hiding`]): it arrives with
    /// hidden bits, which only their verdict gives a decoded access.
    pub(crate) const fn decided(self) -> bool {
        self.hidden != 0
    }
}

/// The access `at` with the bits `hidden` (register position) hidden as well.
///
/// The verdict of the access rules in front of a chain's window target, which the machine hands the window
/// (`sim-machine`, through `__private`) after the walk ran the rules ([`crate::Instance::rules`]). A verdict that
/// hides bits decided the access, so the window runs no rule again: the walk's place keeps it per attribute value and
/// the cells the rules read. With no bit hidden the window's rules decide, as on a path without a walk: the rules
/// allowed the access, or none ran (a register no rule covers, an offset without a register, a slot out of the
/// table), and a place that ran none may serve another register of the window.
#[must_use]
pub const fn access_hiding(at: Access, hidden: u32) -> Access {
    at.hiding(hidden)
}

/// What a bus write did to a register's storage: the stored value before and after the field modes applied the
/// written data ([`RegMut::write`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Written {
    /// The stored value before the write.
    pub(crate) old: u32,
    /// The stored value after the write.
    pub(crate) new: u32,
}

/// Mutable access to one register's storage word.
///
/// The bus path's handle and the model's whole-word updates (`set_bits`, no bus field modes). Made by
/// [`RegisterBlock::reg_mut`]. When it drops, it writes the word's field cells if it changed a bit, so a write that
/// changes no bit, or only a write-once lock, changes no cell; on the word of a register write in
/// progress ([`RegisterBlock::begin_write`]) its writes fold into the write instead.
#[derive(Debug)]
pub struct RegMut<'a> {
    /// The image word that holds the stored value: written back when the handle drops, if the value changed.
    image: ImageWord<'a>,
    /// The stored value as the handle changed it.
    word: u32,
    lock: &'a mut u32,
    desc: &'static RegDesc,
    cell: WordCell,
    /// The stored value when the handle was made.
    old: u32,
    /// The register write in progress on this word, if one is: the handle's stores fold into it.
    pend: Option<&'a mut Pending>,
    /// The bits the handle wrote, which a fold takes.
    written: u32,
}

/// The register write in progress on a block: the storage index of its word, and the bits its stores wrote and
/// their mask. A store of that word folds into it and leaves the word unchanged; the end of the write stores the
/// result in one tracked store ([`RegisterBlock::end_write`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Pending {
    index: usize,
    bits: u32,
    mask: u32,
}

impl Pending {
    /// No register write in progress.
    pub(crate) const NONE: Self = Self {
        index: usize::MAX,
        bits: 0,
        mask: 0,
    };

    /// The write of word `index`, nothing stored yet.
    pub(crate) const fn of_word(index: usize) -> Self {
        Self {
            index,
            bits: 0,
            mask: 0,
        }
    }

    /// The write in progress if it is of word `index`.
    #[inline]
    pub(crate) fn of(&mut self, index: usize) -> Option<&mut Self> {
        (self.index == index).then_some(self)
    }

    /// Takes a store of `word` over the bits `written`.
    #[inline]
    pub(crate) const fn fold(&mut self, word: u32, written: u32) {
        self.bits = (self.bits & !written) | (word & written);
        self.mask |= written;
    }

    /// The bits stored and their mask.
    pub(crate) const fn folded(self) -> (u32, u32) {
        (self.bits, self.mask)
    }
}

impl<'a> RegMut<'a> {
    /// The handle of the register described by `desc`, stored in the image word `image` with its write-once locks
    /// in `lock` and its field cells `cell`.
    #[must_use]
    #[inline]
    pub(crate) fn new(
        image: ImageWord<'a>,
        lock: &'a mut u32,
        desc: &'static RegDesc,
        cell: WordCell,
    ) -> Self {
        let old = image.get();
        Self {
            image,
            word: old,
            lock,
            desc,
            cell,
            old,
            pend: None,
            written: 0,
        }
    }

    /// The handle, its stores folded into `pend` if a register write of its word is in progress.
    #[must_use]
    #[inline]
    pub(crate) fn folding(mut self, pend: Option<&'a mut Pending>) -> Self {
        self.pend = pend;
        self
    }

    /// Replaces the stored value, masked to the implemented bits (so storage always equals the bus-visible value
    /// of a plain register). Model-side: no field modes, no write-once locks.
    pub(crate) const fn set_bits(&mut self, value: u32) {
        self.word = value & self.desc.implemented;
        self.written = u32::MAX;
    }

    /// Gives up the value as the handle changed it, so the handle drops storing nothing: the storage part of a
    /// register write with field methods, which stores it after them (`write_fields`).
    pub(crate) const fn discard(&mut self) {
        self.word = self.old;
        self.written = 0;
    }

    /// The write-once locks of the word.
    pub(crate) const fn locks(&self) -> u32 {
        *self.lock
    }

    /// Replaces the write-once locks of the word: back to `locks` after a register write that answered an error.
    pub(crate) const fn set_locks(&mut self, locks: u32) {
        *self.lock = locks;
    }

    /// Replaces the bits of `mask` with `value` (register position), masked to the implemented bits, without a
    /// read.
    pub(crate) const fn put(&mut self, mask: u32, value: u32) {
        self.word = ((self.word & !mask) | (value & mask)) & self.desc.implemented;
        self.written |= mask;
    }

    /// Resets the register to `reset` (masked to the implemented bits), except the bits of `keep`, and clears the
    /// write-once locks of the others: a model's reset, whose reset value its parameters may decide.
    pub(crate) const fn reset(&mut self, reset: u32, keep: u32) {
        self.word = (self.word & keep) | (reset & !keep & self.desc.implemented);
        self.written |= !keep;
        *self.lock &= keep;
    }

    /// Writes `data` (register position) to the byte lanes `lanes` through the field modes and locks the
    /// written write-once bits.
    pub(crate) fn write(&mut self, data: u32, lanes: u32) -> Written {
        let old = self.word;
        let locked = *self.lock;
        self.word = self.desc.after_write(old, data, lanes, locked);
        self.written |= lanes;
        *self.lock = self.desc.lock_after_write(locked, lanes);
        Written {
            old,
            new: self.word,
        }
    }
}

impl Drop for RegMut<'_> {
    #[inline]
    fn drop(&mut self) {
        // The store of the word of a register write in progress folds into the write, which stores it at its end.
        if let Some(pend) = &mut self.pend {
            pend.fold(self.word, self.written);
        } else if self.word != self.old {
            self.cell.store(&mut self.image, self.old, self.word);
        }
    }
}

/// Decodes an access at `offset` of `size` against block `B`.
///
/// The register access, `None` for an offset without a register under [`Unmapped::RazWi`] (read as zero, write
/// ignored, with the warning [`crate::Warning::Unmapped`] the policy layer raises). A byte, halfword or unaligned
/// access inside a word acts on its byte lanes, without a warning, as the hardware does.
///
/// # Errors
/// [`BusError::BadAccess`] for accesses crossing a register boundary, [`BusError::Unmapped`] for offsets without a
/// register under [`Unmapped::Fault`].
pub fn locate<B: RegisterBlock>(
    offset: u32,
    size: Size,
    unmapped: Unmapped,
) -> Result<Option<Access>, BusError> {
    let access = decode(offset, size, B::index_of(offset & !3))?;
    match (access, unmapped) {
        (None, Unmapped::Fault) => Err(BusError::Unmapped),
        _ => Ok(access),
    }
}

/// Decodes an access at `offset` of `size` in a window whose every word is a register.
///
/// The register is the word number (`offset / 4`); a byte, halfword or unaligned access inside a word acts on its
/// byte lanes, as in [`locate`]. The decoding of a model whose register list is not a type (a run-time list, for
/// example the words of the harness's `Memory`), which answers the words without a register itself; its result is
/// never `None`.
///
/// # Errors
/// [`BusError::BadAccess`] for accesses crossing a word boundary.
pub fn locate_word(offset: u32, size: Size) -> Result<Option<Access>, BusError> {
    decode(offset, size, Some((offset / 4) as usize))
}

/// The access of `size` at `offset` to the register `index` (`None`: the word at `offset` has no register).
fn decode(offset: u32, size: Size, index: Option<usize>) -> Result<Option<Access>, BusError> {
    let lane = offset.to_le_bytes()[0] & 3;
    if u32::from(lane) + size.bytes() > 4 {
        return Err(BusError::BadAccess);
    }
    Ok(index.map(|index| Access {
        index,
        lane,
        size,
        hidden: 0,
    }))
}

/// A register block: storage (one word per register not served by read methods, plus write-once locks),
/// descriptors (one per register), and cells (one per storage word).
///
/// Implemented by the generated register modules, whose storage is a [`RegStorage`](crate::regs::RegStorage);
/// the provided methods are the bus semantics. A register has its index in the descriptor table (an [`Access`]'s, a
/// [`RegId`](crate::regs::RegId)'s), and its word its storage index ([`RegisterBlock::word_of`]): a register served
/// by read methods has no word (model.md "Register fields"). No storage slice leaves the block: every read goes
/// through [`RegisterBlock::field_bits`] (a field getter's), [`RegisterBlock::value`], or [`RegisterBlock::word`],
/// which record its field cells, and every write through [`RegisterBlock::put_field`] (a field cell's), a
/// [`RegMut`], or [`RegisterBlock::store_word`], which write the word's field cells if the word's bits changed.
pub trait RegisterBlock {
    /// The extent of the register list: the end of the last register (offset of the highest register + 4),
    /// 0 without registers. The window a model is mapped at (base and size come from the mapping, not the
    /// model) must cover it; a larger window answers the gap with the model's unmapped policy.
    const EXTENT: u32;
    /// The number of registers (array elements count one each): the length of the descriptor table.
    const COUNT: usize;
    /// The pages of the block's register image: its stored words (`EXTENT / 4`, the register at offset `o` in
    /// slot `o / 4`) and then one view slot per register, at least one page ([`sim_types::image`]).
    const IMAGE_PAGES: usize;

    /// Index of the register at the word-aligned `offset`, if any.
    fn index_of(offset: u32) -> Option<usize>;

    /// The storage index of the word of register `index`, a register of the block (its descriptor index); `None` for
    /// a register served by read methods, which has no word. Without a served register the storage index is the
    /// register's own, and no table is read.
    fn word_of(index: usize) -> Option<usize>;

    /// The descriptors of this instance, in register order.
    fn descs(&self) -> &'static [RegDesc];

    /// Hands the block's image to `visitor` with its layout under this instance's descriptor table.
    /// The register block of a `#[model]` model implements it.
    #[doc(hidden)]
    fn visit_image<V: ImageVisitor>(&self, visitor: &mut V)
    where
        Self: Sized;

    /// Takes the words and write-once locks of `saved` into the block's own image, which stays the one the
    /// instance registered: the restore of a `#[model]` model, in place (the caller counts every cell as written).
    /// The register block of a `#[model]` model implements it.
    #[doc(hidden)]
    fn restore(&mut self, saved: &Self)
    where
        Self: Sized;

    /// The stored value of word `index`, with its field cells: each read of it records the cell ([`RegValue`]).
    ///
    /// # Panics
    /// If `index` is not a storage index of the block.
    fn value(&self, index: usize) -> RegValue;

    /// The stored value of word `index`; records one read of its field cells.
    ///
    /// # Panics
    /// If `index` is not a storage index of the block.
    #[inline]
    fn word(&self, index: usize) -> u32 {
        self.value(index).bits()
    }

    /// The storage word `index`, its write-once locks, and its register's descriptor.
    ///
    /// # Panics
    /// If `index` is not a storage index of the block.
    fn reg_mut(&mut self, index: usize) -> RegMut<'_>;

    /// Begins the register write of word `index`: its stores fold into a pending word until
    /// [`RegisterBlock::end_write`], and the word keeps its value. A register write never starts inside another:
    /// a register's methods have no bus port.
    #[doc(hidden)]
    fn begin_write(&mut self, index: usize);

    /// The stored word `index`, for a read of its field `mask` (the whole word, masked by nothing): records one read
    /// of the field's cell.
    ///
    /// # Panics
    /// If `index` is not a storage index of the block.
    #[doc(hidden)]
    fn field_bits(&self, index: usize, mask: u32) -> u32;

    /// Stores `bits` into the field `mask` of word `index`, masked to its register's implemented bits (hardware
    /// side, as a field cell's write): folded into the register write of the word if one is in progress, else
    /// stored, with a record of the changed field cells if a bit changed.
    ///
    /// # Panics
    /// If `index` is not a storage index of the block.
    #[doc(hidden)]
    fn put_field(&mut self, index: usize, mask: u32, bits: u32);

    /// Ends the register write [`RegisterBlock::begin_write`] began: the bits its stores wrote and their mask.
    #[doc(hidden)]
    fn end_write(&mut self) -> (u32, u32);

    /// Replaces the stored value of word `index`, masked to its register's implemented bits (hardware-side: no
    /// field modes, no write-once locks, as a register handle's `set_bits`), so the stored word is what a load of a
    /// plain register reads; writes the word's field cells if a bit changed.
    ///
    /// # Panics
    /// If `index` is not a storage index of the block.
    fn store_word(&mut self, index: usize, value: u32) {
        self.reg_mut(index).set_bits(value);
    }

    /// The read actions of a bus read of register `index` in its bits `lanes` (read-clear and read-set bits), after
    /// its value is fixed. A register served by read methods has no word and no read actions: the register list
    /// refuses read-clear and read-set bits on one.
    fn read_actions(&mut self, index: usize, lanes: u32) {
        let Some(word) = Self::word_of(index) else {
            return;
        };
        let desc = &self.descs()[index];
        let stored = self.word(word);
        self.store_word(word, desc.after_read(stored, lanes));
    }
}

#[cfg(test)]
pub(crate) mod testing {
    //! A hand-written block: `DATA` (0x0, plain rw, reset 0x55), `FLAGS` (0x8: bits 0-7 w1c, bits 8-15
    //! rc, bits 16-19 write-once, bits 20-23 rw, bits 24-31 reserved) and `DEBUG` (0xC, rw bits 0-7).
    use super::*;
    use crate::regs::storage::StorageShape;
    use crate::regs::{FieldModes, RegId};

    pub(crate) const DESCS: [RegDesc; 3] = [
        RegDesc {
            name: "DATA",
            offset: 0x0,
            width: 32,
            reset: 0x55,
            implemented: 0xFFFF_FFFF,
            modes: FieldModes::NONE,
            plain: true,
        },
        RegDesc {
            name: "FLAGS",
            offset: 0x8,
            width: 32,
            reset: 0,
            implemented: 0x00FF_FFFF,
            modes: FieldModes {
                w1c: 0x0000_00FF,
                rc: 0x0000_FF00,
                wonce: 0x000F_0000,
                ..FieldModes::NONE
            },
            plain: false,
        },
        RegDesc {
            name: "DEBUG",
            offset: 0xC,
            implemented: 0xFF,
            ..RegDesc::TEMPLATE
        },
    ];

    /// The block's storage: a [`RegStorage`](crate::regs::RegStorage), as a generated block holds it.
    pub(crate) struct TestRegs {
        pub(crate) storage: crate::regs::RegStorage<3, 1>,
    }

    /// Every word 0.
    impl Default for TestRegs {
        fn default() -> Self {
            Self {
                storage: crate::regs::RegStorage::new::<Self>(&[0; 3]),
            }
        }
    }

    /// The image slots of the block's registers: per register its stored word ([`StorageShape::SLOTS`]) and its view
    /// slot, the extent of 4 words plus its index.
    const IMAGE_SLOTS: [(u16, u16); 3] = {
        let words = <TestRegs as StorageShape<3>>::SLOTS;
        let (mut slots, mut i, mut view) = ([(0, 0); 3], 0, 4);
        while i < 3 {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "a word of the test block's extent of 4 words"
            )]
            let word = words[i] as u16;
            slots[i] = (word, view);
            (i, view) = (i + 1, view + 1);
        }
        slots
    };

    /// The layout of the one descriptor table: the registers at their words of an extent of 4 words, their view
    /// slots after it.
    pub(crate) static LAYOUT: sim_types::image::SizedLayout<1> =
        sim_types::image::SizedLayout::new(sim_types::image::ImageLayout::new(
            4,
            &crate::regs::image::image_words::<4, 3>(&IMAGE_SLOTS),
            &crate::regs::image::image_masks(&DESCS),
            &crate::regs::image::image_allows(&DESCS),
        ));

    impl TestRegs {
        /// The write-once locks of storage word `index`.
        pub(crate) const fn locked(&self, index: usize) -> u32 {
            self.storage.locked(index)
        }

        pub(crate) const DATA: RegId = RegId {
            index: 0,
            offset: 0x0,
            writable: true,
        };
        pub(crate) const FLAGS: RegId = RegId {
            index: 1,
            offset: 0x8,
            writable: true,
        };
    }

    /// The stored slots: offset / 4; one field per word; every register has its word, at its own index.
    impl StorageShape<3> for TestRegs {
        const REGISTERS: [usize; 3] = [0, 1, 2];
        const SLOTS: [u32; 3] = [0, 2, 3];
        const FIELDS: [u32; 3] = [1; 3];
    }

    impl RegisterBlock for TestRegs {
        const EXTENT: u32 = 0x10;
        const COUNT: usize = 3;
        const IMAGE_PAGES: usize = 1;

        fn index_of(offset: u32) -> Option<usize> {
            match offset {
                0x0 => Some(0),
                0x8 => Some(1),
                0xC => Some(2),
                _ => None,
            }
        }
        fn word_of(index: usize) -> Option<usize> {
            [Some(0), Some(1), Some(2)][index]
        }
        fn descs(&self) -> &'static [RegDesc] {
            &DESCS
        }
        fn visit_image<V: crate::regs::ImageVisitor>(&self, visitor: &mut V) {
            self.storage.visit_image(&LAYOUT, visitor);
        }
        fn restore(&mut self, saved: &Self) {
            self.storage.restore::<Self>(&saved.storage);
        }
        fn value(&self, index: usize) -> RegValue {
            self.storage.value::<Self>(index)
        }
        fn reg_mut(&mut self, index: usize) -> RegMut<'_> {
            self.storage.reg_mut::<Self>(index, &DESCS)
        }

        fn begin_write(&mut self, index: usize) {
            self.storage.begin_write(index);
        }

        fn field_bits(&self, index: usize, mask: u32) -> u32 {
            self.storage.field_bits::<Self>(index, mask)
        }

        fn put_field(&mut self, index: usize, mask: u32, bits: u32) {
            self.storage.put_field::<Self>(index, mask, bits, &DESCS);
        }

        fn end_write(&mut self) -> (u32, u32) {
            self.storage.end_write()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::TestRegs;
    use super::*;

    const RAZ_WI: Unmapped = Unmapped::RazWi;

    fn acc(offset: u32, size: Size) -> Access {
        locate::<TestRegs>(offset, size, RAZ_WI).unwrap().unwrap()
    }

    #[test]
    fn locate_word_decodes_every_word_to_its_word_number_on_its_lanes() {
        let word = locate_word(0x40C, Size::Word).unwrap().unwrap();
        assert_eq!((word.index(), word.lanes()), (0x103, 0xFFFF_FFFF));
        let half = locate_word(0x406, Size::Half).unwrap().unwrap();
        assert_eq!((half.index(), half.lanes()), (0x101, 0xFFFF_0000));
        assert_eq!(locate_word(0x7, Size::Half), Err(BusError::BadAccess));
    }

    /// The block hands its image over with its layout: `FLAGS` (0x8) at word 2, `DATA`'s word at slot 0.
    #[test]
    fn the_block_hands_its_image_over_with_its_layout() {
        struct Seen(Option<(usize, Option<usize>, u32)>);
        impl ImageVisitor for Seen {
            fn image<const P: usize>(
                &mut self,
                image: &sim_types::image::RegisterImage<P>,
                layout: &'static sim_types::image::SizedLayout<P>,
            ) {
                self.0 = Some((P, layout.layout().register(2), image.get(0)));
            }
        }
        let regs = TestRegs::default();
        let mut seen = Seen(None);
        regs.visit_image(&mut seen);
        assert_eq!(seen.0, Some((1, Some(1), 0)));
    }

    /// A restore takes the saved words and write-once locks into the block's own image, which stays the same.
    #[test]
    fn a_restore_takes_the_saved_words_into_the_blocks_own_image() {
        struct Pages(Option<std::sync::Arc<[sim_types::image::ImagePage]>>);
        impl ImageVisitor for Pages {
            fn image<const P: usize>(
                &mut self,
                image: &sim_types::image::RegisterImage<P>,
                _: &'static sim_types::image::SizedLayout<P>,
            ) {
                self.0 = Some(image.pages());
            }
        }
        let pages = |regs: &TestRegs| {
            let mut seen = Pages(None);
            regs.visit_image(&mut seen);
            seen.0.unwrap()
        };
        let mut saved = TestRegs::default();
        saved.store_word(0, 0x1234);
        saved.reg_mut(1).write(0x000F_0000, 0xFFFF_FFFF);
        let mut regs = TestRegs::default();
        let image = pages(&regs);
        regs.restore(&saved);
        assert!(
            std::sync::Arc::ptr_eq(&image, &pages(&regs)),
            "its own image"
        );
        assert_eq!((regs.word(0), regs.word(1)), (0x1234, saved.word(1)));
        regs.reg_mut(1).write(0, 0xFFFF_FFFF);
        assert_eq!(
            regs.word(1) & 0x000F_0000,
            0x000F_0000,
            "the locks: the write-once bits keep their value"
        );
    }

    /// A hardware-side store keeps the implemented bits only, so the image word a load serves of a plain
    /// register (`DEBUG`, implemented 0xFF, at slot 3) is what the bus read answers.
    #[test]
    fn a_hardware_side_store_keeps_the_implemented_bits_so_the_image_word_is_the_bus_read() {
        struct Slot3(u32);
        impl ImageVisitor for Slot3 {
            fn image<const P: usize>(
                &mut self,
                image: &sim_types::image::RegisterImage<P>,
                _: &'static sim_types::image::SizedLayout<P>,
            ) {
                self.0 = image.get(3);
            }
        }
        let mut regs = TestRegs::default();
        regs.store_word(2, u32::MAX);
        let mut slot = Slot3(0);
        regs.visit_image(&mut slot);
        assert_eq!(slot.0, 0xFF, "the image word");
        assert_eq!(
            regs.word(2),
            0xFF,
            "the stored word, which a bus read of the plain register answers"
        );
    }

    #[test]
    fn word_accesses_decode_to_the_whole_register() {
        let a = acc(0x8, Size::Word);
        assert_eq!((a.index(), a.lanes()), (1, 0xFFFF_FFFF));
        assert_eq!(TestRegs::FLAGS.index, a.index());
        assert_eq!(TestRegs::DATA.offset, 0);
    }

    #[test]
    fn sub_word_accesses_select_byte_lanes() {
        let a = acc(0x2, Size::Half);
        assert_eq!(a.lanes(), 0xFFFF_0000);
        assert_eq!(a.place(0x1_ABCD), 0xABCD_0000);
        assert_eq!(a.extract(0x1234_5678), 0x1234);
        assert_eq!(a.place(0xABCD), 0xABCD_0000, "only the addressed lanes");
        assert_eq!(acc(0x3, Size::Byte).lanes(), 0xFF00_0000);
        assert_eq!(
            acc(0x1, Size::Half).lanes(),
            0x00FF_FF00,
            "unaligned within the word"
        );
    }

    #[test]
    fn accesses_crossing_a_word_fail() {
        assert_eq!(
            locate::<TestRegs>(0x2, Size::Word, RAZ_WI),
            Err(BusError::BadAccess)
        );
        assert_eq!(
            locate::<TestRegs>(0x3, Size::Half, RAZ_WI),
            Err(BusError::BadAccess)
        );
    }

    #[test]
    fn unmapped_policies() {
        assert_eq!(
            locate::<TestRegs>(0x5, Size::Byte, RAZ_WI),
            Ok(None),
            "no register: the layer answers it"
        );
        assert_eq!(
            locate::<TestRegs>(0x4, Size::Word, Unmapped::Fault),
            Err(BusError::Unmapped)
        );
        assert_eq!(Unmapped::default(), RAZ_WI);
    }

    #[test]
    fn a_value_prints_its_bits() {
        let mut r = TestRegs::default();
        r.store_word(0, 0x55);
        assert_eq!(format!("{:?}", r.value(0)), "85");
    }

    #[test]
    fn model_updates_keep_reserved_bits_zero() {
        let mut r = TestRegs::default();
        let mut debug = r.reg_mut(2);
        debug.set_bits(0xFFFF_FFFF);
        drop(debug);
        assert_eq!(r.word(2), 0xFF);
        assert_eq!(
            [r.locked(0), r.locked(1), r.locked(2)],
            [0; 3],
            "no write-once locks"
        );
    }

    #[test]
    fn read_actions_apply_after_the_value_is_taken() {
        let mut r = TestRegs::default();
        r.store_word(1, 0x00FF_FF00);
        let byte = acc(0x9, Size::Byte);
        r.read_actions(byte.index(), byte.lanes());
        assert_eq!(r.word(1), 0x00FF_0000, "rc bits of lane 1 cleared");
    }

    /// The field stores and the handles of the word of a register write in progress wait for its end; the block
    /// keeps the word as before the write.
    #[test]
    fn a_register_write_in_progress_holds_its_word_s_stores_until_its_end() {
        let mut r = TestRegs::default();
        r.begin_write(2);
        r.put_field(2, 0xF0, 0x50);
        r.store_word(2, 0x3);
        r.put_field(0, 0xFF, 0x12);
        assert_eq!(
            (r.word(0), r.word(2)),
            (0x12, 0),
            "another word is stored at once"
        );
        assert_eq!(r.end_write(), (0x3, u32::MAX), "the last store wins");
        r.put_field(2, 0xF0, 0x50);
        assert_eq!(
            r.field_bits(2, 0xF0),
            0x50,
            "no write in progress: stored at once"
        );
    }
}
