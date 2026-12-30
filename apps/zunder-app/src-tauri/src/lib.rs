//! Tauri shell of Zunder for desktop, iOS and Android.
//!
//! The web UI (`web/`) runs inside the webview and talks to the local store
//! through the commands in [`commands`]. Store, sync and reminder planning
//! live in the webview-free crate `zunder-local`; this crate only wires them
//! into Tauri:
//!
//! - [`commands`]: `local_snapshot`, `local_apply`, `sync_now`,
//!   `get_config`, `set_config`, the server calls `task_history`,
//!   `flame_start`, `flame_stop`, `file_upload`, `file_get`, `ask_attachment_get`, and the app settings `app_info`,
//!   `set_autostart`, `check_update`, `restart_app`, `test_notification`
//! - [`background`]: sync loop (every 30 s, after local changes, on resume
//!   and when the webview reports the network is back)
//! - [`notify`]: local reminders (OS scheduler on mobile, in-process timer
//!   on desktop)
//! - [`update`]: self-update from GitHub Releases (desktop only)
//! - [`desktop`]: menu bar icon, keep running when the window is closed,
//!   start at login (desktop only)
//! - [`login`]: login in the system browser, back via deep link
//! - [`link`]: links to the web UI (universal links on iOS) open the app
//!   at the linked view
//! - [`share`]: links and texts shared from other apps (share extension on
//!   iOS and macOS), handed to the web UI as inbox tasks

use std::sync::Mutex;

use tauri::{Manager, RunEvent};
use tokio::sync::Notify;
use zunder_local::{LocalStore, Syncer};

pub mod background;
pub mod commands;
#[cfg(desktop)]
pub mod desktop;
pub mod link;
pub mod login;
pub mod notify;
pub mod share;
#[cfg(desktop)]
pub mod update;

/// Events sent to the webview.
pub mod events {
    /// The visible state changed through a sync; payload
    /// `{"cursor": N, "pending": N}`. Reload with `local_snapshot`.
    pub const CHANGED: &str = "zunder://changed";
    /// A sync attempt finished; payload `{"ok": true, "report": SyncReport}`
    /// or `{"ok": false, "error": {"code", "message"}, "report": SyncReport}`
    /// (what the failed round committed before the error). Not sent for a
    /// round cut short by a server switch (`reconfigured`).
    pub const SYNC: &str = "zunder://sync";
    /// A login finished (the browser came back to the app); payload
    /// `{"ok": true}` or `{"ok": false, "error": {"code", "message"}}`.
    pub const LOGIN: &str = "zunder://login";
    /// A newer version was installed and waits for a restart (desktop);
    /// payload: the update status as returned by `app_info`.
    pub const UPDATE: &str = "zunder://update";
    /// Items shared from other apps wait in the share inbox; payload
    /// `{"count": N}`. Fetch them with `share_take`.
    pub const SHARE: &str = "zunder://share";
    /// A link to the web UI opened the app (universal link); no payload.
    /// Fetch its route with `link_take`.
    pub const LINK: &str = "zunder://link";
}

/// File name of the local database in the app data directory.
const DB_FILE: &str = "zunder.db";

/// Shared state of the running app.
pub struct AppState {
    pub store: Mutex<LocalStore>,
    pub syncer: Syncer,
    /// Wakes the background sync loop early (after local changes etc.).
    pub sync_wake: Notify,
    pub reminders: notify::Reminders,
    /// Items left by the share extension (`None` without one).
    pub share: Option<zunder_local::ShareInbox>,
    /// Route of the last link to the web UI, until the web UI takes it.
    pub link: link::PendingLink,
}

/// Re-runs the sync whenever the webview regains network access.
const ONLINE_SCRIPT: &str = r#"
window.addEventListener('online', function () {
  window.__TAURI_INTERNALS__.invoke('sync_now').catch(function () {});
});
"#;

fn online_plugin<R: tauri::Runtime>() -> tauri::plugin::TauriPlugin<R> {
    tauri::plugin::Builder::new("zunder-online")
        .js_init_script(ONLINE_SCRIPT)
        .build()
}

/// A native app never zooms: no pinch or double-tap zoom and no auto-zoom
/// into focused inputs (iOS zooms into fields below 16px). Only in the app;
/// the browser keeps zoom for accessibility.
#[cfg(mobile)]
const NO_ZOOM_SCRIPT: &str = r#"
document.addEventListener('DOMContentLoaded', function () {
  var meta = document.querySelector('meta[name="viewport"]');
  if (meta) {
    meta.content = 'width=device-width, initial-scale=1, maximum-scale=1, user-scalable=no, viewport-fit=cover';
  }
});
"#;

#[cfg(mobile)]
fn no_zoom_plugin<R: tauri::Runtime>() -> tauri::plugin::TauriPlugin<R> {
    tauri::plugin::Builder::new("zunder-no-zoom")
        .js_init_script(NO_ZOOM_SCRIPT)
        .build()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // First plugin, so a second process ends before anything else starts.
    #[cfg(any(target_os = "linux", windows))]
    let builder = tauri::Builder::default().plugin(desktop::single_instance_plugin());
    #[cfg(not(any(target_os = "linux", windows)))]
    let builder = tauri::Builder::default();
    let builder = builder
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_haptics::init())
        .plugin(online_plugin());
    #[cfg(desktop)]
    let builder = builder
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(desktop::autostart_plugin())
        .manage(update::Updates::default());
    #[cfg(mobile)]
    let builder = builder.plugin(no_zoom_plugin());
    let app = builder
        .setup(|app| {
            create_main_window(app)?;
            #[cfg(desktop)]
            desktop::setup(app)?;
            let dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&dir)?;
            // The database holds the API token: owner only (also for
            // directories created by older versions).
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
            }
            let store = LocalStore::open(dir.join(DB_FILE))?;
            app.manage(AppState {
                store: Mutex::new(store),
                syncer: Syncer::new(),
                sync_wake: Notify::new(),
                reminders: notify::Reminders::default(),
                share: share::inbox(),
                link: link::PendingLink::default(),
            });
            {
                use tauri_plugin_deep_link::DeepLinkExt;
                // An AppImage is not installed: register the login scheme
                // for it on every start (the .deb and .rpm bring a
                // .desktop file with the scheme).
                #[cfg(target_os = "linux")]
                if app.env().appimage.is_some() {
                    if let Err(e) = app.deep_link().register_all() {
                        log::warn!("registering the deep link scheme failed: {e}");
                    }
                }
                let handle = app.handle().clone();
                app.deep_link().on_open_url(move |event| {
                    for url in event.urls() {
                        if !link::handle_url(&handle, &url) {
                            login::handle_url(&handle, url);
                        }
                    }
                });
                // Started by the login callback (the OS may have ended the
                // app while the browser was in front) or by a link.
                for url in app.deep_link().get_current()?.unwrap_or_default() {
                    if !link::handle_url(app.handle(), &url) {
                        login::handle_url(app.handle(), url);
                    }
                }
            }
            notify::start(app.handle().clone());
            background::start(app.handle().clone());
            share::start(app.handle().clone());
            #[cfg(desktop)]
            update::start(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::local_snapshot,
            commands::local_apply,
            commands::sync_now,
            commands::get_config,
            commands::set_config,
            commands::login_start,
            commands::task_history,
            commands::flame_start,
            commands::flame_stop,
            commands::focus_get,
            commands::focus_set,
            commands::jev_status,
            commands::task_suggestion,
            commands::task_proposals,
            commands::day_proposals,
            commands::pr_status,
            commands::goal_hours,
            commands::day_hours,
            commands::week_focus,
            commands::file_upload,
            commands::file_get,
            commands::ask_attachment_get,
            commands::task_suggest,
            commands::app_info,
            commands::set_autostart,
            commands::check_update,
            commands::restart_app,
            commands::test_notification,
            share::share_take,
            share::share_done,
            link::link_take,
        ])
        .build(tauri::generate_context!())
        .expect("Zunder konnte nicht starten");

    app.run(|handle, event| match event {
        RunEvent::Resumed => {
            // Back in the foreground (mobile): catch up right away.
            if let Some(state) = handle.try_state::<AppState>() {
                state.sync_wake.notify_one();
            }
            notify::refresh(handle);
            share::announce(handle);
        }
        // Dock icon clicked (macOS) while the window is hidden.
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => desktop::show_main(handle),
        _ => {}
    });
}

/// Creates the window from `tauri.conf.json` (`create: false` there). On the
/// desktop it stays hidden when the autostart entry started the app.
fn create_main_window(app: &tauri::App) -> tauri::Result<()> {
    let Some(config) = app.config().app.windows.first().cloned() else {
        return Ok(());
    };
    let builder = tauri::WebviewWindowBuilder::from_config(app.handle(), &config)?;
    #[cfg(desktop)]
    let builder = builder.visible(config.visible && !desktop::started_hidden());
    builder.build()?;
    Ok(())
}
