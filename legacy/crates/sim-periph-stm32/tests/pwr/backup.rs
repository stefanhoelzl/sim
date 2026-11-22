//! PWR-026-dbp-output: the `dbp` output to the RCC (crates/sim-periph-stm32/spec/pwr/tests.md).

use crate::fixture::*;

#[test]
fn pwr_026_dbp_output_follows_dbp() {
    let mut fx = Fx::new("PWR-026-dbp-output");
    fx.adv(3);
    fx.dbp_is("low from power-on", &[]);
    let t1 = fx.now_ps();
    fx.modify(DBPR, 0, DBP);
    fx.dbp_is("high in the write instant", &[(t1, true)]);
    fx.adv(2);
    fx.w(DBPR, DBP);
    fx.dbp_is("rewriting DBP = 1 is no change", &[(t1, true)]);
    // Writes elsewhere leave dbp alone.
    fx.w(UCPDR, 0x1);
    fx.w(VOSR, vos(0b01));
    fx.adv(2);
    fx.dbp_is("other registers do not touch dbp", &[(t1, true)]);
    let t2 = fx.now_ps();
    fx.w(DBPR, 0xFFFF_FFFE);
    fx.dbp_is(
        "low in the write instant of DBP = 0",
        &[(t1, true), (t2, false)],
    );
    assert!(!fx.dbp_high(), "PWR-026-dbp-output: dbp low now");
}
