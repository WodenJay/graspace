//! Terminal emulation for the desktop client.

pub fn vt_version() -> &'static std::ffi::CStr {
    libghostty_vt::build_info::version_string()
}

#[test]
fn links_vendored_vt() {
    assert!(vt_version().to_bytes().starts_with(b"1."));
}
