//! The fast path off (specs/planned/memory-access/fast-path.md, "Tests that decide done", Decision 12): each
//! benchmark runs once more, through the harness, on a translator with an empty map and no routines, every access
//! through the helper: its verdict, its stored cycles at its triggers and its end, and a membench benchmark's lines.

use sim_engine::__private::without_fast_path;
use sim_model_bench::cpu_only::CpuOnly;

use crate::{cycles, harness};

/// One test per benchmark of the stored cycles, with the fast path off.
macro_rules! off {
    ($($test:ident: $name:literal;)*) => {$(
        #[test]
        fn $test() {
            let stored = cycles::stored($name);
            let run = harness::run_on::<CpuOnly>($name, (stored[2], stored), without_fast_path());
            let lines = harness::membench_lines($name);
            if $name.starts_with("membench") {
                assert_eq!(run.out.lines().collect::<Vec<_>>(), lines, "{}", $name);
            }
            assert!(run.between_triggers > 0);
        }
    )*};
}

off! {
    coremark: "coremark";
    embench_aha_mont64: "embench-aha-mont64";
    embench_crc32: "embench-crc32";
    embench_cubic: "embench-cubic";
    embench_edn: "embench-edn";
    embench_huffbench: "embench-huffbench";
    embench_matmult_int: "embench-matmult-int";
    embench_minver: "embench-minver";
    embench_nbody: "embench-nbody";
    embench_nettle_aes: "embench-nettle-aes";
    embench_nettle_sha256: "embench-nettle-sha256";
    embench_nsichneu: "embench-nsichneu";
    embench_picojpeg: "embench-picojpeg";
    embench_qrduino: "embench-qrduino";
    embench_sglib_combined: "embench-sglib-combined";
    embench_slre: "embench-slre";
    embench_st: "embench-st";
    embench_statemate: "embench-statemate";
    embench_ud: "embench-ud";
    embench_wikisort: "embench-wikisort";
    membench_arrays: "membench-arrays";
    membench_arrays_bignum: "membench-arrays-bignum";
    membench_arrays_biquad: "membench-arrays-biquad";
    membench_arrays_cipher: "membench-arrays-cipher";
    membench_arrays_dot: "membench-arrays-dot";
    membench_arrays_fft: "membench-arrays-fft";
    membench_arrays_hash: "membench-arrays-hash";
    membench_arrays_pixels: "membench-arrays-pixels";
    membench_arrays_strided: "membench-arrays-strided";
    membench_code: "membench-code";
    membench_code_alloc: "membench-code-alloc";
    membench_code_calls: "membench-code-calls";
    membench_code_copies: "membench-code-copies";
    membench_code_interpreter: "membench-code-interpreter";
    membench_code_lists: "membench-code-lists";
    membench_code_packets: "membench-code-packets";
    membench_code_queue: "membench-code-queue";
    membench_code_stream: "membench-code-stream";
    membench_system: "membench-system";
    membench_system_alloc: "membench-system-alloc";
    membench_system_calls: "membench-system-calls";
    membench_system_copies: "membench-system-copies";
    membench_system_interpreter: "membench-system-interpreter";
    membench_system_lists: "membench-system-lists";
    membench_system_packets: "membench-system-packets";
    membench_system_queue: "membench-system-queue";
    membench_system_stream: "membench-system-stream";
}
