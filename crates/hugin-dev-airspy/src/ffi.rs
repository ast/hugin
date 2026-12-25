//! The part of libairspy's C interface this backend uses, declared by hand
//! from `libairspy/airspy.h` (version 1.0.10).

use std::ffi::{c_char, c_int, c_void};

pub(crate) const AIRSPY_SUCCESS: c_int = 0;

/// `AIRSPY_SAMPLE_FLOAT32_IQ`: two 32-bit floats per sample, the layout of
/// `num_complex::Complex32`.
pub(crate) const SAMPLE_FLOAT32_IQ: c_int = 0;

/// Opaque device handle.
#[repr(C)]
pub(crate) struct Device {
    _private: [u8; 0],
}

#[repr(C)]
pub(crate) struct Transfer {
    pub(crate) device: *mut Device,
    pub(crate) ctx: *mut c_void,
    /// Of the sample type asked for with `airspy_set_sample_type`.
    pub(crate) samples: *mut c_void,
    pub(crate) sample_count: c_int,
    pub(crate) dropped_samples: u64,
    pub(crate) sample_type: c_int,
}

pub(crate) type SampleBlockCallback = unsafe extern "C" fn(transfer: *mut Transfer) -> c_int;

unsafe extern "C" {
    pub(crate) fn airspy_list_devices(serials: *mut u64, count: c_int) -> c_int;
    pub(crate) fn airspy_open_sn(device: *mut *mut Device, serial_number: u64) -> c_int;
    pub(crate) fn airspy_open(device: *mut *mut Device) -> c_int;
    pub(crate) fn airspy_close(device: *mut Device) -> c_int;
    /// With `len` 0, writes the number of rates to `buffer[0]`.
    pub(crate) fn airspy_get_samplerates(device: *mut Device, buffer: *mut u32, len: u32) -> c_int;
    pub(crate) fn airspy_set_samplerate(device: *mut Device, samplerate: u32) -> c_int;
    pub(crate) fn airspy_set_sample_type(device: *mut Device, sample_type: c_int) -> c_int;
    pub(crate) fn airspy_set_freq(device: *mut Device, freq_hz: u32) -> c_int;
    pub(crate) fn airspy_start_rx(
        device: *mut Device,
        callback: SampleBlockCallback,
        rx_ctx: *mut c_void,
    ) -> c_int;
    pub(crate) fn airspy_stop_rx(device: *mut Device) -> c_int;
    pub(crate) fn airspy_is_streaming(device: *mut Device) -> c_int;
    pub(crate) fn airspy_version_string_read(
        device: *mut Device,
        version: *mut c_char,
        length: u8,
    ) -> c_int;
    pub(crate) fn airspy_set_lna_gain(device: *mut Device, value: u8) -> c_int;
    pub(crate) fn airspy_set_mixer_gain(device: *mut Device, value: u8) -> c_int;
    pub(crate) fn airspy_set_vga_gain(device: *mut Device, value: u8) -> c_int;
    pub(crate) fn airspy_set_lna_agc(device: *mut Device, value: u8) -> c_int;
    pub(crate) fn airspy_set_mixer_agc(device: *mut Device, value: u8) -> c_int;
    pub(crate) fn airspy_set_linearity_gain(device: *mut Device, value: u8) -> c_int;
    pub(crate) fn airspy_set_sensitivity_gain(device: *mut Device, value: u8) -> c_int;
    pub(crate) fn airspy_set_rf_bias(device: *mut Device, value: u8) -> c_int;
    pub(crate) fn airspy_set_packing(device: *mut Device, value: u8) -> c_int;
}
