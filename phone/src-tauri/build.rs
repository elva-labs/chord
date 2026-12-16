fn main() {
    // A debug build takes the account service of its development stage from
    // here when it is built; see the stage module.
    println!("cargo:rerun-if-env-changed=CHORD_ACCOUNT_ISSUER");
    tauri_build::build()
}
