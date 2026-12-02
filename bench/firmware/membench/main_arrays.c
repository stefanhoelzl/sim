/* membench-arrays, version 1 (specs/planned/memory-access/membench-data.md, "The mixes"): A1 to A7, A3 as `fft` and
 * `strided`, in a fixed sequence, each with its repeat count (membench_mix.h). The counts are frozen: count = the
 * report's proportion x 5 M accesses / the kernel's accesses per call, measured on QEMU, rounded; one sequence is about
 * 5.0 M accesses (specs/planned/memory-access/membench-data-report.md). A change of a count or of a kernel makes
 * version 2. */
#include "membench_mix.h"

#define SEQUENCE(X)                                                                                                    \
    X(arrays_dot, 33)       /* 17.4 % of 26 167 per call */                                                            \
    X(arrays_biquad, 67)    /* 5.9 % of 4 406 */                                                                       \
    X(arrays_fft, 4)        /* 3.9 % of 45 649 */                                                                      \
    X(arrays_strided, 43)   /* 19.0 % of 22 297 */                                                                     \
    X(arrays_cipher, 66)    /* 18.2 % of 13 745 */                                                                     \
    X(arrays_hash, 8)       /* 7.2 % of 43 935 */                                                                      \
    X(arrays_bignum, 23)    /* 16.7 % of 36 137 */                                                                     \
    X(arrays_pixels, 16)    /* 11.6 % of 36 657 */

MEMBENCH_MIX_MAIN(SEQUENCE)
