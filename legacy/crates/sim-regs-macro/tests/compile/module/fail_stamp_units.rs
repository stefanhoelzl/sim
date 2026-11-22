//! A stamp records an event a duration or a number of clock edges after the action: the units do not mix.

macro_rules! uart_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CR @ 0x0 reset 0x0 { GO @ 0 rw; }
        } }
    };
}

#[sim_regs_macro::model(regs = uart_regs)]
mod uart {
    use sim_periph::model::Polled;
    use sim_periph::time::{Clock, Stamp};
    use sim_periph::{SimDuration, Ticks};

    pub struct Uart {}

    struct Model {
        pub kernel_clock: Polled<Clock>,
        baud: Stamp,
        timeout: Stamp,
    }

    impl Model {
        #[write(CR.GO)]
        fn go(&mut self, req: sim_periph::FieldWrite<UartCr, bool>) {
            *self.cr.go = req.written();
            self.baud.record_after_edges(&self.kernel_clock, SimDuration::from_ps(5));
            self.timeout.record_after(Ticks::new(5));
        }
    }
}

fn main() {}
