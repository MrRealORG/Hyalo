fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") { println!("cargo:rustc-link-arg=/working_dir/c_78aa5db25f4d7cce/artifacts/file_generation/ttl=63d/intermediate/hyalo_src/shared/res/hyalo_icon.o"); }
}
