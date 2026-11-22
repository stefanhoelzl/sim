//! Unit tests of `Route` (its methods are in `request_methods`, beside those of `Request`).

use super::*;
use crate::access::Neutral;

#[test]
fn a_route_prints_its_way_range_and_latency() {
    assert_eq!(
        format!("{:?}", Route::<Neutral>::pass().within(0..4)),
        "Route { way: Pass, within: Some(0..4), delay: None }"
    );
    assert_eq!(
        format!("{:?}", Route::<Neutral>::answer(Reply::ok(5))),
        "Route { way: Answer(Reply(Ok(5))), within: None, delay: None }"
    );
    let forward = format!("{:?}", Route::forward(Request::read(8)));
    assert!(
        forward.starts_with("Route { way: Forward(Request { kind: Read, addr: 8"),
        "{forward}"
    );
    assert_eq!(
        format!("{:?}", Route::<Neutral>::pass().after(edge())),
        "Route { way: Pass, within: None, delay: Some(Delay(Some(Instant(10)))) }"
    );
}

/// An edge every 10 ps (`Clock::root()` counts picoseconds).
fn tens() -> crate::time::Anchored<crate::Clock> {
    crate::time::check::anchor(crate::Clock::root().divide(10))
}

/// One edge of [`tens`].
fn edge() -> Latency {
    Latency::edges(&tens(), 1)
}

/// `Route::after`: a pass's latency counts from the step's instant and a second one from where the first ends; a
/// latency of no edge is none; an answer completes after its latency; a clock that stops never ends one.
#[test]
fn a_routes_latency_adds_up() {
    let delay = |route: Route<Neutral>| route.delay();
    let at = |ps| Some(Delay(Some(Instant::from_ps(ps))));
    assert_eq!(delay(Route::pass().after(edge())), at(10));
    assert_eq!(delay(Route::pass().after(edge()).after(edge())), at(20));
    let forward = Route::forward(Request::read(8)).after(edge());
    assert_eq!(
        delay(forward.into_system()),
        at(10),
        "kept in another system"
    );
    assert_eq!(delay(Route::pass().after(Latency::edges(&tens(), 0))), None);
    let stopped =
        crate::time::check::anchor(crate::Clock::root().gate(crate::ClockEnable::Disabled));
    let never = Route::pass().after(Latency::edges(&stopped, 1));
    assert_eq!(
        delay(never.after(edge())),
        Some(Delay(None)),
        "never, and never after"
    );
    assert_eq!(delay(Route::answer(Reply::ok(1)).after(edge())), None);
    let answer = Route::<Neutral>::answer(Reply::ok(1)).after(edge());
    let completes = Way::<Neutral>::Answer(Reply::ok(1).after(edge()));
    assert_eq!(
        format!("{:?}", answer.into_parts().0),
        format!("{completes:?}"),
        "an answer completes after its latency"
    );
}

/// A selector's key for [`select`].
struct Key(u8);

impl Selector for Key {
    type Key = u8;

    fn key(&self) -> u8 {
        self.0
    }
}

/// A selector's value is kept between its computations: the first one keeps it, a change writes it in place, and an
/// unchanged value is no change; the kept value compares by the key's own `Eq` and copies for a table.
#[test]
fn a_selector_s_value_is_kept_and_compared_by_its_key() {
    let mut value = None;
    assert!(select(&Key(3), &mut value), "the first value");
    assert!(!select(&Key(3), &mut value), "the same value");
    let held = value.as_deref().unwrap().boxed();
    assert!(select(&Key(4), &mut value), "a change");
    let now = value.as_deref().unwrap();
    assert!(!now.same(&*held) && now.same(&4u8) && !now.same(&4u16));
    assert_eq!(format!("{:?}", &*held), "SelectorValue");
}
