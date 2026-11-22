//! Phase-aware bindings to the bundled, MIT-licensed r8brain-free-src.
//! Intermediate phase transforms the main FIR only; NOT r8brain PRO minimum phase.
use std::{ffi::c_void, ptr::NonNull};
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Phase {
    #[default]
    Linear,
    Intermediate, // Legacy name: same native FIR-minimum mode.
    Minimum,      // The full chain can still be intermediate; see upstream EDSPFilterPhaseResponse.
}
#[derive(Debug, Clone, Copy)]
pub enum PrecisionProfile {
    Bits16,
    Bits16ForImpulseResponses,
    Bits24,
    Bits32,
}
extern "C" {
    fn soul_r8b_initialize_caches() -> bool;
    fn soul_r8b_create(
        src: f64,
        dst: f64,
        maxlen: i32,
        band: f64,
        attenuation: f64,
        phase: i32,
    ) -> *mut c_void;
    fn soul_r8b_delete(p: *mut c_void);
    fn soul_r8b_clear(p: *mut c_void);
    fn soul_r8b_process(p: *mut c_void, input: *const f64, len: i32, out: *mut *mut f64) -> i32;
    fn soul_r8b_max_output(p: *mut c_void, len: i32) -> i32;
    fn soul_r8b_inlen(p: *mut c_void, pos: i32) -> i32;
}
pub struct Resampler {
    ptr: NonNull<c_void>,
    max_input_len: usize,
}
// Each instance is accessed exclusively through &mut self; r8brain's caches are thread-safe.
unsafe impl Send for Resampler {}
impl Resampler {
    pub fn new(src: f64, dst: f64, maxlen: usize, band: f64, profile: PrecisionProfile) -> Self {
        Self::with_phase(src, dst, maxlen, band, profile, Phase::Linear)
    }
    pub fn with_phase(
        src: f64,
        dst: f64,
        maxlen: usize,
        band: f64,
        profile: PrecisionProfile,
        phase: Phase,
    ) -> Self {
        assert!(src.is_finite() && src > 0.0 && dst.is_finite() && dst > 0.0);
        assert!(maxlen > 0 && maxlen <= i32::MAX as usize);
        assert!(band.is_finite() && (0.5..=45.0).contains(&band));
        let attenuation = match profile {
            PrecisionProfile::Bits16 => 136.0,
            PrecisionProfile::Bits16ForImpulseResponses => 109.56,
            PrecisionProfile::Bits24 => 180.15,
            PrecisionProfile::Bits32 => 206.91,
        };
        let ptr = unsafe {
            soul_r8b_create(
                src,
                dst,
                maxlen as i32,
                band,
                attenuation,
                (phase != Phase::Linear) as i32,
            )
        };
        Self {
            ptr: NonNull::new(ptr).expect("r8brain allocation failed"),
            max_input_len: maxlen,
        }
    }
    pub fn max_input_len(&self) -> usize {
        self.max_input_len
    }
    pub fn max_output_len(&self) -> usize {
        unsafe { soul_r8b_max_output(self.ptr.as_ptr(), self.max_input_len as i32) as usize }
    }
    pub fn process(&mut self, input: &[f64], output: &mut [f64]) -> usize {
        assert!(input.len() <= self.max_input_len);
        if input.is_empty() {
            return 0;
        }
        let mut out = std::ptr::null_mut();
        let n = unsafe {
            soul_r8b_process(
                self.ptr.as_ptr(),
                input.as_ptr(),
                input.len() as i32,
                &mut out,
            )
        };
        assert!(
            n >= 0 && n as usize <= output.len(),
            "output buffer too small"
        );
        if n > 0 {
            // Never form a Rust slice from a null pointer, even for zero length.
            assert!(!out.is_null());
            output[..n as usize]
                .copy_from_slice(unsafe { std::slice::from_raw_parts(out, n as usize) });
        }
        n as usize
    }
    pub fn clear(&mut self) {
        unsafe { soul_r8b_clear(self.ptr.as_ptr()) }
    }
    pub fn input_len_for_output_pos(&self, pos: usize) -> usize {
        assert!(pos <= i32::MAX as usize);
        unsafe { soul_r8b_inlen(self.ptr.as_ptr(), pos as i32) as usize }
    }
    pub fn flush(&mut self, output: &mut [f64]) -> usize {
        let zeros = vec![0.0; self.max_input_len];
        let mut used = 0;
        while output.len() - used >= self.max_output_len() {
            let n = self.process(&zeros, &mut output[used..]);
            let silent = n > 0 && output[used..used + n].iter().all(|s| *s == 0.0);
            used += n;
            if silent {
                break;
            }
        }
        used
    }
}
impl Drop for Resampler {
    fn drop(&mut self) {
        unsafe { soul_r8b_delete(self.ptr.as_ptr()) }
    }
}

/// Initialize lazy native cache containers before registering host exit callbacks.
/// This makes reverse atexit ordering safe for hosts with detached decoder threads.
pub fn initialize_caches() {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        assert!(
            unsafe { soul_r8b_initialize_caches() },
            "r8brain cache initialization failed"
        )
    });
}
