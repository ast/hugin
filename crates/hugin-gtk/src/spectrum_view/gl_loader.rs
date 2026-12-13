//! Access to the GL context GTK made, through `glow`.

/// Makes the current GL context usable through `glow`.
pub fn load_gl() -> Result<glow::Context, String> {
    type GetProcAddress = unsafe extern "C" fn(*const std::ffi::c_char) -> *const std::ffi::c_void;

    // GTK creates its GL contexts through EGL, on Wayland and on X11, so the
    // library is already loaded; this only obtains a handle to it.
    // SAFETY: loading a system library whose initialisers have already run.
    let egl = unsafe { libloading::os::unix::Library::new("libEGL.so.1") }
        .map_err(|err| format!("libEGL is missing: {err}"))?;
    // SAFETY: eglGetProcAddress has this signature in every EGL version.
    let get_proc_address: GetProcAddress =
        *unsafe { egl.get::<GetProcAddress>(b"eglGetProcAddress\0") }
            .map_err(|err| format!("libEGL has no eglGetProcAddress: {err}"))?;
    // The function addresses must stay valid for the whole run.
    std::mem::forget(egl);

    // SAFETY: a valid NUL-terminated name.
    if unsafe { get_proc_address(c"glGetString".as_ptr()) }.is_null() {
        return Err("the GL context was not created through EGL".into());
    }
    // SAFETY: the caller has made a GL context current, and the loader
    // returns addresses of functions of that context's API.
    Ok(unsafe { glow::Context::from_loader_function_cstr(|name| get_proc_address(name.as_ptr())) })
}
