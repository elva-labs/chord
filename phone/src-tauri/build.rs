fn main() {
    // A debug build takes the account service of its development stage from
    // here when it is built; see the stage module.
    println!("cargo:rerun-if-env-changed=CHORD_ACCOUNT_ISSUER");
    #[cfg(target_os = "macos")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("ios") {
        link_system_plugin();
    }
    tauri_build::build()
}

/// Builds the app's Swift plugin for iOS and links it.
#[cfg(target_os = "macos")]
fn link_system_plugin() {
    println!("cargo:rerun-if-env-changed=IPHONEOS_DEPLOYMENT_TARGET");
    // Tauri's CLI sets this from the app's configuration; cargo alone does not.
    if std::env::var_os("IPHONEOS_DEPLOYMENT_TARGET").is_none() {
        std::env::set_var("IPHONEOS_DEPLOYMENT_TARGET", "18.0");
    }
    tauri_utils::build::link_apple_library("chord-system", "ios");
}
