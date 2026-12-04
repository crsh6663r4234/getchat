//! Windows-only loopback test host. Loads the product call module and native
//! permission handler without initializing the user's desktop account or DB.
#[cfg(windows)]
#[path = "../src/capture_permission.rs"]
mod capture_permission;

#[cfg(windows)]
#[tauri::command]
fn authorize_capture(webview: tauri::Webview, source: &str) -> Result<(), String> {
    capture_permission::authorize(&webview, source)
}

#[cfg(windows)]
fn main() {
    use std::{borrow::Cow, path::PathBuf};
    use tauri::utils::assets::{AssetKey, AssetsIter, CspHash};

    struct ProbeAssets(Vec<u8>);
    impl tauri::Assets<tauri::Wry> for ProbeAssets {
        fn get(&self, key: &AssetKey) -> Option<Cow<'_, [u8]>> {
            let bytes: &[u8] = match key.as_ref().trim_start_matches('/') {
                "index.html" | "" => {
                    br#"<!doctype html><body><script type="module" src="/probe.js"></script>"#
                }
                "probe.js" => &self.0,
                "call.js" => include_bytes!("../ui/call.js"),
                _ => return None,
            };
            Some(Cow::Borrowed(bytes))
        }
        fn iter(&self) -> Box<AssetsIter<'_>> {
            Box::new(std::iter::empty())
        }
        fn csp_hashes(&self, _: &AssetKey) -> Box<dyn Iterator<Item = CspHash<'_>> + '_> {
            Box::new(std::iter::empty())
        }
    }

    let folder = PathBuf::from(std::env::args_os().nth(1).expect("probe folder"));
    let script = std::fs::read(folder.join("probe.js")).expect("probe script");
    std::env::set_var("WEBVIEW2_USER_DATA_FOLDER", folder.join("profile"));
    std::env::set_var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
        "--use-fake-device-for-media-stream --allow-loopback-in-peer-connection --autoplay-policy=no-user-gesture-required --disable-background-timer-throttling --disable-renderer-backgrounding");
    let mut context = tauri::generate_context!();
    context.config_mut().identifier = "test.muhabbet.media-probe".into();
    context.config_mut().app.windows[0].visible = false;
    context.set_assets(Box::new(ProbeAssets(script)));
    tauri::Builder::default()
        .setup(|app| capture_permission::install(app))
        .invoke_handler(tauri::generate_handler![authorize_capture])
        .run(context)
        .expect("loopback media probe");
}

#[cfg(not(windows))]
fn main() {
    panic!("Windows WebView2 required")
}
