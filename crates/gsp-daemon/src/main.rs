#![windows_subsystem = "windows"]

use std::{env, io, path::PathBuf};

fn main() -> io::Result<()> {
    let home = env::var_os("GSP_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::home_dir().expect("user home").join(".graspace"));
    if env::args_os().nth(1).as_deref() == Some("--upgrade".as_ref()) {
        return gsp_daemon::upgrade::apply(&home);
    }
    gsp_daemon::run(&home)
}
