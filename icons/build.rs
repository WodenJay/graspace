fn main() {
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=../../icons/graspace.ico");
        println!("cargo:rerun-if-changed=../../icons/graspace.rc");
        embed_resource::compile("../../icons/graspace.rc", embed_resource::NONE)
            .manifest_required()
            .unwrap();
    }
}
