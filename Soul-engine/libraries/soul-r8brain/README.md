# soul-r8brain

Small phase-aware Rust/C++ adapter to the bundled `../../r8brain-free-src-master`.
Sample rate converter designed by Aleksey Vaneev of Voxengo.
Upstream source and its MIT copyright/license are retained in that directory.
No build-time downloads, CMake, bindgen, or third-party binaries are required by this adapter.
A C++17 compiler is required. The existing desktop ASIO dependency still needs its own tooling.

`Phase::Linear` is the default. `Phase::Intermediate` selects upstream `fprMinPhase`
for the main FIR; half-band/interpolation stages stay linear-phase. Some ratios
bypass that FIR and may not change at all. This is NOT r8brain PRO's full-chain
minimum-phase conversion. The default double-precision FFT is retained because
upstream documents numerical limitations of the minimum-phase transform.

DSP tests cover both phases, multiple rate ratios, chunk invariance, unity/DC
response, alias rejection, actual impulse-response differences, reset, and empty input.
