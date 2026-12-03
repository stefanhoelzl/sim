//! What the benchmark runners `bench` and `profile` leave for the self-check of `tools/bench/common.py`.

use sim::elf::Image;
use sim_model_cortex_m::CortexM;
use sim_model_cortex_m::testing::{SRAM, TestMachine};

/// Writes the output buffer `bench_out` to `out.bin` and `r0` to `r0.bin` (4 bytes, little-endian) in the working
/// directory; the buffer read from the SRAM's bytes of the machine `M`, with no access and no time.
pub(crate) fn write_results<M: TestMachine>(core: &CortexM, image: &Image) -> Result<(), String> {
    let (Some(base), Some(len_at)) = (image.symbol("bench_out"), image.symbol("bench_out_len"))
    else {
        return Err("no symbol bench_out or bench_out_len".to_owned());
    };
    let sram = core
        .soc()
        .state::<M>()
        .ok_or("not the runner's machine")?
        .memories()
        .sram
        .bytes();
    let read = |addr: u32, len: usize| {
        addr.checked_sub(SRAM)
            .and_then(|offset| usize::try_from(offset).ok())
            .and_then(|at| sram.get(at..at.checked_add(len)?))
            .ok_or_else(|| format!("{addr:#010x}: {len} bytes outside the SRAM"))
    };
    let len = read(len_at, 4)?;
    let len = u32::from_le_bytes([len[0], len[1], len[2], len[3]]);
    let out = read(base, usize::try_from(len).map_err(|e| e.to_string())?)?;
    std::fs::write("out.bin", out).map_err(|e| format!("out.bin: {e}"))?;
    std::fs::write("r0.bin", core.state().r[0].to_le_bytes()).map_err(|e| format!("r0.bin: {e}"))
}
