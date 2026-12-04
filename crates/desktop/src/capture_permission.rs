use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tauri::Manager;
use webview2_com::{
    take_pwstr, Microsoft::Web::WebView2::Win32::*, PermissionRequestedEventHandler,
    ScreenCaptureStartingEventHandler,
};
use windows::core::{Interface, PWSTR};

#[derive(Default)]
struct Grants {
    intents: HashMap<&'static str, Instant>,
    devices_ready: bool,
    screen_ready: bool,
}
type SharedGrants = Arc<Mutex<Grants>>;

fn trusted(value: &str) -> bool {
    tauri::Url::parse(value).is_ok_and(|url| {
        url.origin().ascii_serialization() == "http://tauri.localhost"
            && url.username().is_empty()
            && url.password().is_none()
    })
}

fn consume(grants: &SharedGrants, kind: &str, uri: &str) -> bool {
    trusted(uri)
        && grants
            .lock()
            .ok()
            .and_then(|mut g| g.intents.remove(kind))
            .is_some_and(|limit| Instant::now() < limit)
}

pub(super) fn authorize(view: &tauri::Webview, source: &str) -> Result<(), String> {
    if view.label() != "main" || !view.url().is_ok_and(|url| trusted(url.as_str())) {
        return Err("Bu pencere medya aygıtlarını kullanamaz.".into());
    }
    let grants = view.state::<SharedGrants>();
    let mut grants = grants.lock().map_err(|_| "Medya izni hazırlanamadı.")?;
    let source = match source {
        "microphone" if grants.devices_ready => "microphone",
        "camera" if grants.devices_ready => "camera",
        "screen" if grants.screen_ready => "screen",
        _ => return Err("Bu aygıt için WebView2 izni kullanılamıyor.".into()),
    };
    grants
        .intents
        .insert(source, Instant::now() + Duration::from_secs(15));
    Ok(())
}

pub(super) fn install(app: &tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let grants = SharedGrants::default();
    app.manage(grants.clone());
    app.get_webview_window("main")
        .ok_or("Ana pencere bulunamadı.")?
        .with_webview(move |view| {
            let registered = unsafe {
                view.controller()
                    .CoreWebView2()
                    .and_then(|core| register(&core, &grants))
            };
            if registered.is_err() {
                eprintln!("WebView2 medya izinleri başlatılamadı.");
            }
        })?;
    Ok(())
}

unsafe fn register(core: &ICoreWebView2, grants: &SharedGrants) -> windows::core::Result<()> {
    let devices = grants.clone();
    let handler = PermissionRequestedEventHandler::create(Box::new(move |_, args| {
        if let Some(args) = args {
            let mut permission = COREWEBVIEW2_PERMISSION_KIND::default();
            args.PermissionKind(&mut permission)?;
            let kind = match permission {
                COREWEBVIEW2_PERMISSION_KIND_MICROPHONE => "microphone",
                COREWEBVIEW2_PERMISSION_KIND_CAMERA => "camera",
                _ => return Ok(()),
            };
            args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY)?;
            let mut uri = PWSTR::null();
            args.Uri(&mut uri)?;
            let uri = take_pwstr(uri);
            if let Ok(transient) = args.cast::<ICoreWebView2PermissionRequestedEventArgs3>() {
                transient.SetSavesInProfile(false)?;
                if consume(&devices, kind, &uri) {
                    args.SetState(COREWEBVIEW2_PERMISSION_STATE_ALLOW)?;
                }
            }
        }
        Ok(())
    }));
    let mut token = 0;
    core.add_PermissionRequested(&handler, &mut token)?;
    grants.lock().unwrap().devices_ready = true;
    if let Ok(screen_core) = core.cast::<ICoreWebView2_27>() {
        let screen = grants.clone();
        let handler = ScreenCaptureStartingEventHandler::create(Box::new(move |_, args| {
            if let Some(args) = args {
                args.SetCancel(true)?;
                let frame = args.OriginalSourceFrameInfo()?;
                let mut source = PWSTR::null();
                frame.Source(&mut source)?;
                if consume(&screen, "screen", &take_pwstr(source)) {
                    args.SetCancel(false)?;
                }
            }
            Ok(())
        }));
        screen_core.add_ScreenCaptureStarting(&handler, &mut token)?;
        grants.lock().unwrap().screen_ready = true;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grants_are_origin_scoped_short_lived_and_single_use() {
        let grants = SharedGrants::default();
        grants
            .lock()
            .unwrap()
            .intents
            .insert("camera", Instant::now() + Duration::from_secs(1));
        for foreign in [
            "http://tauri.localhost.example/",
            "http://tauri.localhost:8000/",
            "http://tauri.localhost@outside.invalid/",
            "file:///index.html",
        ] {
            assert!(!consume(&grants, "camera", foreign));
        }
        let app = "http://tauri.localhost/index.html";
        assert!(!consume(&grants, "microphone", app));
        assert!(consume(&grants, "camera", app));
        assert!(!consume(&grants, "camera", app));
        grants
            .lock()
            .unwrap()
            .intents
            .insert("screen", Instant::now());
        assert!(!consume(&grants, "screen", app));
    }
}
