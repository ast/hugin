/// The band plan files that come with the program, by file name. A file
/// of the same name in the user's directory takes the place of one here.
pub const BUILTIN: &[(&str, &str)] = &[
    ("amateur-r1.toml", include_str!("../data/amateur-r1.toml")),
    ("amateur-r2.toml", include_str!("../data/amateur-r2.toml")),
    ("amateur-r3.toml", include_str!("../data/amateur-r3.toml")),
    ("broadcast.toml", include_str!("../data/broadcast.toml")),
    ("utility.toml", include_str!("../data/utility.toml")),
];
