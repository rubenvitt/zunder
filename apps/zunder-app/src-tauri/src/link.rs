//! Links to the web UI that open the app (universal links on iOS, see
//! `plugins.deep-link` in `tauri.conf.json` and the server's
//! `/.well-known/apple-app-site-association`): the app keeps the route of
//! the last such link ([`zunder_local::link::route`]) and tells the web UI
//! with `zunder://link`; the web UI shows it after `link_take`.
//!
//! The route waits in the app instead of riding on the event, because a
//! link that starts the app arrives before the web UI listens.

use std::sync::Mutex;

use tauri::{AppHandle, Emitter, Manager, State};
use url::Url;

use crate::{events, AppState};

/// The route of the last link the web UI has not taken yet.
#[derive(Default)]
pub struct PendingLink(Mutex<Option<String>>);

/// Handles a URL the OS opened the app with; ignores everything that is not
/// a link to the web UI. Returns whether it was one.
pub fn handle_url(app: &AppHandle, url: &Url) -> bool {
    let Some(route) = zunder_local::link::route(url) else {
        return false;
    };
    let Some(state) = app.try_state::<AppState>() else {
        return false;
    };
    *lock(&state.link) = Some(route);
    if let Err(e) = app.emit(events::LINK, ()) {
        log::warn!("emitting {} failed: {e}", events::LINK);
    }
    true
}

/// The route of the last link (`#/aufgabe/ZUN-42`), once; `None` when no
/// link waits.
#[tauri::command]
pub fn link_take(state: State<'_, AppState>) -> Option<String> {
    lock(&state.link).take()
}

fn lock(link: &PendingLink) -> std::sync::MutexGuard<'_, Option<String>> {
    link.0.lock().unwrap_or_else(|e| e.into_inner())
}
