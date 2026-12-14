fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").expect("missing manifest directory");
        println!("cargo:rerun-if-changed=Info.plist");
        println!(
            "cargo:rustc-link-arg-bin=browser=-Wl,-sectcreate,__TEXT,__info_plist,{manifest_dir}/Info.plist"
        );
    }
}
