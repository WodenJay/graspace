#![windows_subsystem = "windows"]
fn main() -> anyhow::Result<()> {
    if std::env::args_os().nth(1).as_deref() == Some("--version".as_ref()) {
        println!("Graspace {}", gsp_core::VERSION);
        return Ok(());
    }
    let result = gsp_gui::run();
    #[cfg(all(debug_assertions, feature = "ui-smoke"))]
    if let Err(error) = &result
        && std::env::var_os("GSP_SMOKE").is_some()
    {
        std::fs::write("smoke-error", format!("{error:#}"))?;
    }
    result
}
