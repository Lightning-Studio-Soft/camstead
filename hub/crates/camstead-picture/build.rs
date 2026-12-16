//! On Android, OpenH264's C++ runtime is the NDK's static libc++
//! (`hub/.cargo/config.toml` sets `CXXSTDLIB_<target>=c++_static` for
//! openh264-sys2's build): the app ships no libc++_shared.so. The static
//! libc++ needs libc++abi beside it, as the NDK's own `libc++.a` script
//! links them (`INPUT(-lc++_static -lc++abi)`).

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
        println!("cargo:rustc-link-lib=c++abi");
    }
}
