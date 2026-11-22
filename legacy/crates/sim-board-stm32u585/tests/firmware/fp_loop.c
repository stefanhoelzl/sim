/* FP helper-call workload (machine/fp_helpers of examples/machine_perf_runner.rs, A-fp-boot): enables CP10/CP11 and runs
 * a VADD / VMUL / VDIV chain forever, four times unrolled per loop, so that almost every executed instruction is one
 * soft-float helper call (crates/sim-isa-thumb/README.md "Floating point"). The Ir per call is measured with
 * `./x profile machine/fp_helpers`, not gated. Built by gen_fp.py. */
#include <stdint.h>

#define CPACR (*(volatile uint32_t *)0xE000ED88u)

int main(void) {
    CPACR |= 0xFu << 20; /* CP10 and CP11: full access */
    __asm volatile("dsb\n\tisb");
    __asm volatile(
        ".fpu fpv5-sp-d16\n\t" /* the build is soft-float: no FPU for the assembler unless asked */
        "vmov.f32 s0, #1.5\n\t"
        "vmov.f32 s1, #0.75\n\t"
        "vmov.f32 s2, #2.5\n\t"
        "1:\n\t"
        "vadd.f32 s3, s0, s1\n\t"
        "vmul.f32 s4, s3, s2\n\t"
        "vdiv.f32 s5, s4, s0\n\t"
        "vadd.f32 s3, s0, s1\n\t"
        "vmul.f32 s4, s3, s2\n\t"
        "vdiv.f32 s5, s4, s0\n\t"
        "vadd.f32 s3, s0, s1\n\t"
        "vmul.f32 s4, s3, s2\n\t"
        "vdiv.f32 s5, s4, s0\n\t"
        "vadd.f32 s3, s0, s1\n\t"
        "vmul.f32 s4, s3, s2\n\t"
        "vdiv.f32 s5, s4, s0\n\t"
        "b 1b");
    return 0;
}
