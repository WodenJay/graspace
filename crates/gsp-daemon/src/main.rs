#![windows_subsystem = "windows"]

use std::{env, io, path::PathBuf};

fn main() -> io::Result<()> {
    let home = env::var_os("GSP_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::home_dir().expect("user home").join(".graspace"));
    gsp_daemon::run(&home)
}
