//! The polled inputs each watched output of a `#[model]` instance reads (ports.md "Wires"), a value output or an
//! `#[output] #[continuous]` clock output: the machine's cycle check asks for them at the build and asks again when
//! an evaluation changes them, so a mux whose selection closes a cycle is found at its first evaluation after the
//! closing write. A value output's evaluation follows a handler and its change shows at the commit; a clock
//! output's follows the commit of its anchors and shows at that commit of clocks.
//!
//! The instance learns the cell of each wired polled port at its join, and a watched output keeps one bit per such
//! cell: whether its memo's last recorded read set holds it. An evaluation compares the read set with the bits in
//! one pass over both sorted lists, so it allocates nothing; an output nobody watches costs one length test, and a
//! commit of anchors in an instance that watches no clock output one flag test.
//!
//! ```text
//!  join ──► note(cell, input) ──► cells (sorted)
//!  evaluation ──► check(port, mask) ──► bits differ ──► changed ──► commit (of clocks) says so
//! ```

/// The polled cells of an instance and the read bits of its watched output ports.
pub(super) struct PolledReads {
    /// The cells of the joined polled ports, as (cell index in the row, flat input port), sorted by cell.
    cells: Vec<(u32, usize)>,
    /// Per flat output port: one bit per entry of `cells`, set where the output's last evaluation read it; empty
    /// while nobody watches the port.
    ports: Vec<Box<[u64]>>,
    /// The number of value ports, the first ports: a watched port from here on is a clock output.
    values: usize,
    /// A clock output is watched.
    clocks: bool,
    /// A watched port's bits changed since the last [`PolledReads::take_changed`].
    changed: bool,
}

impl PolledReads {
    /// No polled cell known, none of `ports` output ports watched, the first `values` of them value ports.
    pub(super) fn new(values: usize, ports: usize) -> Self {
        Self {
            cells: Vec::new(),
            ports: vec![Box::default(); ports.max(values)],
            values,
            clocks: false,
            changed: false,
        }
    }

    /// Flat polled input port `input` holds its value in cell `cell` of the row (a join; a second join of the
    /// port changes nothing). A watched port gets a clear bit for the new cell, its other bits stay theirs: its
    /// next evaluation sets the bit if it read the cell. A cell outside the row (`None`: the model has no row yet)
    /// is in no memo's read set, so there is nothing to note.
    pub(super) fn note(&mut self, cell: Option<u32>, input: usize) {
        let Some(cell) = cell else {
            return;
        };
        if let Err(at) = self.cells.binary_search(&(cell, input)) {
            self.cells.insert(at, (cell, input));
            let len = self.cells.len();
            for bits in self.ports.iter_mut().filter(|bits| !bits.is_empty()) {
                *bits = with_clear_bit(bits, at, len);
            }
        }
    }

    /// Watches output port `port`, whose memo last read the words `mask` (sorted (word, bits) pairs): its bits are
    /// set from `mask`, and `reads` gets each flat polled input port it read. A port without a memo (a stream port)
    /// isn't watched.
    pub(super) fn watch(
        &mut self,
        port: usize,
        mask: Option<&[(u32, u64)]>,
        reads: &mut dyn FnMut(usize),
    ) {
        let Some(mask) = mask else {
            return;
        };
        let mut bits = vec![0; self.cells.len().div_ceil(64).max(1)].into_boxed_slice();
        read_bits(&self.cells, mask, &mut bits);
        for (k, &(_, input)) in self.cells.iter().enumerate() {
            if bits[k / 64] & (1 << (k % 64)) != 0 {
                reads(input);
            }
        }
        self.ports[port] = bits;
        self.clocks |= port >= self.values;
    }

    /// The cells of the joined polled ports, as (cell, flat input port): what the start's joins order by.
    pub(super) fn cells(&self) -> &[(u32, usize)] {
        &self.cells
    }

    /// Whether a clock output is watched.
    pub(super) const fn watches_clocks(&self) -> bool {
        self.clocks
    }

    /// Output port `port` was evaluated and read the words `mask`: a watched port whose bits differ takes the new
    /// ones and marks the change.
    #[inline]
    pub(super) fn check(&mut self, port: usize, mask: &[(u32, u64)]) {
        let bits = &mut self.ports[port];
        if bits.is_empty() {
            return;
        }
        self.changed |= read_bits(&self.cells, mask, bits);
    }

    /// Whether a watched port's bits changed since the last call.
    pub(super) const fn take_changed(&mut self) -> bool {
        std::mem::replace(&mut self.changed, false)
    }
}

/// The `len` bits of `bits` with a clear bit inserted at `at`: the bits before it keep their places, the ones from it
/// move up by one.
fn with_clear_bit(bits: &[u64], at: usize, len: usize) -> Box<[u64]> {
    let mut grown = vec![0; len.div_ceil(64).max(bits.len())];
    for k in (0..len).filter(|&k| k != at) {
        let old = if k < at { k } else { k - 1 };
        let set = bits[old / 64] & (1 << (old % 64)) != 0;
        grown[k / 64] |= u64::from(set) << (k % 64);
    }
    grown.into()
}

/// Sets bit `k` of `bits` where `mask` holds cell `k` of `cells` and clears it elsewhere; whether a bit changed.
/// `cells` is sorted by cell and `mask` by word, so one pass over both finds every cell's word.
fn read_bits(cells: &[(u32, usize)], mask: &[(u32, u64)], bits: &mut [u64]) -> bool {
    let mut changed = false;
    let mut words = mask.iter().peekable();
    for (k, &(cell, _)) in cells.iter().enumerate() {
        let (w, bit) = (cell / 64, 1 << (cell % 64));
        while words.next_if(|&&(at, _)| at < w).is_some() {}
        let read = words
            .peek()
            .is_some_and(|&&(at, held)| at == w && held & bit != 0);
        let (word, mine) = (&mut bits[k / 64], 1 << (k % 64));
        changed |= (*word & mine != 0) != read;
        *word = if read { *word | mine } else { *word & !mine };
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::PolledReads;

    /// Cells 3 (input 1) and 70 (input 0); port 0 watched.
    fn two_cells() -> PolledReads {
        let mut reads = PolledReads::new(2, 2);
        reads.note(Some(70), 0);
        reads.note(Some(3), 1);
        reads.note(Some(3), 1);
        reads
    }

    fn watched(reads: &mut PolledReads, port: usize, mask: &[(u32, u64)]) -> Vec<usize> {
        let mut seen = Vec::new();
        reads.watch(port, Some(mask), &mut |input| seen.push(input));
        seen
    }

    #[test]
    fn a_watch_hands_the_polled_inputs_the_mask_holds_in_cell_order() {
        let mut reads = two_cells();
        assert_eq!(watched(&mut reads, 0, &[(0, 1 << 3), (1, 1 << 6)]), [1, 0]);
        assert_eq!(
            watched(&mut reads, 1, &[(0, 1 << 4), (1, 1 << 7)]),
            Vec::<usize>::new()
        );
        assert_eq!(watched(&mut reads, 1, &[(1, 1 << 6)]), [0]);
    }

    #[test]
    fn an_evaluation_of_a_watched_port_marks_a_changed_read_set_once() {
        let mut reads = two_cells();
        watched(&mut reads, 0, &[(0, 1 << 3)]);
        reads.check(0, &[(0, 1 << 3 | 1)]);
        assert!(!reads.take_changed(), "the same polled cells");
        reads.check(0, &[(0, 1 << 3), (1, 1 << 6)]);
        assert!(reads.take_changed(), "cell 70 joined the read set");
        assert!(!reads.take_changed(), "taken");
        reads.check(0, &[(1, 1 << 6)]);
        assert!(reads.take_changed(), "cell 3 left it");
    }

    #[test]
    fn a_watch_of_a_port_past_the_value_ports_watches_a_clock_output() {
        // One value port, then a stream port and a clock port: only the clock port's watch counts.
        let mut reads = PolledReads::new(1, 3);
        reads.note(Some(3), 0);
        watched(&mut reads, 0, &[(0, 1 << 3)]);
        assert!(!reads.watches_clocks(), "a value port");
        assert_eq!(watched(&mut reads, 2, &[(0, 1 << 3)]), [0]);
        assert!(reads.watches_clocks(), "the clock port");
        reads.check(2, &[]);
        assert!(reads.take_changed(), "the clock stopped reading cell 3");
    }

    #[test]
    fn a_cell_outside_the_row_is_not_noted() {
        let mut reads = PolledReads::new(1, 1);
        reads.note(None, 0);
        assert_eq!(
            watched(&mut reads, 0, &[(0, u64::MAX)]),
            Vec::<usize>::new()
        );
    }

    #[test]
    fn an_unwatched_port_is_not_checked() {
        let mut reads = two_cells();
        reads.check(1, &[(0, 1 << 3)]);
        assert!(!reads.take_changed());
    }

    #[test]
    fn a_cell_noted_before_a_read_one_keeps_the_read_bit_with_its_cell() {
        let mut reads = PolledReads::new(1, 1);
        reads.note(Some(70), 0);
        assert_eq!(watched(&mut reads, 0, &[(1, 1 << 6)]), [0]);
        reads.note(Some(3), 1);
        reads.check(0, &[(1, 1 << 6)]);
        assert!(
            !reads.take_changed(),
            "cell 70 is still read, cell 3 still not"
        );
    }

    #[test]
    fn a_cell_noted_after_a_watch_takes_a_new_bit_of_the_watched_port() {
        let mut reads = PolledReads::new(1, 1);
        assert_eq!(watched(&mut reads, 0, &[(0, 1)]), Vec::<usize>::new());
        for cell in 0..65 {
            reads.note(Some(cell), usize::try_from(cell).unwrap_or(0));
        }
        reads.check(0, &[(0, 1), (1, 1)]);
        assert!(reads.take_changed(), "cells 0 and 64 are read");
        reads.check(0, &[(0, 1), (1, 1)]);
        assert!(!reads.take_changed());
    }
}
