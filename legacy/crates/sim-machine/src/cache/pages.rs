//! The pages of the page view (memory-access.md "Three views of the one cache"): every JIT page wholly inside a
//! memory region, fixed at build, has one index ([`PageIndex`]); the start makes the pages of the lists with no step
//! fast (`system::learn_plain_pages`), and the places of the CPU's accesses the others (`system::learn_place_page`).
//! Within one region (a placement) the indices run with the page numbers, so a run of its pages is a run of indices
//! ([`PageRun`]). Only this module builds either, so every index names a page of the view, and every run stays inside
//! one placement. The regions don't overlap in the 32-bit address space, so the view has at most 2^20 pages and an
//! index fits a `u32`.

use std::ops::Range;

use sim_periph::EntryIndex;

use crate::system::whole_pages;

/// The index of a JIT page of the page view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PageIndex(u32);

impl PageIndex {
    /// The position in the page view's per-page state.
    pub(super) const fn get(self) -> usize {
        self.0 as usize
    }
}

/// `len` JIT pages from the page numbered `page`, inside one placement, at the indices from `first`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PageRun {
    first: u32,
    page: u32,
    len: u32,
}

impl PageRun {
    /// The run of the one page numbered `page`, at index `i`.
    pub(super) const fn one(i: PageIndex, page: u32) -> Self {
        Self {
            first: i.0,
            page,
            len: 1,
        }
    }

    /// The number of the first page.
    pub(crate) const fn start(&self) -> u32 {
        self.page
    }

    /// The number of the page after the last one.
    pub(crate) const fn end(&self) -> u32 {
        self.page + self.len
    }

    /// The number of its pages.
    pub(crate) const fn len(self) -> u32 {
        self.len
    }

    /// Whether the run has no page.
    pub(crate) const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The run cut before the page numbered `at` (held to the run's pages): the pages before it, and the rest.
    pub(crate) fn split_at(self, at: u32) -> (Self, Self) {
        let n = at.clamp(self.page, self.end()) - self.page;
        let before = Self { len: n, ..self };
        let rest = Self {
            first: self.first + n,
            page: self.page + n,
            len: self.len - n,
        };
        (before, rest)
    }

    /// The pages of the run that `pages` numbers, a run too (empty where none is).
    pub(crate) fn within(self, pages: Range<u32>) -> Self {
        let (_, rest) = self.split_at(pages.start);
        rest.split_at(pages.end).0
    }

    /// The page entries of the run's pages, as few as name them ([`EntryIndex::pages`]): the cells that the walks that
    /// taught the pages read list these, so a run of pages that read the same cells is one reader. An empty run has
    /// none.
    pub(crate) fn entries(self) -> impl Iterator<Item = EntryIndex> {
        let last = self.len.checked_sub(1).map(|more| self.first + more);
        last.into_iter()
            .flat_map(move |last| EntryIndex::pages(self.first..=last))
    }

    /// Each page of the run: its index and its number.
    pub(crate) fn pages(self) -> impl Iterator<Item = (PageIndex, u32)> {
        (0..self.len).map(move |k| (PageIndex(self.first + k), self.page + k))
    }
}

/// The placements of the page view, by page number: each one's pages and the index of its first page.
#[derive(Debug)]
pub(super) struct Placements {
    placements: Vec<(Range<u32>, u32)>,
}

impl Placements {
    /// The whole JIT pages of every memory region of `regions` (base and size; they don't overlap): the page view has
    /// every page a region holds, whichever output reaches it, so a page no place made fast stays slow.
    pub(super) fn of_regions(regions: &[(u32, u32)]) -> Self {
        let mut sorted = regions.to_vec();
        sorted.sort_unstable();
        Self::of_spans(sorted.into_iter())
    }

    /// The whole JIT pages of the `(base, size)` spans `spans`, by base.
    fn of_spans(spans: impl Iterator<Item = (u32, u32)>) -> Self {
        let mut len = 0;
        let placements = spans
            .filter_map(|(base, size)| whole_pages(base, size))
            .map(|pages| {
                let first = len;
                len += pages.end - pages.start;
                (pages, first)
            })
            .collect();
        Self { placements }
    }

    /// Each page of the view in index order: its number.
    pub(super) fn numbers(&self) -> impl Iterator<Item = u32> + '_ {
        self.placements.iter().flat_map(|(pages, _)| pages.clone())
    }

    /// The index of the JIT page numbered `page`; `None` for a page outside every placement.
    pub(super) fn index(&self, page: u32) -> Option<PageIndex> {
        let after = self.placements.partition_point(|(p, _)| p.start <= page);
        let (pages, first) = &self.placements[after.checked_sub(1)?];
        pages
            .contains(&page)
            .then(|| PageIndex(first + (page - pages.start)))
    }

    /// The run of all pages of placement `k`; `None` past the last.
    pub(super) fn placement(&self, k: usize) -> Option<PageRun> {
        self.placements.get(k).map(|(pages, first)| PageRun {
            first: *first,
            page: pages.start,
            len: pages.end - pages.start,
        })
    }
}
