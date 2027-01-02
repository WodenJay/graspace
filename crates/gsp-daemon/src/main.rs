#![windows_subsystem = "windows"]

use std::{env, io, path::PathBuf};

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Error: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

fn run() -> io::Result<()> {
    let home = env::var_os("GSP_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::home_dir().expect("user home").join(".graspace"));
    if env::args_os().nth(1).as_deref() == Some("--install-update".as_ref()) {
        return gsp_daemon::install_update(&home);
    }
    if env::args_os().nth(1).as_deref() == Some("--upgrade".as_ref()) {
        let previous = env::args_os().nth(2).map(PathBuf::from);
        return gsp_daemon::upgrade::apply(&home, previous.as_deref());
    }
    if env::args_os().nth(1).as_deref() == Some("--stop".as_ref()) {
        return gsp_daemon::uninstall::stop(&home);
    }
    #[cfg(unix)]
    gsp_daemon::prepare_desktop_environment();
    gsp_daemon::run(&home)
}
