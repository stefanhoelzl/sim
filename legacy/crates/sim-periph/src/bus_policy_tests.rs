//! The register-policy layer (mmio.md "The generic path", "Guarantees") on the hand-written test block (`DATA` 0x0,
//! `FLAGS` 0x8, `DEBUG` 0xC; no register at 0x4), behind a recording [`PolicyNext`].
#![expect(
    clippy::disallowed_types,
    reason = "test probe: the recording policy logs the calls it gets through &self (a test double, no model)"
)]

use super::*;
use crate::Instant;
use crate::regs::testing::TestRegs;
use crate::regs::{Unmapped, locate};

/// One call of the layer into what stands behind it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Call {
    Check(Option<Access>, bool),
    Access(Access, Request),
    Warn(Warning),
}

/// Records the calls; the model is `present`, its check refuses with `refuse`, its accesses answer 0xAB.
pub(crate) struct Behind {
    present: bool,
    refuse: Option<BusError>,
    calls: std::cell::RefCell<Vec<Call>>,
}

impl Behind {
    pub(crate) fn new(present: bool, refuse: Option<BusError>) -> Self {
        Self {
            present,
            refuse,
            calls: std::cell::RefCell::default(),
        }
    }

    pub(crate) fn calls(&self) -> Vec<Call> {
        self.calls.borrow().clone()
    }
}

impl PolicyNext for Behind {
    fn present(&self) -> bool {
        self.present
    }

    fn check(&self, at: Option<Access>, _attrs: Attrs, write: bool) -> Result<(), BusError> {
        self.calls.borrow_mut().push(Call::Check(at, write));
        self.refuse.map_or(Ok(()), Err)
    }

    fn access(&mut self, at: Access, req: &Request) -> Response {
        self.calls.borrow_mut().push(Call::Access(at, *req));
        Ok(0xAB)
    }

    fn warn(&mut self, w: Warning) {
        self.calls.borrow_mut().push(Call::Warn(w));
    }
}

/// The decoding of the test block under `RazWi` (the layer's `locate` is a plain `fn`).
fn raz(offset: u32, size: Size) -> Result<Option<Access>, BusError> {
    locate::<TestRegs>(offset, size, Unmapped::RazWi)
}

/// The decoding of the test block under `Fault`.
fn fault(offset: u32, size: Size) -> Result<Option<Access>, BusError> {
    locate::<TestRegs>(offset, size, Unmapped::Fault)
}

type Decoder = fn(u32, Size) -> Result<Option<Access>, BusError>;

/// The decoder of every unmapped policy: `RazWi`, then `Fault`.
const POLICIES: [Decoder; 2] = [raz, fault];

fn layer(locate: Decoder, checked: bool) -> PolicyLayer {
    PolicyLayer { locate, checked }
}

fn req(offset: u32, size: Size, data: Option<u32>) -> Request {
    Request::new(offset, size, data, Instant::ZERO, Attrs::PRIVILEGED)
}

/// The register access of `size` at `offset` (a register of the test block; the unmapped policy does not change
/// it).
fn reg(offset: u32, size: Size) -> Access {
    raz(offset, size).unwrap().unwrap()
}

/// What the layer does with one access, before the access check of a checked model is taken into account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    /// The policy refuses it; nothing else runs.
    Refuse(BusError),
    /// The layer answers it (no register): `Ok(0)`, with the `Unmapped` warning.
    Answer,
    /// The model gets it, on its byte lanes, without a warning.
    Model,
}

/// The accesses of the table: (offset, size).
const ACCESSES: [(u32, Size); 8] = [
    (0x0, Size::Word),
    (0x2, Size::Half),
    (0x1, Size::Byte),
    (0x3, Size::Half),
    (0x2, Size::Word),
    (0x4, Size::Word),
    (0x5, Size::Byte),
    (0x6, Size::Word),
];

/// The expected act per policy (rows as [`POLICIES`]) and access (columns as [`ACCESSES`]): word, half, byte,
/// crossing half, crossing word on `DATA`; word, byte, crossing word at the offset without a register.
const TABLE: [[Act; 8]; 2] = {
    use Act::{Answer, Model, Refuse};
    const BAD: Act = Refuse(BusError::BadAccess);
    const UNM: Act = Refuse(BusError::Unmapped);
    [
        [Model, Model, Model, BAD, BAD, Answer, Answer, BAD],
        [Model, Model, Model, BAD, BAD, UNM, UNM, BAD],
    ]
};

/// The layer's answer and calls for `act` on access `r`, for a checked model whose check answers `check`.
fn expected(act: Act, r: Request, checked: bool, check: Option<BusError>) -> (Response, Vec<Call>) {
    match act {
        Act::Refuse(e) => (Err(e), vec![]),
        Act::Model => {
            let at = reg(r.addr(), r.size());
            (Ok(0xAB), vec![Call::Access(at, r)])
        }
        Act::Answer => {
            let mut calls = vec![];
            if checked {
                calls.push(Call::Check(None, r.data.is_some()));
                if let Some(e) = check {
                    return (Err(e), calls);
                }
            }
            calls.push(Call::Warn(Warning::Unmapped { offset: r.addr() }));
            (Ok(0), calls)
        }
    }
}

/// Every row of the table: the policy's decoder, the expected act and the access, as a load and as a store.
fn rows() -> Vec<(Decoder, Act, Request)> {
    let mut rows = Vec::new();
    for (locate, acts) in POLICIES.into_iter().zip(TABLE) {
        for ((offset, size), act) in ACCESSES.into_iter().zip(acts) {
            let accesses =
                [None, Some(0x1234_5678)].map(|data| (locate, act, req(offset, size, data)));
            rows.extend(accesses);
        }
    }
    rows
}

/// A model without and with an access check, the check admitting and refusing.
const CHECKS: [(bool, Option<BusError>); 4] = [
    (false, None),
    (false, Some(BusError::Denied)),
    (true, None),
    (true, Some(BusError::Denied)),
];

#[test]
fn every_policy_and_access_is_answered_per_the_steps() {
    let rows = rows();
    for (locate, act, r) in rows.iter().copied() {
        for (checked, check) in CHECKS {
            let mut behind = Behind::new(true, check);
            let answer = layer(locate, checked).access(&r, &mut behind);
            let (want, calls) = expected(act, r, checked, check);
            assert_eq!(
                (r, checked, check, answer, behind.calls()),
                (r, checked, check, want, calls)
            );
        }
    }
    assert_eq!(rows.len(), 2 * 8 * 2);
}

#[test]
fn an_unmapped_offset_is_checked_before_the_policy_answers_it() {
    let mut behind = Behind::new(true, Some(BusError::Denied));
    let r = req(0x4, Size::Word, None);
    assert_eq!(
        layer(raz, true).access(&r, &mut behind),
        Err(BusError::Denied)
    );
    assert_eq!(behind.calls(), [Call::Check(None, false)], "no warning");
    let mut behind = Behind::new(true, Some(BusError::Denied));
    assert_eq!(
        layer(raz, false).access(&r, &mut behind),
        Ok(0),
        "unchecked"
    );
    assert_eq!(
        behind.calls(),
        [Call::Warn(Warning::Unmapped { offset: 4 })]
    );
}

#[test]
fn a_clean_access_is_left_to_the_models_own_check() {
    let mut behind = Behind::new(true, Some(BusError::Denied));
    let r = req(0x8, Size::Word, Some(1));
    assert_eq!(layer(fault, true).access(&r, &mut behind), Ok(0xAB));
    assert_eq!(behind.calls(), [Call::Access(reg(0x8, Size::Word), r)]);
}

#[test]
fn a_model_out_of_its_slot_refuses_before_anything_else() {
    for (locate, _, r) in rows() {
        for checked in [false, true] {
            let mut behind = Behind::new(false, None);
            let answer = layer(locate, checked).access(&r, &mut behind);
            assert_eq!(
                (r, answer, behind.calls()),
                (r, Err(BusError::Denied), vec![]),
                "no check, warning or access"
            );
        }
    }
}

/// The register access the layer hands the model for `r` if it neither answers, refuses nor warns.
fn transparent(l: PolicyLayer, r: &Request) -> Option<Access> {
    let mut behind = Behind::new(true, None);
    let answer = l.access(r, &mut behind);
    match (answer, behind.calls().as_slice()) {
        (Ok(0xAB), [Call::Access(at, _)]) => Some(*at),
        _ => None,
    }
}

#[test]
fn routes_exist_exactly_where_the_layer_neither_answers_nor_warns() {
    let keys: Vec<(u32, Size)> = (0..0x14)
        .flat_map(|offset| [Size::Byte, Size::Half, Size::Word].map(|size| (offset, size)))
        .collect();
    let mut routed = [0; 2];
    for (n, locate) in POLICIES.into_iter().enumerate() {
        let l = layer(locate, false);
        for &(offset, size) in &keys {
            let route = l.route(offset, size);
            let answers = [None, Some(3)].map(|data| transparent(l, &req(offset, size, data)));
            assert_eq!((offset, size, answers), (offset, size, [route; 2]));
            routed[n] += usize::from(route.is_some());
        }
    }
    // Both policies: 8 per register (4 bytes, 3 halves, 1 word), a narrow access on its lanes without a warning.
    assert_eq!(routed, [24, 24]);
}
