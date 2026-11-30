//! `irq <ELF> <N> [stops]`: runs the ELF to BKPT #0 on the translator, stopping every N cycles (0: never); at each stop,
//! if `stops` isn't reached, it does what an interrupt does: 8 registers pushed, the pc at a handler (ADDS r0, #1;
//! CMP r0, #9; LDR r1, [sp]; BX lr) at the flash's end, run to its return, the registers and the pc back, and goes on.
//! With SIM_GUEST, writes the guest addresses of each block to that file.
//! Prints the counts and the wall time.
use sim::elf::load;
use sim::memory::{Access, Align, AddressSpaceBuilder, Width};
use sim::time::CycleAt;
use sim::{Core, CycleBudget, RunEnd};
use sim_engine::Translator;
use sim_engine::__private::{code_range, guest, stats, study};
use sim_isa_armv8m::{Armv8m, Armv8mConfig, Armv8mState, PriorityBits};
use sim_model_cortex_m::unpredictable::m33;

const FLASH: u32 = 0x0800_0000;
const HANDLER: u32 = FLASH + 0x20_0000 - 16;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (n, limit): (u64, u64) = (a[2].parse().unwrap(), a.get(3).map_or(u64::MAX, |s| s.parse().unwrap()));
    let mut builder = AddressSpaceBuilder::new();
    builder.region(FLASH, Access::ReadOnly, vec![0; 0x20_0000]).unwrap();
    builder.region(0x2000_0000, Access::ReadWrite, vec![0; 768 * 1024]).unwrap();
    load(&std::fs::read(&a[1]).unwrap(), 40, &mut builder).unwrap();
    let handler: Vec<u8> = [0x3001_u16, 0x2809, 0x9900, 0x4770].iter().flat_map(|h| h.to_le_bytes()).collect();
    builder.write(HANDLER, &handler).unwrap();
    let space = builder.build();
    let config = Armv8mConfig { priority_bits: PriorityBits::Four, dsp: true };
    let isa = Armv8m::new(config, sim_model_cortex_m::costs::m4).unwrap().with_unpredictable(m33);
    let mut state = Armv8mState::default();
    Armv8m::reset(&mut state, &space, FLASH);
    let mut core = Core { isa, state, address_space: space, budget: CycleBudget::new(CycleAt::ZERO) };
    let mut translator = Translator::new().unwrap();
    let (mut stops, mut raises) = (0_u64, 0_u64);
    let wall = std::time::Instant::now();
    loop {
        let step = if n == 0 || stops >= limit { u64::MAX / 2 } else { n };
        core.budget.set_deadline(CycleAt::new(core.budget.now().get() + step));
        match translator.run(&mut core) {
            RunEnd::Breakpoint { pc } => {
                let imm = core.address_space.read(pc, Width::W16, Align::Any).unwrap() & 0xFF;
                if imm != 1 && imm != 2 {
                    break;
                }
                core.state.pc = pc + 2;
            }
            RunEnd::Sync => {
                raises += 1;
                assert!(core.state.exception == 0);
            }
            RunEnd::BudgetSpent => {
                stops += 1;
                let aside = core.state;
                for (k, r) in core.state.r[..8].iter().enumerate() {
                    let at = aside.sp - 32 + 4 * u32::try_from(k).unwrap();
                    core.address_space.write(at, Width::W32, *r, Align::Any).unwrap();
                }
                core.state.sp -= 32;
                core.state.pc = HANDLER;
                core.state.lr = aside.pc | 1;
                core.state.itstate = 0;
                // ADDS 1, CMP 1, LDR 2, BX 3: to its return.
                core.budget.set_deadline(CycleAt::new(core.budget.now().get() + 7));
                assert_eq!(translator.run(&mut core), RunEnd::BudgetSpent);
                assert_eq!(core.state.pc, aside.pc);
                core.state = aside;
            }
            end => panic!("{end:x?}"),
        }
    }
    let t = wall.elapsed().as_nanos();
    let y = study(&translator);
    let (s, code) = (stats(&translator), code_range(&translator));
    println!(
        "n {n} cycles {} stops {stops} raises {raises} blocks {} entries {} patches {} flushes {} code {} instructions {} tries {} once {} resumes {} lost {} ns {t}",
        core.budget.now().get(), s.blocks, s.entries, s.patches, s.flushes, code.end - code.start, y.instructions,
        y.tries,
        y.once,
        y.resumes,
        y.lost
    );
    if let Some(path) = std::env::var_os("SIM_GUEST") {
        let lines: Vec<String> = guest(&translator)
            .iter()
            .map(|pcs| pcs.iter().map(|pc| format!("{pc:x}")).collect::<Vec<_>>().join(" "))
            .collect();
        std::fs::write(path, lines.join("\n")).unwrap();
    }
}
