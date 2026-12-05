//! The bus's route: the window of an address among the sorted windows of a chip's description, found by compares
//! against constants that the compiler builds in (specs/planned/memory-access/route.md, "How it works").
//!
//! A list of windows is a [`List`]: its [`Keys`], the windows' bases ascending and each window's index in the
//! description. The tree is a type per node, [`Whole`], then [`Below`] and [`Above`] of a node; each node's function
//! is a constant of [`Node`], a leaf's or a split's, so that the compiler instantiates no node below a leaf and each
//! split compares the address with an immediate. [`find`] visits the leaf of the last window whose base is at or below
//! the address, or of the first window; the visitor's window check decides whether that window holds the access.
//!
//! ```text
//!  find ──► Whole: addr < pivot? ──yes──► Below ──► ... ──► leaf: Visit::leaf::<N>
//!                        │ no
//!                        ▼
//!                      Above ──► ... ──► leaf: Visit::leaf::<N>
//!  (no window: Visit::none)
//! ```

use core::marker::PhantomData;

/// The most targets a chip describes, and so the most windows of a tree.
pub(super) const MOST: usize = 512;

/// The windows of a tree: `len` of them, their bases ascending, and each one's index in the description.
pub(super) struct Keys {
    pub(super) bases: [u32; MOST],
    pub(super) indices: [u16; MOST],
    pub(super) len: usize,
}

/// A list of windows that a tree searches.
pub(super) trait List {
    /// Its keys.
    const KEYS: Keys;
}

/// A node of the tree: the windows `LO..HI` of its list.
pub(super) trait Span {
    /// The list.
    type Of: List;
    /// The first window.
    const LO: usize;
    /// The window past the last.
    const HI: usize;
}

/// The root: every window of the list `L`.
pub(super) struct Whole<L>(PhantomData<L>);

impl<L: List> Span for Whole<L> {
    type Of = L;
    const LO: usize = 0;
    const HI: usize = L::KEYS.len;
}

/// The lower half of the node `P`, below its split point.
pub(super) struct Below<P>(PhantomData<P>);

impl<P: Span> Span for Below<P> {
    type Of = P::Of;
    const LO: usize = P::LO;
    const HI: usize = P::LO + (P::HI - P::LO) / 2;
}

/// The upper half of the node `P`, from its split point.
pub(super) struct Above<P>(PhantomData<P>);

impl<P: Span> Span for Above<P> {
    type Of = P::Of;
    const LO: usize = P::LO + (P::HI - P::LO) / 2;
    const HI: usize = P::HI;
}

/// What a leaf does with its window.
pub(super) trait Visit {
    /// The answer.
    type Out;
    /// The leaf of the node `N`, its one window the window `N::LO` of its list.
    fn leaf<N: Span>(self) -> Self::Out;
    /// A list without a window.
    fn none(self) -> Self::Out;
}

/// The function of the node `N` for the visitor `V`, and its pivot.
struct Node<N, V>(PhantomData<(N, V)>);

impl<N: Span, V: Visit> Node<N, V> {
    /// A split's where the node has two windows or more, a leaf's where one, and none's where none: picked by the
    /// compiler, so that no node below a leaf is built.
    const FIND: fn(u32, V) -> V::Out = match N::HI - N::LO {
        0 => none::<V>,
        1 => leaf::<N, V>,
        _ => split::<N, V>,
    };
    /// The base a split compares with: the first of its upper half.
    const PIVOT: u32 = <N::Of as List>::KEYS.bases[N::LO + (N::HI - N::LO) / 2];
}

/// A leaf: its one window.
#[inline]
fn leaf<N: Span, V: Visit>(_: u32, visit: V) -> V::Out {
    visit.leaf::<N>()
}

/// No window.
#[inline]
fn none<V: Visit>(_: u32, visit: V) -> V::Out {
    visit.none()
}

/// A split: the half whose windows can hold `addr`.
#[inline]
fn split<N: Span, V: Visit>(addr: u32, visit: V) -> V::Out {
    if addr < Node::<N, V>::PIVOT {
        (Node::<Below<N>, V>::FIND)(addr, visit)
    } else {
        (Node::<Above<N>, V>::FIND)(addr, visit)
    }
}

/// The leaf of the last window of the list `L` whose base is at or below `addr`, or of the first window, visited by
/// `visit`; [`Visit::none`] for a list without a window.
#[inline]
pub(super) fn find<L: List, V: Visit>(addr: u32, visit: V) -> V::Out {
    (Node::<Whole<L>, V>::FIND)(addr, visit)
}
