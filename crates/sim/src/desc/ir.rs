//! The description IR: what `#[ir]` translates a function into, at compile time.
//!
//! A root is a list of [`Node`]s in program order. A node's operands are the indices of earlier nodes, its value
//! its result. Control flow is structured: [`Op::If`] opens a branch, [`Op::Else`] and [`Op::EndIf`] close it, and
//! the `If` and `Else` nodes hold the index of the node that ends their branch. A value made inside a branch isn't
//! used after it; what a branch gives goes through a variable ([`Op::Var`], [`Op::VarSet`], [`Op::VarGet`]), the IR's
//! one non-SSA construct.
//!
//! A [`Builder`] of fixed capacity collects the nodes in `const fn`s; the handles [`V`] and [`Var`] are typed by
//! their value type, so a type error in a description is a Rust type error at its line.

use core::marker::PhantomData;

use crate::memory::{Align, Width};

/// The most nodes of one root.
pub const CAPACITY: usize = 2048;

/// The deepest nesting of branches.
pub const DEPTH: usize = 32;

/// The two-operand ops. A result is masked to the node's width.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BinOp {
    /// The wrapping sum.
    Add,
    /// The wrapping difference.
    Sub,
    /// The low word of the product.
    Mul,
    /// The high word of the unsigned 64-bit product.
    MulHighUnsigned,
    /// The high word of the signed 64-bit product.
    MulHighSigned,
    /// The unsigned quotient, 0 for a divisor of 0.
    DivUnsigned,
    /// The signed quotient rounded toward zero, 0 for a divisor of 0; `i32::MIN / -1` is `i32::MIN`.
    DivSigned,
    /// Bitwise and.
    And,
    /// Bitwise or.
    Or,
    /// Bitwise exclusive or.
    Xor,
    /// Shift left; an amount of 32 or more gives 0.
    Shl,
    /// Logical shift right; an amount of 32 or more gives 0.
    Shr,
    /// Arithmetic shift right of a word; an amount of 32 or more gives the sign in every bit.
    Asr,
    /// Equal.
    Eq,
    /// Not equal.
    Ne,
    /// Less, unsigned.
    Less,
    /// Less or equal, unsigned.
    LessEqual,
    /// Less, signed words.
    LessSigned,
}

/// What a node does; its operands are [`Node::a`], [`Node::b`], and [`Node::c`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Op {
    /// A constant.
    Const(u32),
    /// The instance's argument word at this index.
    Arg(u8),
    /// The root's value input at this index: `step`'s instruction length.
    Input(u8),
    /// The state word at this index.
    Get(u16),
    /// Writes `a` into the state word at this index.
    Set(u16),
    /// The register `a` of the register file at this base.
    GetRegister(u16),
    /// Writes `b` into the register `a` of the register file at this base.
    SetRegister(u16),
    /// `a op b`.
    Binary(BinOp),
    /// `!a`, masked to the width.
    Not,
    /// `if a { b } else { c }`, both evaluated.
    Select,
    /// The zero-extended value at address `a`; a fault ends the instruction, its earlier state writes kept.
    Load(Width, Align),
    /// Writes `b` at address `a`; a fault ends the instruction, its earlier state writes kept.
    Store(Width, Align),
    /// Opens a branch taken if `a`; `c` is the index of its `Else` or `EndIf`.
    If,
    /// Ends the taken branch and opens the other; `c` is the index of its `EndIf`.
    Else,
    /// Closes a branch.
    EndIf,
    /// A variable, uninitialized.
    Var,
    /// Writes `b` into the variable `a`.
    VarSet,
    /// The value of the variable `a`.
    VarGet,
    /// Runs the root's IR argument at this index.
    Call(u8),
    /// Ends the run with the ISA's exception kind `a`, until exception entry exists.
    Raise,
    /// The instruction is UNPREDICTABLE: it ends, and the evaluator's caller resolves it.
    Unpredictable,
}

/// One node: its op, the width of its value in bits, and up to three operands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Node {
    /// The op.
    pub op: Op,
    /// The width of the value in bits, 0 for a node without one.
    pub width: u8,
    /// The first operand.
    pub a: u16,
    /// The second operand.
    pub b: u16,
    /// The third operand, or the end of a branch.
    pub c: u16,
}

/// The node a builder holds before it is filled.
const EMPTY: Node = Node {
    op: Op::EndIf,
    width: 0,
    a: 0,
    b: 0,
    c: 0,
};

/// A value of type `T` in the IR under construction: the index of the node that computes it.
#[derive(Debug)]
pub struct V<T> {
    index: u16,
    ty: PhantomData<fn() -> T>,
}

impl<T> Clone for V<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for V<T> {}

impl<T> V<T> {
    /// The handle of node `index`.
    pub(crate) const fn at(index: u16) -> Self {
        Self {
            index,
            ty: PhantomData,
        }
    }

    /// The node index.
    #[must_use]
    pub const fn index(self) -> u16 {
        self.index
    }
}

/// A variable of type `T`: the index of its [`Op::Var`] node.
#[derive(Debug)]
pub struct Var<T> {
    index: u16,
    ty: PhantomData<fn() -> T>,
}

impl<T> Clone for Var<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Var<T> {}

impl<T> Var<T> {
    /// The variable of node `index`.
    pub(crate) const fn at(index: u16) -> Self {
        Self {
            index,
            ty: PhantomData,
        }
    }

    /// The node index.
    #[must_use]
    pub const fn index(self) -> u16 {
        self.index
    }
}

/// The nodes of a root under construction.
#[derive(Clone, Debug)]
pub struct Builder {
    nodes: [Node; CAPACITY],
    len: u16,
    /// The open `If` and `Else` nodes, innermost last.
    open: [u16; DEPTH],
    depth: u8,
}

impl Default for Builder {
    fn default() -> Self {
        Self::new()
    }
}

impl Builder {
    /// An empty builder.
    #[must_use]
    #[expect(
        clippy::large_stack_arrays,
        reason = "a builder lives in const evaluation, and once per root built at run time by a test"
    )]
    pub const fn new() -> Self {
        Self {
            nodes: [EMPTY; CAPACITY],
            len: 0,
            open: [0; DEPTH],
            depth: 0,
        }
    }

    /// The number of nodes.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.len as usize
    }

    /// Whether there are no nodes.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The nodes so far.
    #[must_use]
    pub fn nodes(&self) -> &[Node] {
        &self.nodes[..self.len()]
    }

    /// The first `N` nodes; `N` is [`Builder::len`].
    ///
    /// # Panics
    /// If `N` isn't the length or a branch is open: at compile time, where a root is built.
    #[must_use]
    pub const fn shrink<const N: usize>(&self) -> [Node; N] {
        // compile-time: the shrunk root's length.
        assert!(
            N == self.len() && self.depth == 0,
            "shrink: the length isn't the builder's, or a branch is open"
        );
        let mut out = [EMPTY; N];
        let mut i = 0;
        while i < N {
            out[i] = self.nodes[i];
            i += 1;
        }
        out
    }

    /// Appends a node; its index.
    ///
    /// # Panics
    /// If the builder holds [`CAPACITY`] nodes: at compile time, where a root is built.
    pub(crate) const fn push(&mut self, op: Op, width: u8, (a, b, c): (u16, u16, u16)) -> u16 {
        // compile-time: the builder's capacity.
        assert!(
            self.len() < CAPACITY,
            "a root needs more nodes than CAPACITY"
        );
        self.nodes[self.len()] = Node { op, width, a, b, c };
        self.len += 1;
        self.len - 1
    }

    /// Opens the branch of node `index`.
    ///
    /// # Panics
    /// If branches nest deeper than [`DEPTH`]: at compile time, where a root is built.
    pub(crate) const fn open(&mut self, index: u16) {
        // compile-time: the nesting depth.
        assert!(
            (self.depth as usize) < DEPTH,
            "branches nest deeper than DEPTH"
        );
        self.open[self.depth as usize] = index;
        self.depth += 1;
    }

    /// Closes the innermost branch at the last node: its `If` or `Else` node holds the last node's index.
    pub(crate) const fn close(&mut self) {
        self.depth -= 1;
        let open = self.open[self.depth as usize] as usize;
        self.nodes[open].c = self.len - 1;
    }
}

/// A root of IR in the context `C`, the ISA, with the inputs `In` and the result `Out`.
///
/// A root is an operation (`Ir<I::Isa, I, ()>`), an ISA's `step` (`Ir<Isa, (Ir<Isa, (), ()>, Word), ()>`: the
/// operation and the length in bytes), or its `reset` (`Ir<Isa, (), ()>`).
///
/// `#[ir]` and `#[instruction]` write the fields; they aren't for an ISA author.
#[derive(Debug)]
pub struct Ir<C, In, Out> {
    /// The nodes, built at compile time.
    #[doc(hidden)]
    pub nodes: &'static [Node],
    /// The function that builds the nodes, for a build at run time.
    #[doc(hidden)]
    pub build: fn(&mut Builder),
    /// The context, the inputs, and the result.
    #[doc(hidden)]
    pub signature: PhantomData<fn(C, In) -> Out>,
}

impl<C, In, Out> Clone for Ir<C, In, Out> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<C, In, Out> Copy for Ir<C, In, Out> {}

impl<C, In, Out> Ir<C, In, Out> {
    /// The nodes, built at compile time.
    #[must_use]
    pub const fn nodes(&self) -> &'static [Node] {
        self.nodes
    }

    /// The nodes built again, at run time: the same nodes as [`Ir::nodes`].
    #[must_use]
    pub fn build(&self) -> Vec<Node> {
        let mut builder = Builder::new();
        (self.build)(&mut builder);
        builder.nodes().to_vec()
    }

    /// The root as the IR argument of a `step`: its inputs are the instance's.
    #[must_use]
    pub const fn erase_input(self) -> Ir<C, (), Out> {
        Ir {
            nodes: self.nodes,
            build: self.build,
            signature: PhantomData,
        }
    }
}
