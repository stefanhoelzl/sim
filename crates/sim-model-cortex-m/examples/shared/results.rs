//! What the benchmark runners `bench` and `profile` leave for the self-check of `tools/bench/common.py`.

use sim::elf::Image;
use sim::memory::{Align, Width};
use sim_model_cortex_m::CortexM;

/// Writes the output buffer `bench_out` to `out.bin` and `r0` to `r0.bin` (4 bytes, little-endian) in the working
/// directory.
pub(crate) fn write_results(core: &CortexM, image: &Image) -> Result<(), String> {
    let (Some(base), Some(len_at)) = (image.symbol("bench_out"), image.symbol("bench_out_len"))
    else {
        return Err("no symbol bench_out or bench_out_len".to_owned());
    };
    let space = core.address_space();
    let read = |addr, width| {
        space
            .read(addr, width, Align::Natural)
            .map_err(|e| format!("{addr:#010x}: {e:?}"))
    };
    let len = read(len_at, Width::W32)?;
    let out = (0..len)
        .map(|i| read(base + i, Width::W8).map(|b| b.to_le_bytes()[0]))
        .collect::<Result<Vec<u8>, String>>()?;
    std::fs::write("out.bin", out).map_err(|e| format!("out.bin: {e}"))?;
    std::fs::write("r0.bin", core.state().r[0].to_le_bytes()).map_err(|e| format!("r0.bin: {e}"))
}
