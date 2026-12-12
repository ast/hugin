fn main() {
    // airspyhf_set_freq_double, used for tuning, appeared in 1.8.
    if let Err(err) = pkg_config::Config::new()
        .atleast_version("1.8")
        .probe("libairspyhf")
    {
        panic!("libairspyhf 1.8 or newer is required: {err}");
    }
}
