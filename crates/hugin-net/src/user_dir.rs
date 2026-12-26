use std::ffi::OsString;
use std::path::PathBuf;

/// The user's directory that the environment variable `xdg` names, or
/// `under_home` in their home. `None` for one without a home: there is
/// then no place that is surely their own, least of all the directory for
/// temporary files, where anyone may have put a file first.
pub(crate) fn user_dir(xdg: &str, under_home: &str) -> Option<PathBuf> {
    user_dir_in(std::env::var_os(xdg), std::env::var_os("HOME"), under_home)
}

fn user_dir_in(xdg: Option<OsString>, home: Option<OsString>, under_home: &str) -> Option<PathBuf> {
    let absolute = |dir: OsString| Some(PathBuf::from(dir)).filter(|path| path.is_absolute());
    xdg.and_then(absolute)
        .or_else(|| home.and_then(absolute).map(|home| home.join(under_home)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_a_home_there_is_no_directory() {
        assert_eq!(user_dir_in(None, None, ".config"), None);
        assert_eq!(user_dir_in(Some("relative".into()), None, ".config"), None);
        assert_eq!(user_dir_in(None, Some("relative".into()), ".config"), None);
        assert_eq!(
            user_dir_in(None, Some("/home/me".into()), ".config"),
            Some(PathBuf::from("/home/me/.config"))
        );
        assert_eq!(
            user_dir_in(Some("/etc/xdg".into()), Some("/home/me".into()), ".config"),
            Some(PathBuf::from("/etc/xdg"))
        );
    }
}
