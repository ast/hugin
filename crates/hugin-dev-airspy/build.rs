fn main() {
    if let Err(err) = pkg_config::Config::new()
        .atleast_version("1.0")
        .probe("libairspy")
    {
        panic!("libairspy 1.0 or newer is required: {err}");
    }
}
