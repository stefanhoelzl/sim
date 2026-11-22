//! A `#[model]` middleware that passes every access and a core for the interconnect fixtures. `pass_order` and
//! `fail_late_with` use both; `fail_with_other_memory_system` uses the core alone and expects `dead_code` on its
//! `mod parts;`.

/// Middleware that passes every access.
#[sim_regs_macro::model]
pub mod pass {
    use sim_periph::access::Neutral;
    use sim_periph::middleware::MemoryAccessMiddleware;

    /// The middleware's description.
    pub struct Pass {}

    struct Model {}

    impl MemoryAccessMiddleware<Neutral> for Model {
        type Position = ();
    }
}

/// A core.
pub fn cpu() -> sim_cortex_m::CortexM {
    sim_cortex_m::CortexM::builder().spec(sim_cortex_m::CortexMSpec::CORTEX_M33).build()
}
