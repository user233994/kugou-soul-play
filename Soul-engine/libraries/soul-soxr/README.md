# soul-soxr

Local, phase-aware adapter for upstream SoX Resampler 0.1.3 (LGPL-2.1-or-later).
Native source: https://github.com/chirlu/soxr tag 0.1.3 (release mirror).
Source archive SHA-256: db6ca1b1e8405c6ef92f8294fc123d910abf0a114003b3f0f13fa57a95fd62d0.
Unmodified upstream source, notices and COPYING.LGPL are in vendor/soxr-0.1.3.

The user's libsoxr-rs-master is a separate older Rust wrapper, not the C library.
It lacks phase controls; this adapter uses the upstream C API directly and does not
copy that wrapper. Windows ships a replaceable soxr.dll built from these sources.
Other platforms currently link statically; distribution must satisfy LGPL relinking
and source obligations (this project supplies source, not non-Windows packages).

Recipes: Fast=16-bit, Balanced=20-bit, High=24-bit, Maximum=VHQ/28-bit.
All use double-precision calculations and a single native thread. Phase response:
linear=50, intermediate=25, minimum=0. No -300dB/audibility claims.
Null input is only sent at EOF. Explicit input consumption, output frame counts,
reset, and repeated EOF calls are handled by the Rust wrapper.
