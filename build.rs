fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    let _ = embed_resource::compile("assets/carbon.rc", embed_resource::NONE);
    // Windows gives the main thread 1 MB, too little for a window's first layout in debug builds.
    println!("cargo:rustc-link-arg-bins=/STACK:8388608");
}
