//! The part of libairspyhf's C interface this backend uses, declared by
//! hand from `libairspyhf/airspyhf.h` (version 1.8).

use std::ffi::{c_char, c_int, c_void};

pub(crate) const AIRSPYHF_SUCCESS: c_int = 0;

/// Opaque device handle.
#[repr(C)]
pub(crate) struct Device {
    _private: [u8; 0],
}

/// Layout-compatible with `num_complex::Complex32`.
#[repr(C)]
pub(crate) struct ComplexFloat {
    pub(crate) re: f32,
    pub(crate) im: f32,
}

#[repr(C)]
pub(crate) struct Transfer {
    pub(crate) device: *mut Device,
    pub(crate) ctx: *mut c_void,
    pub(crate) samples: *mut ComplexFloat,
    pub(crate) sample_count: c_int,
    pub(crate) dropped_samples: u64,
}

pub(crate) type SampleBlockCallback = unsafe extern "C" fn(transfer: *mut Transfer) -> c_int;

unsafe extern "C" {
    pub(crate) fn airspyhf_list_devices(serials: *mut u64, count: c_int) -> c_int;
    pub(crate) fn airspyhf_open(device: *mut *mut Device) -> c_int;
    pub(crate) fn airspyhf_open_sn(device: *mut *mut Device, serial_number: u64) -> c_int;
    pub(crate) fn airspyhf_close(device: *mut Device) -> c_int;
    pub(crate) fn airspyhf_start(
        device: *mut Device,
        callback: SampleBlockCallback,
        ctx: *mut c_void,
    ) -> c_int;
    pub(crate) fn airspyhf_stop(device: *mut Device) -> c_int;
    pub(crate) fn airspyhf_is_streaming(device: *mut Device) -> c_int;
    pub(crate) fn airspyhf_set_freq_double(device: *mut Device, freq_hz: f64) -> c_int;
    pub(crate) fn airspyhf_get_samplerates(
        device: *mut Device,
        buffer: *mut u32,
        len: u32,
    ) -> c_int;
    pub(crate) fn airspyhf_set_samplerate(device: *mut Device, samplerate: u32) -> c_int;
    pub(crate) fn airspyhf_set_hf_agc(device: *mut Device, flag: u8) -> c_int;
    pub(crate) fn airspyhf_set_hf_agc_threshold(device: *mut Device, flag: u8) -> c_int;
    pub(crate) fn airspyhf_set_hf_att(device: *mut Device, att_index: u8) -> c_int;
    pub(crate) fn airspyhf_set_hf_lna(device: *mut Device, flag: u8) -> c_int;
    pub(crate) fn airspyhf_version_string_read(
        device: *mut Device,
        version: *mut c_char,
        length: u8,
    ) -> c_int;
}
