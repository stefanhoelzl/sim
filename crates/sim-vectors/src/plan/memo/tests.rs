//! A memo finds each key's own entry back, whatever the key: a number, a word, or bytes.

use super::*;

/// Keys that share their low or their high half each find their own entry; a key of bytes is hashed byte by byte.
#[test]
fn each_key_finds_its_own_entry() {
    let fields = [0x0000_000F, 0x0000_0F00, 0xF000_0000];
    let words = [0, 1, 0x1000, 0xF000_0000];
    let mut map: Map<u64, (u32, u32)> = Map::default();
    for f in fields {
        for w in words {
            map.insert(key(f, w), (f, w));
        }
    }
    for f in fields {
        for w in words {
            assert_eq!(map.get(&key(f, w)), Some(&(f, w)));
        }
    }
    let mut words: Map<u32, u32> = Map::default();
    words.extend([(1, 2), (2, 1)]);
    assert_eq!((words[&1], words[&2]), (2, 1));
    let mut named: Map<&str, usize> = Map::default();
    named.extend([("Rn", 0), ("Rm", 1)]);
    assert_eq!((named["Rn"], named["Rm"], named.get("Rd")), (0, 1, None));
}
