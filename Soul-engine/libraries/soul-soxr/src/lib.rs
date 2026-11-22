//! Fixed-rate libsoxr streaming. Explicit consumed/produced counts and end-of-input.
use std::{
    ffi::{c_char, c_void, CStr},
    ptr::NonNull,
};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Linear,
    Intermediate,
    Minimum,
}
extern "C" {
    fn soul_soxr_create(
        src: f64,
        dst: f64,
        channels: u32,
        quality: u32,
        phase: u32,
        error: *mut *const c_char,
    ) -> *mut c_void;
    fn soul_soxr_process(
        p: *mut c_void,
        input: *const f64,
        ilen: usize,
        used: *mut usize,
        out: *mut f64,
        olen: usize,
        produced: *mut usize,
    ) -> *const c_char;
    fn soul_soxr_clear(p: *mut c_void) -> *const c_char;
    fn soul_soxr_delete(p: *mut c_void);
    fn soul_soxr_delay(p: *mut c_void) -> f64;
    fn soul_soxr_version() -> *const c_char;
}
fn error(ptr: *const c_char) -> Result<(), String> {
    if ptr.is_null() {
        Ok(())
    } else {
        Err(unsafe { CStr::from_ptr(ptr) }
            .to_string_lossy()
            .into_owned())
    }
}
pub struct Resampler {
    ptr: NonNull<c_void>,
    channels: usize,
    scratch: Vec<f64>,
    finished: bool,
}
// The native instance has exclusive ownership, no callbacks and one processing thread.
unsafe impl Send for Resampler {}
impl Resampler {
    pub fn new(
        src: u32,
        dst: u32,
        channels: usize,
        quality: u32,
        phase: Phase,
    ) -> Result<Self, String> {
        if src == 0
            || dst == 0
            || src > 1_000_000
            || dst > 1_000_000
            || !(1..=64).contains(&channels)
            || quality > 3
        {
            return Err("Invalid libsoxr configuration".into());
        }
        let mut err = std::ptr::null();
        let raw = unsafe {
            soul_soxr_create(
                src as f64,
                dst as f64,
                channels as u32,
                quality,
                match phase {
                    Phase::Linear => 0,
                    Phase::Intermediate => 1,
                    Phase::Minimum => 2,
                },
                &mut err,
            )
        };
        if let Err(e) = error(err) {
            if !raw.is_null() {
                unsafe { soul_soxr_delete(raw) }
            }
            return Err(e);
        }
        let ptr = NonNull::new(raw).ok_or("libsoxr returned null")?;
        Ok(Self {
            ptr,
            channels,
            scratch: vec![0.; 4096 * channels],
            finished: false,
        })
    }
    pub fn version() -> String {
        unsafe { CStr::from_ptr(soul_soxr_version()) }
            .to_string_lossy()
            .into_owned()
    }
    pub fn delay(&self) -> f64 {
        unsafe { soul_soxr_delay(self.ptr.as_ptr()) }
    }
    pub fn clear(&mut self) -> Result<(), String> {
        error(unsafe { soul_soxr_clear(self.ptr.as_ptr()) })?;
        self.finished = false;
        Ok(())
    }
    pub fn process(&mut self, input: &[f64]) -> Result<Vec<f64>, String> {
        if self.finished {
            return Err("Stream was flushed; clear before reuse".into());
        }
        if input.len() % self.channels != 0 {
            return Err("Incomplete audio frame".into());
        }
        if input.is_empty() {
            return Ok(Vec::new());
        } // Empty != end-of-input!
        let mut output = Vec::new();
        let mut offset = 0;
        while offset < input.len() {
            let mut used = 0;
            let mut produced = 0;
            error(unsafe {
                soul_soxr_process(
                    self.ptr.as_ptr(),
                    input[offset..].as_ptr(),
                    (input.len() - offset) / self.channels,
                    &mut used,
                    self.scratch.as_mut_ptr(),
                    4096,
                    &mut produced,
                )
            })?;
            if used > (input.len() - offset) / self.channels || produced > 4096 {
                return Err("Invalid native frame counts".into());
            }
            if used == 0 && produced == 0 {
                return Err("libsoxr made no progress".into());
            }
            offset += used * self.channels;
            output.extend_from_slice(&self.scratch[..produced * self.channels]);
        }
        Ok(output)
    }
    pub fn finish(&mut self) -> Result<Vec<f64>, String> {
        if self.finished {
            return Ok(Vec::new());
        }
        let mut output = Vec::new();
        loop {
            let mut used = 0;
            let mut produced = 0;
            error(unsafe {
                soul_soxr_process(
                    self.ptr.as_ptr(),
                    std::ptr::null(),
                    0,
                    &mut used,
                    self.scratch.as_mut_ptr(),
                    4096,
                    &mut produced,
                )
            })?;
            if produced > 4096 {
                return Err("Invalid native frame count".into());
            }
            output.extend_from_slice(&self.scratch[..produced * self.channels]);
            if produced == 0 {
                self.finished = true;
                break;
            }
        }
        Ok(output)
    }
}
impl Drop for Resampler {
    fn drop(&mut self) {
        unsafe { soul_soxr_delete(self.ptr.as_ptr()) }
    }
}
