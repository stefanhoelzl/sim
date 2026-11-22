//! The part listing of the full U585 assembly (`Machine::parts`, machine-description.md "Part listing"): it lists
//! every part the description holds, checked against the description's own text (no second list): its `Debug`
//! text, and the generated source of its Default Stubs, whose `Debug` text leaves out their parts.
#![expect(
    clippy::unwrap_used,
    reason = "a test: a failed unwrap is a test failure"
)]

use sim_board_stm32u585::{Board, Full};
use sim_periph_stm32::u585;
use sim_semihost::MemConsole;

/// The generated composite of the Default Stubs: one field `name: u585_stubs::module::Type` per stub.
const STUBS: &str = include_str!("../src/stubs_generated.rs");

/// The fields of the description's alternate `Debug` text that hold no part: the stubs ([`stubbed`]). The memories
/// show as `MemoryBlock(..)`, and the interconnects with the counts of their inputs and outputs, not as parts; the
/// bridges of the APB buses are parts of the peripheral buses' composite.
const NOT_PARTS: [&str; 1] = ["Stubs"];

/// The `(path, type suffix)` of every part in the description's alternate `Debug` text: a field `name: Type { .. }`
/// is a part, a field `name: Type {` a composite whose fields are its parts, `name.field`.
fn described(text: &str) -> Vec<(String, String)> {
    let mut parts = Vec::new();
    let mut composites: Vec<(usize, String)> = Vec::new();
    for line in text.lines() {
        let depth = line.len() - line.trim_start().len();
        let Some((name, value)) = line.trim_start().split_once(": ") else {
            continue;
        };
        composites.retain(|(d, _)| *d < depth);
        let mut path: Vec<&str> = composites.iter().map(|(_, n)| n.as_str()).collect();
        path.push(name);
        if let Some(model) = value.strip_suffix(" { .. },") {
            if !NOT_PARTS.contains(&model) {
                parts.push((path.join("."), format!("::{model}")));
            }
        } else if value.ends_with(" {") {
            composites.push((depth, name.to_owned()));
        }
    }
    parts
}

/// The `(stubs.name, type suffix)` of every field of the generated `Stubs` composite.
fn stubbed() -> Vec<(String, String)> {
    let body = STUBS.split("pub(crate) struct Stubs {").nth(1).unwrap();
    let body = body.split("\n}").next().unwrap();
    let fields = body.lines().filter_map(|line| {
        let field = line.trim().strip_prefix("pub(crate) ")?;
        let (name, model) = field.strip_suffix(',')?.split_once(": ")?;
        Some((format!("stubs.{name}"), format!("::{model}")))
    });
    fields.collect()
}

#[test]
fn the_full_assembly_lists_every_part_of_its_description() {
    let full = Full::new();
    let mut want = described(&format!("{full:#?}"));
    assert!(want.len() > 20, "the description's text was read");
    let stubs = stubbed();
    assert!(stubs.len() > 50, "the stubs' source was read");
    want.extend(stubs);
    want.sort_unstable();

    let mut board = Board::new(full, MemConsole::new());
    let listing: Vec<_> = board.machine().parts().collect();
    let mut got: Vec<(String, String)> = listing
        .iter()
        .map(|p| (p.name.to_owned(), p.model.to_owned()))
        .collect();
    got.sort_unstable();
    let names = |parts: &[(String, String)]| parts.iter().map(|p| p.0.clone()).collect::<Vec<_>>();
    assert_eq!(names(&got), names(&want));
    for ((name, model), (_, suffix)) in got.iter().zip(&want) {
        assert!(
            model.ends_with(suffix.as_str()),
            "{name}: {model} is no {suffix}"
        );
    }

    let rcc = listing.iter().find(|p| p.name == "rcc").unwrap();
    let bases: Vec<u32> = rcc.windows().map(|w| w.base).collect();
    assert_eq!(bases.len(), 2, "the window and its secure alias");
    assert_eq!(bases[0], u585::RCC.base.get());
    let vdd = listing.iter().find(|p| p.name == "core.vdd").unwrap();
    assert_eq!(vdd.windows().count(), 0, "a glue part has no window");
}

/// The windows list as the core sees them: a middleware at its position has none, a model behind the RCC's gate on an
/// APB bus has its window and its secure alias, and the DBGMCU its window on the core's external PPB.
#[test]
fn the_full_assembly_lists_the_windows_the_core_reaches() {
    let mut board = Board::new(Full::new(), MemConsole::new());
    let listing: Vec<_> = board.machine().parts().collect();
    let windows = |name: &str| -> Vec<(u32, u32)> {
        let part = listing.iter().find(|p| p.name == name).unwrap();
        part.windows().map(|w| (w.base, w.size)).collect()
    };
    let usart1 = [u585::USART1, u585::SEC_USART1].map(|w| (w.base.get(), w.size));
    assert_eq!(windows("usart1"), usart1);
    assert_eq!(
        windows("buses.apb2_bridge").len(),
        0,
        "a middleware at its position has no window"
    );
    assert_eq!(
        windows("dbgmcu"),
        [(u585::DBGMCU.base.get(), u585::DBGMCU.size)],
        "the core's external PPB"
    );
}
