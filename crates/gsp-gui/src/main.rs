#![windows_subsystem = "windows"]
fn main() -> anyhow::Result<()> {
    #[cfg(unix)]
    gsp_daemon::prepare_desktop_environment();
    let result = gsp_gui::run();
    #[cfg(all(debug_assertions, feature = "ui-smoke"))]
    if let Err(error) = &result
        && std::env::var_os("GSP_SMOKE").is_some()
    {
        std::fs::write("smoke-error", format!("{error:#}"))?;
    }
    result
}
