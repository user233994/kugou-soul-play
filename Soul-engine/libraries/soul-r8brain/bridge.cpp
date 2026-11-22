// Sample rate converter designed by Aleksey Vaneev of Voxengo.
// The bundled r8brain-free-src is MIT licensed; see its LICENSE.
#include "CDSPResampler.h"
extern "C" {
// Initialize all lazy FIR, fractional-delay and double-FFT cache containers before
// the host registers its atexit guard. Older r8brain versions used global statics.
bool soul_r8b_initialize_caches() noexcept {
    try {
        r8b::CDSPResampler warm(44100.0, 48000.0, 64, 2.0, 180.15, r8b::fprMinPhase);
        return true;
    } catch (...) { return false; }
}

void* soul_r8b_create(double src, double dst, int maxlen, double band,
                      double attenuation, int phase) noexcept {
    try { return new r8b::CDSPResampler(src, dst, maxlen, band, attenuation,
        phase == 1 ? r8b::fprMinPhase : r8b::fprLinearPhase); }
    catch (...) { return nullptr; }
}
void soul_r8b_delete(void* p) { delete static_cast<r8b::CDSPResampler*>(p); }
void soul_r8b_clear(void* p) { static_cast<r8b::CDSPResampler*>(p)->clear(); }
int soul_r8b_process(void* p, const double* in, int len, double** out) {
    return static_cast<r8b::CDSPResampler*>(p)->process(const_cast<double*>(in), len, *out);
}
int soul_r8b_max_output(void* p, int len) {
    return static_cast<r8b::CDSPResampler*>(p)->getMaxOutLen(len);
}
int soul_r8b_inlen(void* p, int pos) {
    return static_cast<r8b::CDSPResampler*>(p)->getInLenBeforeOutPos(pos);
}
}
