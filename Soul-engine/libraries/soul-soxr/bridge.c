/* Phase-aware adapter. Native library: LGPL-2.1-or-later, see vendor/soxr-0.1.3. */
#include "soxr.h"
void* soul_soxr_create(double src, double dst, unsigned channels, unsigned quality,
                      unsigned phase, const char** error) {
    unsigned long recipes[] = {SOXR_16_BITQ, SOXR_20_BITQ, SOXR_24_BITQ, SOXR_VHQ};
    soxr_quality_spec_t q = soxr_quality_spec(recipes[quality], SOXR_DOUBLE_PRECISION | SOXR_HI_PREC_CLOCK);
    /* Distinct from recipe bit flags: phase_response uses 0=min,25=intermediate,50=linear. */
    q.phase_response = phase == 2 ? 0 : phase == 1 ? 25 : 50;
    soxr_io_spec_t io = soxr_io_spec(SOXR_FLOAT64_I, SOXR_FLOAT64_I);
    soxr_runtime_spec_t runtime = soxr_runtime_spec(1);
    return soxr_create(src, dst, channels, error, &io, &q, &runtime);
}
const char* soul_soxr_process(void* p, const double* in, size_t ilen, size_t* used,
                            double* out, size_t olen, size_t* produced) {
    return soxr_process((soxr_t)p, in, ilen, used, out, olen, produced);
}
const char* soul_soxr_clear(void* p) { return soxr_clear((soxr_t)p); }
void soul_soxr_delete(void* p) { soxr_delete((soxr_t)p); }
double soul_soxr_delay(void* p) { return soxr_delay((soxr_t)p); }
const char* soul_soxr_version(void) { return soxr_version(); }
