fn main() {
    println!("cargo:rustc-check-cfg=cfg(bunt_train)");
    if std::env::var("CARGO_ENCODED_RUSTFLAGS")
        .unwrap_or_default()
        .split('\u{1f}')
        .any(|flag| flag.starts_with("-Cprofile-generate="))
    {
        println!("cargo:rustc-cfg=bunt_train");
    }
}
