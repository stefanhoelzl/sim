use super::*;

/// The image entries `stores` hands over.
fn handed(stores: &mut InlineStores) -> Vec<EntryIndex> {
    let mut out = EntryReaders::default();
    stores.hand_over(&mut out);
    out.iter().collect()
}

#[test]
fn a_reader_of_a_listed_cell_loses_every_entry_of_that_cell_and_no_other() {
    let mut stores = InlineStores::default();
    stores.add(70, 5);
    stores.add(70, 9);
    stores.add(70, 5);
    stores.add(71, 3);
    assert!(!stores.any_lost());
    stores.read(1, 1 << 6);
    assert!(stores.any_lost());
    assert_eq!(
        handed(&mut stores),
        [EntryIndex::Image(5), EntryIndex::Image(9)],
        "both aliases' entries, once each"
    );
    assert!(!stores.any_lost(), "the hand-over empties the list");
    stores.read(1, 1 << 6);
    assert!(!stores.any_lost(), "a lost cell loses nothing again");
    stores.read(7, u64::MAX);
    assert!(!stores.any_lost(), "a word past every listed cell");
    stores.read(1, 1 << 7);
    assert_eq!(handed(&mut stores), [EntryIndex::Image(3)]);
    assert!(stores.is_empty());
}

#[test]
fn a_direct_memo_loses_every_entry() {
    let mut stores = InlineStores::default();
    stores.lose_all();
    assert!(!stores.any_lost(), "nothing listed, nothing lost");
    stores.add(2, 1);
    stores.add(130, 4);
    assert!(!stores.is_empty());
    stores.lose_all();
    assert_eq!(
        handed(&mut stores),
        [EntryIndex::Image(1), EntryIndex::Image(4)]
    );
    stores.read(0, u64::MAX);
    stores.read(2, u64::MAX);
    assert!(!stores.any_lost(), "every cell left the list");
}
