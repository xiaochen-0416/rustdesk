//! [xiaochen custom] Automatic account login for the self-hosted address book.
//!
//! Credentials are supplied at build time through `RS_LOGIN_USER` /
//! `RS_LOGIN_PASSWORD` (GitHub Secrets -> workflow `env`). When they are not
//! set this module does nothing besides prefilling `api-server`, so an ordinary
//! build keeps upstream behaviour and no credentials are ever sent anywhere.

use hbb_common::{config::LocalConfig, log, ResultType};
use serde_json::{json, Value};
use std::{sync::mpsc, time::Duration};

const OPTION_API_SERVER: &str = "api-server";
const OPTION_ACCESS_TOKEN: &str = "access_token";
const OPTION_USER_INFO: &str = "user_info";

const DEFAULT_API_SERVER: &str = "http://xiaochen.help:21114";
const LOGIN_TIMEOUT_SECS: u64 = 8;

const BUILD_TIME_USER: Option<&str> = option_env!("RS_LOGIN_USER");
const BUILD_TIME_PASSWORD: Option<&str> = option_env!("RS_LOGIN_PASSWORD");
const BUILD_TIME_API_SERVER: Option<&str> = option_env!("RS_API_SERVER");

fn non_empty(v: Option<&str>) -> Option<&str> {
    v.map(str::trim).filter(|s| !s.is_empty())
}

/// Prefill the address book API server (doc 3.4) and return the URL that is
/// safe to send credentials to. An explicit user setting is never overwritten,
/// and credentials are never sent to the URL read back from the settings.
fn api_server() -> String {
    let url = non_empty(BUILD_TIME_API_SERVER).unwrap_or(DEFAULT_API_SERVER);
    if crate::ui_interface::get_option(OPTION_API_SERVER).trim().is_empty() {
        crate::ui_interface::set_option(OPTION_API_SERVER.to_owned(), url.to_owned());
    }
    url.to_owned()
}

/// Same request as the Flutter account login (`HttpType.kAuthReqTypeAccount`).
fn login(user: &str, password: &str, api_server: &str) -> ResultType<()> {
    let body = json!({
        "username": user,
        "password": password,
        "id": crate::ui_interface::get_id(),
        "uuid": crate::encode64(hbb_common::get_uuid()),
        "autoLogin": true,
        "type": "account",
    })
    .to_string();
    let url = format!("{}/api/login", api_server.trim_end_matches('/'));
    let resp = crate::post_request_sync(url, body, "")?;
    let v: Value = serde_json::from_str(&resp)?;
    if let Some(err) = v.get("error").and_then(Value::as_str) {
        return Err(hbb_common::anyhow::Error::msg(format!(
            "server rejected login: {err}"
        )));
    }
    let token = v
        .get("access_token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            hbb_common::anyhow::Error::msg("no access_token in login response")
        })?;
    LocalConfig::set_option(OPTION_ACCESS_TOKEN.to_owned(), token.to_owned());
    LocalConfig::set_option(
        OPTION_USER_INFO.to_owned(),
        v.get("user").cloned().unwrap_or_else(|| json!({})).to_string(),
    );
    Ok(())
}

/// Called from `main_init()`, before Flutter's `refreshCurrentUser()`.
/// A bounded wait keeps startup from hanging when the API server is offline.
pub fn auto_login_if_needed() {
    let api = api_server();
    let (Some(user), Some(password)) =
        (non_empty(BUILD_TIME_USER), non_empty(BUILD_TIME_PASSWORD))
    else {
        return;
    };
    // Already logged in: keep the existing token (and its address book cache).
    if !LocalConfig::get_option(OPTION_ACCESS_TOKEN).is_empty() {
        return;
    }
    let (tx, rx) = mpsc::channel();
    let (user, password) = (user.to_owned(), password.to_owned());
    std::thread::spawn(move || {
        let _ = tx.send(login(&user, &password, &api));
    });
    match rx.recv_timeout(Duration::from_secs(LOGIN_TIMEOUT_SECS)) {
        Ok(Ok(())) => log::info!("[custom] auto login to address book succeeded"),
        Ok(Err(e)) => log::warn!("[custom] auto login failed: {e}"),
        Err(_) => log::warn!("[custom] auto login timed out after {LOGIN_TIMEOUT_SECS}s"),
    }
}
