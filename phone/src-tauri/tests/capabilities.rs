//! The window's capability lets the page open web links and nothing else.
//! The opener refuses a URL that no scope of `allow-open-url` allows, so
//! the permission without a scope opens nothing.

use serde_json::Value;

fn capability() -> Value {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/capabilities/default.json");
    let text = std::fs::read_to_string(path).expect("the capability file reads");
    serde_json::from_str(&text).expect("the capability file is JSON")
}

#[test]
fn open_url_is_scoped_to_web_links() {
    let capability = capability();
    let permissions = capability["permissions"]
        .as_array()
        .expect("the capability lists permissions");
    assert!(
        !permissions
            .iter()
            .any(|p| p.as_str() == Some("opener:allow-open-url")),
        "allow-open-url without a scope opens nothing"
    );
    let open_url = permissions
        .iter()
        .find(|p| p["identifier"] == "opener:allow-open-url")
        .expect("the page may open URLs");
    let mut urls: Vec<&str> = open_url["allow"]
        .as_array()
        .expect("allow-open-url carries a scope")
        .iter()
        .map(|scope| scope["url"].as_str().expect("each scope names a url"))
        .collect();
    urls.sort_unstable();
    assert_eq!(urls, ["http://*", "https://*"]);
    assert!(open_url.get("deny").is_none());
}

#[test]
fn profile_pictures_allow_only_the_github_avatar_host_on_the_web() {
    let config: Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
    assert_eq!(
        config["app"]["security"]["csp"]["img-src"],
        "'self' data: blob: https://avatars.githubusercontent.com"
    );
}

#[test]
fn reading_release_relay_diagnostics_requires_android_dump_permission() {
    let manifest = include_str!("../gen/android/app/src/main/AndroidManifest.xml");
    let receiver = manifest
        .split("<receiver")
        .skip(1)
        .find(|block| {
            block
                .split("/>")
                .next()
                .unwrap()
                .contains(".RelayDiagnosticsReceiver")
        })
        .expect("the diagnostic receiver exists")
        .split("/>")
        .next()
        .unwrap();
    assert!(receiver.contains("android:permission=\"android.permission.DUMP\""));
    assert!(receiver.contains("android:exported=\"true\""));
}
