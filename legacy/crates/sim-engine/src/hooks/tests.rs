//! Cells and actions (profiling.md "Code hooks").

use super::*;

/// A cell block starts zero; adds and reads by index stay inside it, and past its end nothing happens.
#[test]
fn a_cell_block_starts_zero_and_adds_in_place() {
    let block = CellBlock::new(3);
    assert_eq!((block.len(), block.is_empty()), (3, false));
    assert_eq!(
        (0..3).map(|i| block.get(i)).collect::<Vec<_>>(),
        [Some(0); 3]
    );
    block.add(1, 5);
    block.add(1, 2);
    block.add(3, 9);
    assert_eq!((block.get(1), block.get(3)), (Some(7), None));
    assert!(CellBlock::cell(&block, 3).is_none());
    assert!(CellBlock::new(0).is_empty());
}

/// PROF1-30-cell-block-miri: what an action does through its cell and what the block's owner adds through `&self`
/// reach the same word, interleaved; a `Set` replaces it. The cell keeps its block alive after the owner drops it.
#[test]
fn actions_and_owner_adds_reach_the_same_word() {
    let block = CellBlock::new(2);
    let cell = CellBlock::cell(&block, 1).unwrap();
    Action::Add(cell.clone(), 3).run();
    block.add(1, 4);
    Action::Add(cell.clone(), 1).run();
    assert_eq!((cell.get(), block.get(1)), (8, Some(8)));
    Action::Set(cell.clone(), 0x0800_0010).run();
    assert_eq!(block.get(1), Some(0x0800_0010));
    assert_eq!(block.get(0), Some(0));
    let addr = cell.addr();
    drop(block);
    assert_eq!((cell.get(), cell.addr()), (0x0800_0010, addr));
}

/// The cells of one block have consecutive word addresses; an action names its cell.
#[test]
fn cells_are_consecutive_words() {
    let block = CellBlock::new(4);
    let (a, b) = (
        CellBlock::cell(&block, 0).unwrap(),
        CellBlock::cell(&block, 3).unwrap(),
    );
    assert_eq!(b.addr() - a.addr(), 3 * size_of::<u64>());
    assert_eq!(Action::Set(b.clone(), 1).cell().addr(), b.addr());
}

/// The blocks of installed actions are kept once each.
#[test]
fn pinned_blocks_are_kept_once() {
    let (x, y) = (CellBlock::new(1), CellBlock::new(1));
    let act = |b: &Arc<CellBlock>| Action::Add(CellBlock::cell(b, 0).unwrap(), 1);
    let mut pinned = Pinned::default();
    pinned.add(&[act(&x), act(&x)]);
    let mut other = Pinned::default();
    other.add(&[act(&y), act(&x)]);
    pinned.merge(other);
    assert_eq!(pinned.0.len(), 2);
    assert_eq!(Arc::strong_count(&x), 2);
}

/// Hooks without actions add none and have no clock; actions at a site come in the order they were pushed.
#[test]
fn no_hooks_add_nothing() {
    let unit = Unit { id: 1, start: 4 };
    assert!(Actions::at(&NoHooks, Site::BlockEntry { unit }).is_empty());
    NoHooks.installed(unit, 1, 1);
    assert!(NoHooks.worker_clock().is_none());
    let block = CellBlock::new(2);
    let mut actions = Actions::default();
    actions.push(Action::Add(CellBlock::cell(&block, 1).unwrap(), 1));
    actions.extend([Action::Set(CellBlock::cell(&block, 0).unwrap(), 2)]);
    let cells: Vec<usize> = actions.as_slice().iter().map(|a| a.cell().index).collect();
    assert_eq!(cells, [1, 0]);
    assert_eq!(actions.into_vec().len(), 2);
}
