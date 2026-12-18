// On Android, Bionic caps `pthread_key_t` at `PTHREAD_KEYS_MAX = 128` per process (shared with
// Bionic, ART, and Chromium WebView), while Rust's `*-linux-android` targets allocate one
// `pthread_key_t` per `thread_local!` (no native ELF TLS or emutls). `woxi` 0.5.0 exceeds that
// budget (252 `thread_local!` statics, 387+ distinct keys in `libwoxi_jni.so`), causing
// `fatal runtime error: out of TLS keys, aborting` once enough distinct functions run in one
// session.
//
// Wrap the four `pthread_key_*` / `pthread_*specific` symbols strictly inside the `woxi_jni`
// cdylib so all of its Rust TLS keys multiplex onto a single real Bionic `pthread_key_t` in
// `src/tls.rs`, leaving the rest of the process untouched. Remove this and `src/tls.rs` once
// upstream `woxi` consolidates its `thread_local!` state (see `docs/output_typesetting.md`).

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=CARGO_CFG_TARGET_OS");
    if std::env::var_os("CARGO_CFG_TARGET_OS").as_deref() == Some(std::ffi::OsStr::new("android")) {
        for symbol in [
            "pthread_key_create",
            "pthread_key_delete",
            "pthread_getspecific",
            "pthread_setspecific",
        ] {
            println!("cargo:rustc-cdylib-link-arg=-Wl,--wrap={symbol}");
        }
    }
}
