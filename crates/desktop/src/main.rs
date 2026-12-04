#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use serde::Serialize;
use std::{fs, path::PathBuf};
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    Emitter, Manager, State, WindowEvent,
};
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_updater::UpdaterExt;

#[cfg(windows)]
mod capture_permission;

#[tauri::command]
fn authorize_capture(webview: tauri::Webview, source: &str) -> Result<(), String> {
    #[cfg(windows)]
    return capture_permission::authorize(&webview, source);
    #[cfg(not(windows))]
    {
        let _ = (webview, source);
        Ok(())
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateStatus {
    configured: bool,
    current_version: &'static str,
    available: bool,
    version: Option<String>,
    notes: Option<String>,
}

/// The stable channel: `latest.json` of the latest (non-pre)release.
const STABLE_UPDATE_FEED: &str =
    "https://github.com/crsh6663r4234/getchat/releases/latest/download/latest.json";
/// The beta channel: `latest.json` of the fixed `beta` prerelease, which the
/// beta release workflow replaces on every beta build (docs/UPDATES.md).
const BETA_UPDATE_FEED: &str =
    "https://github.com/crsh6663r4234/getchat/releases/download/beta/latest.json";

/// The update feed of `channel`, chosen at each check from the UI's local
/// "Get beta updates" setting: `beta` reads the beta feed, anything else the
/// stable one. Release builds used to require a CI-only compile-time variable
/// even though the signed GitHub feed is part of this application's stable
/// public configuration. Keep that override for staging the stable channel,
/// but always retain the production feed as a safe fallback.
fn update_endpoint(channel: Option<&str>) -> &'static str {
    if channel == Some("beta") {
        return BETA_UPDATE_FEED;
    }
    option_env!("GHOSTCHAT_UPDATE_ENDPOINT")
        .filter(|endpoint| !endpoint.trim().is_empty())
        .unwrap_or(STABLE_UPDATE_FEED)
}

fn make_updater(
    app: &tauri::AppHandle,
    channel: Option<&str>,
) -> Result<tauri_plugin_updater::Updater, String> {
    let endpoint = update_endpoint(channel)
        .parse()
        .map_err(|error| format!("Invalid update feed URL: {error}"))?;
    app.updater_builder()
        .endpoints(vec![endpoint])
        .map_err(|error| error.to_string())?
        .build()
        .map_err(|error| error.to_string())
}

#[tauri::command]
async fn check_for_update(
    app: tauri::AppHandle,
    channel: Option<String>,
) -> Result<UpdateStatus, String> {
    let update = make_updater(&app, channel.as_deref())?
        .check()
        .await
        .map_err(|error| error.to_string())?;
    Ok(UpdateStatus {
        configured: true,
        current_version: env!("CARGO_PKG_VERSION"),
        available: update.is_some(),
        version: update.as_ref().map(|update| update.version.clone()),
        notes: update.and_then(|update| update.body),
    })
}

#[tauri::command]
async fn install_update(
    app: tauri::AppHandle,
    expected_version: String,
    channel: Option<String>,
) -> Result<(), String> {
    // The channel of the check that offered `expected_version`.
    let update = make_updater(&app, channel.as_deref())?
        .check()
        .await
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "Şu an yüklenecek bir güncelleme yok.".to_string())?;

    if update.version != expected_version {
        return Err("Daha yeni bir sürüm yayımlandı. Güncellemeleri yeniden denetle.".into());
    }

    let progress_app = app.clone();
    let mut downloaded = 0usize;
    update
        .download_and_install(
            move |chunk_length, content_length| {
                downloaded += chunk_length;
                if let Some(total) = content_length.filter(|total| *total > 0) {
                    let percent = ((downloaded as f64 / total as f64) * 100.0)
                        .floor()
                        .min(100.0) as u8;
                    let _ = progress_app.emit("ghostchat:update-progress", percent);
                }
            },
            || {},
        )
        .await
        .map_err(|error| error.to_string())?;
    app.restart();
}

#[tauri::command]
fn show_desktop_notification(
    app: tauri::AppHandle,
    title: String,
    body: String,
) -> Result<(), String> {
    let title: String = title.chars().take(80).collect();
    let body: String = body.chars().take(240).collect();
    if title.is_empty() || body.is_empty() {
        return Err("Bildirim başlığı ve metni gerekli.".into());
    }
    app.notification()
        .builder()
        .title(title)
        .body(body)
        .show()
        .map_err(|error| error.to_string())
}

struct DesktopState {
    api_base: String,
}

#[tauri::command]
fn api_base(state: State<'_, DesktopState>) -> String {
    state.api_base.clone()
}

#[tauri::command]
fn credential_get(server_key: String) -> Result<Option<String>, String> {
    windows_credential::get(&server_key)
}

#[tauri::command]
fn credential_set(server_key: String, token: String) -> Result<(), String> {
    windows_credential::set(&server_key, &token)
}

#[tauri::command]
fn credential_delete(server_key: String) -> Result<(), String> {
    windows_credential::delete(&server_key)
}

#[tauri::command]
fn credential_get_recovery(server_key: String) -> Result<Option<String>, String> {
    windows_credential::get_recovery(&server_key)
}

#[tauri::command]
fn credential_set_recovery(server_key: String, token: String) -> Result<(), String> {
    windows_credential::set_recovery(&server_key, &token)
}

#[tauri::command]
fn credential_delete_recovery(server_key: String) -> Result<(), String> {
    windows_credential::delete_recovery(&server_key)
}

fn app_database_path(app: &tauri::AppHandle) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let directory = app.path().app_data_dir()?;
    fs::create_dir_all(&directory)?;
    Ok(directory.join("muhabbet.sqlite"))
}

#[cfg(any(windows, test))]
const RUN_VALUE: &str = "Muhabbet";
#[cfg(all(windows, not(debug_assertions)))]
const OLD_RUN_VALUE: &str = "GhostChat";

/// What to do with the two Run values at start-up: `(write Muhabbet, delete
/// GhostChat)`. GhostChat's Run value points at the old exe path, so the
/// choice made there is carried over to the `Muhabbet` value and the old value
/// is removed. Muhabbet is also rewritten when it names another command (the
/// app moved).
#[cfg(any(all(windows, not(debug_assertions)), test))]
fn run_entry_repair(
    ghostchat: Option<&str>,
    muhabbet: Option<&str>,
    command: &str,
) -> (bool, bool) {
    let write = ghostchat.is_some() || muhabbet.is_some_and(|current| current != command);
    (write, ghostchat.is_some())
}

/// The Credential Manager target of `kind` (`Session` or `Recovery`) for a
/// server. Muhabbet has its own names; GhostChat's `GhostChat.*` entries are
/// never read, written or deleted.
#[cfg(any(windows, test))]
fn credential_target(server_key: &str, kind: &str) -> Result<Vec<u16>, String> {
    if server_key.len() != 64 || !server_key.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("Invalid server credential key.".into());
    }
    Ok(format!("Muhabbet.{kind}.{server_key}")
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect())
}

#[tauri::command]
fn get_start_at_login() -> Result<bool, String> {
    #[cfg(windows)]
    {
        use winreg::{enums::HKEY_CURRENT_USER, RegKey};

        let current_user = RegKey::predef(HKEY_CURRENT_USER);
        let run_key =
            match current_user.open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Run") {
                Ok(key) => key,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
                Err(error) => return Err(error.to_string()),
            };
        match run_key.get_value::<String, _>(RUN_VALUE) {
            Ok(_) => Ok(true),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error.to_string()),
        }
    }
    #[cfg(not(windows))]
    {
        Ok(false)
    }
}

#[tauri::command]
fn set_start_at_login(enabled: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        use winreg::{enums::HKEY_CURRENT_USER, RegKey};

        let current_user = RegKey::predef(HKEY_CURRENT_USER);
        let (run_key, _) = current_user
            .create_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Run")
            .map_err(|error| error.to_string())?;
        if enabled {
            let executable = std::env::current_exe().map_err(|error| error.to_string())?;
            let command = format!("\"{}\"", executable.display());
            run_key
                .set_value(RUN_VALUE, &command)
                .map_err(|error| error.to_string())
        } else {
            match run_key.delete_value(RUN_VALUE) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(error.to_string()),
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = enabled;
        Err("Windows ile başlatma yalnızca Windows'ta var.".to_string())
    }
}

/// Carries a start-at-login choice made in GhostChat over to Muhabbet (see
/// `run_entry_repair`). This is the only place that touches GhostChat's Run
/// value, and it only deletes it. Release builds only (R19): a development
/// build must not rewrite the owner's Run values.
#[cfg(all(windows, not(debug_assertions)))]
fn repair_run_entries() -> Result<(), String> {
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};

    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    let command = format!("\"{}\"", executable.display());
    let current_user = RegKey::predef(HKEY_CURRENT_USER);
    let run_key =
        match current_user.open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Run") {
            Ok(key) => key,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error.to_string()),
        };
    let read = |name: &str| match run_key.get_value::<String, _>(name) {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.to_string()),
    };
    let ghostchat = read(OLD_RUN_VALUE)?;
    let muhabbet = read(RUN_VALUE)?;
    let (write, delete) = run_entry_repair(ghostchat.as_deref(), muhabbet.as_deref(), &command);
    if write || delete {
        let (writable, _) = current_user
            .create_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Run")
            .map_err(|error| error.to_string())?;
        if write {
            writable
                .set_value(RUN_VALUE, &command)
                .map_err(|error| error.to_string())?;
        }
        if delete {
            match writable.delete_value(OLD_RUN_VALUE) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.to_string()),
            }
        }
    }
    Ok(())
}

fn main() {
    #[cfg(all(windows, not(debug_assertions)))]
    install_panic_dialog();

    #[cfg(all(windows, not(debug_assertions)))]
    if let Err(error) = repair_run_entries() {
        eprintln!("Muhabbet could not update its start-at-login entry: {error}");
    }

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main_window(app);
        }))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .setup(|app| {
            #[cfg(windows)]
            capture_permission::install(app)?;
            let open_item = MenuItem::with_id(app, "open", "Muhabbet'i aç", true, None::<&str>)?;
            let quit_item = MenuItem::with_id(app, "quit", "Çıkış", true, None::<&str>)?;
            let tray_menu = Menu::with_items(app, &[&open_item, &quit_item])?;
            let tray_icon = app
                .default_window_icon()
                .cloned()
                .ok_or_else(|| std::io::Error::other("Muhabbet tray icon is missing"))?;
            TrayIconBuilder::new()
                .icon(tray_icon)
                .tooltip("Muhabbet")
                .menu(&tray_menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id().as_ref() {
                    "open" => show_main_window(app),
                    "quit" => app.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if matches!(
                        event,
                        TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            ..
                        } | TrayIconEvent::DoubleClick {
                            button: MouseButton::Left,
                            ..
                        }
                    ) {
                        show_main_window(tray.app_handle());
                    }
                })
                .build(app)?;
            let database_path = app_database_path(app.handle())?;
            let attachment_dir = database_path
                .parent()
                .ok_or_else(|| std::io::Error::other("Muhabbet data directory is missing"))?
                .join("muhabbet-uploads");
            let path = database_path.to_string_lossy().to_string();
            let api = tauri::async_runtime::block_on(async move {
                let db = match ghostchat_server::open_database(&path).await {
                    Ok(db) => db,
                    Err(error) if ghostchat_server::is_pre_upgrade_backup_error(&error) => {
                        eprintln!("{error}");
                        show_startup_backup_failure();
                        std::process::exit(1);
                    }
                    Err(error) => return Err(error.to_string()),
                };
                let state =
                    ghostchat_server::build_state_with_attachment_dir(db, attachment_dir).await;
                let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                    .await
                    .map_err(|error| error.to_string())?;
                let address = listener.local_addr().map_err(|error| error.to_string())?;
                tauri::async_runtime::spawn(async move {
                    if let Err(error) = ghostchat_server::serve(listener, state).await {
                        eprintln!("Muhabbet local service stopped: {error}");
                    }
                });
                Ok::<String, String>(format!("http://{address}"))
            })
            .map_err(std::io::Error::other)?;
            app.manage(DesktopState { api_base: api });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            authorize_capture,
            api_base,
            credential_get,
            credential_set,
            credential_delete,
            credential_get_recovery,
            credential_set_recovery,
            credential_delete_recovery,
            get_start_at_login,
            set_start_at_login,
            check_for_update,
            install_update,
            show_desktop_notification
        ])
        .run(tauri::generate_context!())
        .expect("Muhabbet failed to start");
}

fn show_main_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// Tells the user that the pre-upgrade safety copy could not be written and
/// nothing was changed, before Muhabbet exits.
fn show_startup_backup_failure() {
    let title = "Muhabbet başlatılamadı";
    let message = "Muhabbet, yükseltmeden önce yerel verilerinin güvenlik kopyasını yazamadı. Hiçbir şey değiştirilmedi. Diskte yer aç, ardından Muhabbet'i yeniden başlat.";
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
        let wide =
            |text: &str| -> Vec<u16> { text.encode_utf16().chain(std::iter::once(0)).collect() };
        let (title, message) = (wide(title), wide(message));
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                message.as_ptr(),
                title.as_ptr(),
                MB_OK | MB_ICONERROR,
            );
        }
    }
    #[cfg(not(windows))]
    eprintln!("{title}: {message}");
}

#[cfg(all(windows, not(debug_assertions)))]
fn install_panic_dialog() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};

    std::panic::set_hook(Box::new(|panic| {
        let title: Vec<u16> = "Muhabbet"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let message: Vec<u16> = format!("Muhabbet başlatılamadı.\n\n{panic}")
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                message.as_ptr(),
                title.as_ptr(),
                MB_OK | MB_ICONERROR,
            );
        }
    }));
}

#[cfg(windows)]
mod windows_credential {
    use super::credential_target;
    use std::{ptr, slice};
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_NOT_FOUND};
    use windows_sys::Win32::Security::Credentials::{
        CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE,
        CRED_TYPE_GENERIC,
    };
    use zeroize::Zeroizing;

    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn get_at(mut target: Vec<u16>) -> Result<Option<String>, String> {
        let mut credential: *mut CREDENTIALW = ptr::null_mut();
        let success =
            unsafe { CredReadW(target.as_mut_ptr(), CRED_TYPE_GENERIC, 0, &mut credential) };
        if success == 0 {
            // Only a missing credential means "nothing saved". Any other read
            // failure must not be mistaken for absence.
            let error = unsafe { GetLastError() };
            if error == ERROR_NOT_FOUND {
                return Ok(None);
            }
            return Err(format!(
                "Windows Credential Manager could not be read (error {error}); saved data was left untouched."
            ));
        }
        let result = unsafe {
            let record = &*credential;
            let bytes =
                slice::from_raw_parts(record.CredentialBlob, record.CredentialBlobSize as usize);
            String::from_utf8(bytes.to_vec())
                .map_err(|_| "The saved session is invalid.".to_string())
        };
        unsafe {
            CredFree(credential.cast());
        }
        result.map(Some)
    }

    pub fn get(server_key: &str) -> Result<Option<String>, String> {
        get_at(credential_target(server_key, "Session")?)
    }

    pub fn get_recovery(server_key: &str) -> Result<Option<String>, String> {
        get_at(credential_target(server_key, "Recovery")?)
    }

    fn set_at(mut target: Vec<u16>, token: &str, username: &str) -> Result<(), String> {
        if token.is_empty() || token.len() > 128 {
            return Err("The credential value is invalid.".into());
        }
        let mut username = wide(username);
        let mut bytes = Zeroizing::new(token.as_bytes().to_vec());
        let credential = CREDENTIALW {
            Flags: 0,
            Type: CRED_TYPE_GENERIC,
            TargetName: target.as_mut_ptr(),
            Comment: ptr::null_mut(),
            LastWritten: Default::default(),
            CredentialBlobSize: bytes.len() as u32,
            CredentialBlob: bytes.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            AttributeCount: 0,
            Attributes: ptr::null_mut(),
            TargetAlias: ptr::null_mut(),
            UserName: username.as_mut_ptr(),
        };
        let success = unsafe { CredWriteW(&credential, 0) };
        if success == 0 {
            Err("Windows could not store the credential in Credential Manager.".into())
        } else {
            Ok(())
        }
    }

    pub fn set(server_key: &str, token: &str) -> Result<(), String> {
        set_at(credential_target(server_key, "Session")?, token, "Muhabbet")
    }

    pub fn set_recovery(server_key: &str, token: &str) -> Result<(), String> {
        set_at(
            credential_target(server_key, "Recovery")?,
            token,
            "Muhabbet kurtarma anahtarı",
        )
    }

    fn delete_at(mut target: Vec<u16>) -> Result<(), String> {
        let _ = unsafe { CredDeleteW(target.as_mut_ptr(), CRED_TYPE_GENERIC, 0) };
        Ok(())
    }

    pub fn delete(server_key: &str) -> Result<(), String> {
        delete_at(credential_target(server_key, "Session")?)
    }

    pub fn delete_recovery(server_key: &str) -> Result<(), String> {
        delete_at(credential_target(server_key, "Recovery")?)
    }
}

#[cfg(not(windows))]
mod windows_credential {
    pub fn get(_: &str) -> Result<Option<String>, String> {
        Ok(None)
    }
    pub fn set(_: &str, _: &str) -> Result<(), String> {
        Err("Secure session storage is only available on Windows.".into())
    }
    pub fn delete(_: &str) -> Result<(), String> {
        Ok(())
    }
    pub fn get_recovery(_: &str) -> Result<Option<String>, String> {
        Ok(None)
    }
    pub fn set_recovery(_: &str, _: &str) -> Result<(), String> {
        Err("Secure recovery storage is only available on Windows.".into())
    }
    pub fn delete_recovery(_: &str) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(test)]
mod shell_tests {
    use super::*;

    #[test]
    fn credential_target_uses_muhabbet_names() {
        let key = "ab".repeat(32);
        let expect =
            |text: String| -> Vec<u16> { text.encode_utf16().chain(std::iter::once(0)).collect() };
        assert_eq!(
            credential_target(&key, "Session").unwrap(),
            expect(format!("Muhabbet.Session.{key}"))
        );
        assert_eq!(
            credential_target(&key, "Recovery").unwrap(),
            expect(format!("Muhabbet.Recovery.{key}"))
        );
        // GhostChat's entries are never addressed.
        assert_ne!(
            credential_target(&key, "Session").unwrap(),
            expect(format!("GhostChat.Session.{key}"))
        );
        assert!(credential_target("short", "Session").is_err());
        assert!(credential_target(&"zz".repeat(32), "Session").is_err());
    }

    #[test]
    fn run_entry_repair_cases() {
        let command = "\"C:\\Muhabbet\\muhabbet.exe\"";
        // GhostChat only: carry the choice over, drop the old value.
        assert_eq!(run_entry_repair(Some("old"), None, command), (true, true));
        // Muhabbet already right, nothing from GhostChat.
        assert_eq!(
            run_entry_repair(None, Some(command), command),
            (false, false)
        );
        // Muhabbet names another command (the app moved).
        assert_eq!(
            run_entry_repair(None, Some("other"), command),
            (true, false)
        );
        // Both present.
        assert_eq!(
            run_entry_repair(Some("old"), Some(command), command),
            (true, true)
        );
        // Neither: start at login is off.
        assert_eq!(run_entry_repair(None, None, command), (false, false));
    }
}

#[cfg(test)]
mod update_channel_tests {
    use super::*;

    #[test]
    fn the_update_feed_defaults_to_stable() {
        assert_eq!(update_endpoint(None), STABLE_UPDATE_FEED);
        assert_eq!(update_endpoint(Some("stable")), STABLE_UPDATE_FEED);
        assert_eq!(update_endpoint(Some("")), STABLE_UPDATE_FEED);
        assert_eq!(update_endpoint(Some("nightly")), STABLE_UPDATE_FEED);
        assert_eq!(
            STABLE_UPDATE_FEED,
            "https://github.com/crsh6663r4234/getchat/releases/latest/download/latest.json"
        );
    }

    #[test]
    fn the_beta_setting_selects_the_beta_feed() {
        assert_eq!(update_endpoint(Some("beta")), BETA_UPDATE_FEED);
        assert_eq!(
            BETA_UPDATE_FEED,
            "https://github.com/crsh6663r4234/getchat/releases/download/beta/latest.json"
        );
    }

    #[test]
    fn the_stable_feed_matches_the_bundled_updater_config() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(
            config["plugins"]["updater"]["endpoints"][0].as_str(),
            Some(STABLE_UPDATE_FEED)
        );
    }
}
