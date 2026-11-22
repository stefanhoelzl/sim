//! Unit tests of the register block expansion (its use in a real crate is in `tests/compile/module` and every
//! `#[model]` model).

use super::*;

fn run(input: &str) -> String {
    register_block(input.parse().unwrap()).to_string()
}

#[track_caller]
fn fails(input: &str, message: &str) {
    let out = run(input);
    assert!(out.contains("compile_error"), "{out}");
    assert!(out.contains(message), "`{out}` lacks `{message}`");
}

const HEAD: &str = "/// Doc.\npub(crate) struct R;";

#[test]
fn registers_and_arrays_get_consecutive_indices() {
    let out = run(&format!(
        "{HEAD} /// A doc.\nA @ 0x10 = d(1); B[3] @ 0x20 = d(2); C[2] @ 0x40, stride 8 = d(3);"
    ));
    for part in [
        "# [doc = \" A doc.\"] pub (crate) const A : :: sim_periph :: regs :: RegId = :: sim_periph :: regs :: RegId { index : 0usize , offset : 0x10 ,",
        "# [doc = \"`B[3]` at offset 0x20, stride 4.\"] pub (crate) const B : :: sim_periph :: regs :: RegArray = :: sim_periph :: regs :: RegArray { first : 1usize , len : 3usize , offset : 0x20 , stride : 4u32 ,",
        "first : 4usize , len : 2usize , offset : 0x40 , stride : 8u32",
        "const DESC : :: sim_periph :: regs :: RegDesc = d (3) ; DESC . writable () != 0",
        "storage : :: sim_periph :: regs :: RegStorage < 6usize , 1usize > ,",
        "0x10 => :: core :: option :: Option :: Some (0usize) ,",
        "0x28 => :: core :: option :: Option :: Some (3usize) ,",
        "0x48 => :: core :: option :: Option :: Some (5usize) ,",
        "const EXTENT : u32 = 0x4C ;",
        "RegDesc { name : \"B\" , offset : 0x24 , .. d (2) }",
        "RegDesc { name : \"C\" , offset : 0x48 , .. d (3) }",
        "# [doc = \" Doc.\"] pub (crate) struct R",
    ] {
        assert!(out.contains(part), "`{part}` missing in {out}");
    }
    assert!(!out.contains("compile_error"), "{out}");
}

#[test]
fn an_empty_block_has_no_registers() {
    let out = run(HEAD);
    assert!(
        out.contains("storage : :: sim_periph :: regs :: RegStorage < 0usize , 1usize > ,"),
        "{out}"
    );
    assert!(out.contains("const EXTENT : u32 = 0x0 ;"), "{out}");
}

#[test]
fn layout_errors() {
    fails(
        &format!("{HEAD} A @ 0x10 = d; A @ 0x14 = d;"),
        "register declared twice",
    );
    fails(
        &format!("{HEAD} A @ 0x10 = d; B[2] @ 0x0C = d;"),
        "offset 0x10 is also covered by A",
    );
    fails(&format!("{HEAD} A @ 0x12 = d;"), "word aligned");
    fails(&format!("{HEAD} A[0] @ 0x10 = d;"), "at least one element");
    fails(
        &format!("{HEAD} A[2] @ 0x10, stride 6 = d;"),
        "non-zero multiple of 4",
    );
    fails(
        &format!("{HEAD} A[2] @ 0x10, stride 0 = d;"),
        "non-zero multiple of 4",
    );
    fails(
        &format!("{HEAD} A[2] @ 0xFFFF_FFF8 = d;"),
        "leaves the 32-bit window",
    );
    fails(
        &format!("{HEAD} A @ 0xFFFF_FFFC = d;"),
        "the register leaves the 32-bit window",
    );
    fails(
        &format!("{HEAD} A[1073741825] @ 0x0 = d;"),
        "leaves the 32-bit window",
    );
    fails(
        &format!("{HEAD} A[4294967297] @ 0x0 = d;"),
        "leaves the 32-bit window",
    );
}

#[test]
fn syntax_errors() {
    fails("pub fn R;", "expected `struct`");
    fails("/// Doc.\npub struct R", "expected `;`");
    fails("/// Doc.\npub struct R(I: A, B);", "expected `;`");
    fails(&format!("{HEAD} A = d;"), "expected `@`");
    fails(&format!("{HEAD} A @ 0x10 d;"), "expected `=`");
    fails(&format!("{HEAD} A @ 0x10 = d"), "expected `;`");
    fails(
        &format!("{HEAD} A[x] @ 0x10 = d;"),
        "expected integer literal",
    );
    fails("/// Doc.\npub struct ;", "expected identifier");
    fails(&format!("{HEAD} @ 0x10 = d;"), "expected identifier");
    fails(&format!("{HEAD} A @ x = d;"), "expected integer literal");
    fails(
        &format!("{HEAD} A @ 0x1_0000_0000 = d;"),
        "number too large",
    );
    fails(&format!("{HEAD} A[2] @ 0x10, 8 = d;"), "expected `=`");
    fails(
        &format!("{HEAD} A[2] @ 0x10, stride x = d;"),
        "expected integer literal",
    );
    fails(
        &format!("{HEAD} A[2] @ 0x10, stride 0x1_0000_0000 = d;"),
        "number too large",
    );
    fails(&format!("{HEAD} A @ 0x10 = ;"), "expected an expression");
    fails("# pub struct R;", "expected square brackets");
    fails("pub(in) struct R;", "expected");
    fails(
        &format!("{HEAD} # A @ 0x10 = d;"),
        "expected square brackets",
    );
    fails(
        &format!("{HEAD} A[99999999999999999999999] @ 0x10 = d;"),
        "number too large",
    );
}

#[test]
fn blocks_construct_with_their_reset_values() {
    let out = run(&format!("{HEAD} A @ 0x0 = d(1);"));
    for part in [
        "pub (crate) fn new () -> Self { static RESET : [u32 ; 1usize] = :: sim_periph :: __private :: reset_values \
         (& R_DESCS , & < R as :: sim_periph :: __private :: StorageShape < 1usize >> :: REGISTERS ,) ; Self { storage \
         : :: sim_periph :: regs :: RegStorage :: new :: < Self > (& RESET) } }",
        "fn default () -> Self { Self :: new () }",
        "const COUNT : usize = 1usize ;",
    ] {
        assert!(out.contains(part), "`{part}` missing in {out}");
    }
}

#[test]
fn register_attributes_are_kept_on_the_constant() {
    let out = run(&format!("{HEAD} /// A.\n#[cfg(test)] A @ 0x0 = d;"));
    assert!(
        out.contains("# [doc = \" A.\"] # [cfg (test)] pub (crate) const A"),
        "{out}"
    );
}

#[test]
fn the_descriptor_static_is_named_after_the_block_in_snake_case() {
    for (name, module) in [
        ("UsartRegs", "usart_regs"),
        ("Regs", "regs"),
        ("UsartV4Regs", "usart_v4_regs"),
        ("ICacheRegs", "icache_regs"),
        ("r", "r"),
    ] {
        assert_eq!(snake(name), module);
    }
}

#[test]
fn each_word_gets_one_cell_whatever_its_fields() {
    let out = run(&format!(
        "{HEAD} A @ 0x0, fields [0x1, 0x6] = d(1); B[2] @ 0x10, stride 8, fields [0xF0] = d(2); \
         C @ 0x20 = d(3);"
    ));
    for part in [
        "storage : :: sim_periph :: regs :: RegStorage < 4usize , 1usize > ,",
        "impl :: sim_periph :: __private :: CellsSeal for R { }",
        "impl :: sim_periph :: Cells for R { fn visit_cells (& mut self , v : & mut :: sim_periph :: CellVisitor < '_ >) \
         { self . storage . visit_cells :: < Self > (v) ; } }",
        "fn value (& self , index : usize) -> :: sim_periph :: regs :: RegValue { self . storage . value :: < Self > \
         (index) }",
        "fn reg_mut (& mut self , index : usize) -> :: sim_periph :: regs :: RegMut < '_ > { let descs = :: sim_periph \
         :: __private :: RegisterBlock :: descs (self) ; self . storage . reg_mut :: < Self > (index , descs) }",
        "fn begin_write (& mut self , index : usize) { self . storage . begin_write (index) ; }",
        "fn field_bits (& self , index : usize , mask : u32) -> u32 { self . storage . field_bits :: < Self > (index , \
         mask) }",
        "fn put_field (& mut self , index : usize , mask : u32 , bits : u32) { let descs = :: sim_periph :: __private \
         :: RegisterBlock :: descs (self) ; self . storage . put_field :: < Self > (index , mask , bits , descs) ; }",
        "fn end_write (& mut self) -> (u32 , u32) { self . storage . end_write () }",
        "stride : 8u32",
    ] {
        assert!(out.contains(part), "`{part}` missing in {out}");
    }
}

#[test]
fn field_list_errors() {
    fails(
        &format!("{HEAD} A @ 0x0, fields [0x3, 0x2] = d;"),
        "a field mask shares no bit with another field",
    );
    fails(
        &format!("{HEAD} A @ 0x0, fields 1 = d;"),
        "expected square brackets",
    );
    fails(
        &format!("{HEAD} A @ 0x0, fields [x] = d;"),
        "expected integer literal",
    );
    fails(
        &format!("{HEAD} A @ 0x0, fields [0x1_0000_0000] = d;"),
        "number too large",
    );
}

/// A copy, equality, the diagnostic output, the saved form, and the drop are the storage's, for the block (a copy
/// of a `RegStorage` has no place, its equality compares the words and locks, and its drop records the replacement
/// of the field cells): the struct holds the storage alone.
#[test]
fn copy_and_equality_are_those_of_the_storage() {
    let out = run(&format!("{HEAD} A @ 0x0 = d(1);"));
    for part in [
        "pub (crate) struct R { # [doc = r\" The words in the block's register image, their write-once locks, the \
         places of their cells, and\"] # [doc = r\" the register write in progress.\"] storage : :: sim_periph :: regs \
         :: RegStorage < 1usize , 1usize > , }",
        "impl :: core :: fmt :: Debug for R { fn fmt (& self , f : & mut :: core :: fmt :: Formatter < '_ >) -> :: \
         core :: fmt :: Result { self . storage . debug :: < Self > (\"R\" , f) } }",
        "impl :: core :: clone :: Clone for R { fn clone (& self) -> Self { Self { storage : self . storage . copy :: \
         < Self > () } } }",
        "impl :: core :: cmp :: PartialEq for R { fn eq (& self , other : & Self) -> bool { self . storage . same :: < \
         Self > (& other . storage) } }",
        "impl :: core :: cmp :: Eq for R { }",
        "self . storage . save :: < Self , Z > (serializer)",
        ":: sim_periph :: regs :: RegStorage :: load :: < Self , D > (deserializer) . map (| storage | Self { \
         storage })",
        "impl :: core :: ops :: Drop for R { fn drop (& mut self) { self . storage . drop_cells :: < Self > () ; } }",
    ] {
        assert!(out.contains(part), "`{part}` missing in {out}");
    }
}

/// The register image: each register's stored slot is its offset / 4, and the pages hold the stored words of the
/// extent and one view slot per register, at least one page.
#[test]
fn the_image_has_the_pages_of_the_stored_words_and_the_view_slots() {
    let out = run(&format!("{HEAD} A @ 0x10 = d(1); B[2] @ 0x20 = d(2);"));
    for part in [
        "impl :: sim_periph :: __private :: StorageShape < 3usize > for R { const REGISTERS : [usize ; 3usize] = \
         [0usize , 1usize , 2usize] ; const SLOTS : [u32 ; 3usize] = [4u32 , 8u32 , 9u32] ; const FIELDS : [u32 ; \
         3usize] = [1u32 , 1u32 , 1u32] ; }",
        "fn word_of (index : usize) -> :: core :: option :: Option < usize > { :: core :: option :: Option :: Some \
         (index) }",
        "const IMAGE_PAGES : usize = 1usize ;",
        "static WORDS : [u16 ; 10usize] = :: sim_periph :: __private :: image_words :: < 10usize , 3usize > (& [(4u16 \
         , 10u16) , (8u16 , 11u16) , (9u16 , 12u16)] ,) ;",
        "static LAYOUT : :: sim_periph :: __private :: SizedLayout < 1usize > =",
        "ImageLayout :: new (10u16 , & WORDS , & MASKS , & ALLOWS)",
    ] {
        assert!(out.contains(part), "`{part}` missing in {out}");
    }
    let pages = |offset: u32| {
        let out = run(&format!("{HEAD} A @ {offset:#X} = d(1);"));
        let pages = ["1usize", "2usize"]
            .map(|p| out.contains(&format!("const IMAGE_PAGES : usize = {p} ;")));
        pages.iter().position(|&p| p).map(|p| p + 1)
    };
    assert_eq!(
        pages(0xFF8),
        Some(1),
        "1 023 stored words and one view slot"
    );
    assert_eq!(
        pages(0xFFC),
        Some(2),
        "1 024 stored words and one view slot"
    );
    assert!(
        run(HEAD).contains("const IMAGE_PAGES : usize = 1usize ;"),
        "at least one page"
    );
}

/// An image mapping numbers the slots of a register image as `u16`: a block whose stored words plus view slots
/// exceed 65 536 is an error; at 65 536 (64 pages) it expands, its last view slot the layout's `u16` literal 65 535.
#[test]
fn a_register_image_has_at_most_65_536_slots() {
    let out = run(&format!("{HEAD} A @ 0x3FFF8 = d(1);"));
    for part in [
        "const IMAGE_PAGES : usize = 64usize ;",
        "(& [(65534u16 , 65535u16)] ,)",
        "ImageLayout :: new (65535u16 , & WORDS",
    ] {
        assert!(
            out.contains(part),
            "65 535 stored words and one view slot: `{part}` missing in {out}"
        );
    }
    fails(
        &format!("{HEAD} A @ 0x3FFFC = d(1);"),
        "the register image has 65537 slots",
    );
    fails(
        &format!("{HEAD} B @ 0x0 = d(1); A @ 0x3FFF8 = d(1);"),
        "the register image has 65537 slots",
    );
}

/// The block has one descriptor table, and the layout of its image comes from that table's store masks and
/// allowances.
#[test]
fn the_image_has_the_layout_of_the_descriptor_table() {
    let out = run(&format!("{HEAD} A @ 0x0 = d(1);"));
    for part in [
        "static R_DESCS : [:: sim_periph :: regs :: RegDesc ; 1usize] = [:: sim_periph :: regs :: RegDesc { name : \"A\" \
         , offset : 0x0 , .. d (1) }] ;",
        "fn descs (& self) -> & 'static [:: sim_periph :: regs :: RegDesc] { & R_DESCS }",
        "static MASKS : [u32 ; 1usize] = :: sim_periph :: __private :: image_masks (& R_DESCS) ;",
        "static ALLOWS : [u8 ; 1usize] = :: sim_periph :: __private :: image_allows (& R_DESCS) ;",
        "ImageLayout :: new (1u16 , & WORDS , & MASKS , & ALLOWS)",
        "self . storage . visit_image (& LAYOUT , visitor) ;",
    ] {
        assert!(out.contains(part), "`{part}` missing in {out}");
    }
}

/// The field cells of each storage word: the lowest bit of each field, 1 without a field list, repeated per
/// element of an array.
#[test]
fn each_word_has_the_cells_of_its_fields_lowest_bits() {
    let out = run(&format!(
        "{HEAD} A @ 0x0, fields [0x1, 0x6, 0xFFFF_FF00] = d; B[2] @ 0x8, fields [0xF0] = d; C @ 0x10 = d;"
    ));
    let part = "const FIELDS : [u32 ; 4usize] = [259u32 , 16u32 , 16u32 , 1u32] ;";
    assert!(out.contains(part), "`{part}` missing in {out}");
}

/// A served register (`, served`) keeps its index in the descriptor table and has no word: the words are the other
/// registers' elements, each with its register, slot, and fields; `word_of` maps a register to its word through a
/// table; the image still places every register at its slot.
#[test]
fn a_served_register_keeps_its_index_and_has_no_word() {
    let out = run(&format!(
        "{HEAD} A @ 0x0 = d(1); B[2] @ 0x10, served = d(2); C @ 0x20, fields [0x1, 0x6] = d(3);"
    ));
    for part in [
        "storage : :: sim_periph :: regs :: RegStorage < 2usize , 1usize > ,",
        "const REGISTERS : [usize ; 2usize] = [0usize , 3usize] ; const SLOTS : [u32 ; 2usize] = [0u32 , 8u32] ; \
         const FIELDS : [u32 ; 2usize] = [1u32 , 3u32] ;",
        "const COUNT : usize = 4usize ;",
        "first : 1usize , len : 2usize",
        "0x14 => :: core :: option :: Option :: Some (2usize) ,",
        "fn word_of (index : usize) -> :: core :: option :: Option < usize > { { const WORDS : [:: core :: option :: \
         Option < usize > ; 4usize] = [:: core :: option :: Option :: Some (0usize) , :: core :: option :: Option :: \
         None , :: core :: option :: Option :: None , :: core :: option :: Option :: Some (1usize)] ; WORDS [index] \
         } }",
        "image_words :: < 9usize , 4usize > (& [(0u16 , 9u16) , (4u16 , 10u16) , (5u16 , 11u16) , (8u16 , 12u16)] \
         ,)",
        "static RESET : [u32 ; 2usize]",
    ] {
        assert!(out.contains(part), "`{part}` missing in {out}");
    }
    assert!(!out.contains("compile_error"), "{out}");
}
