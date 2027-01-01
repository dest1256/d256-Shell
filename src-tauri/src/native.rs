//! What only Android can do (screen protection, the background service, system file dialogs, sharing, fingerprint):
//! a small plugin written in Kotlin (`gen/android/.../NativePlugin.kt`) and the one command the UI reaches it with.
use base64ct::{Base64, Encoding};
use d256shell_core::service::{ApiError, Service};
use serde_json::{json, Value};
use std::sync::Arc;
use tauri::plugin::{Builder, PluginHandle, TauriPlugin};
use tauri::{Manager, State, Wry};
use zeroize::Zeroizing;

pub struct Native(PluginHandle<Wry>);

pub fn init() -> TauriPlugin<Wry> {
    Builder::<Wry>::new("d256native")
        .setup(|app, api| {
            let handle = api.register_android_plugin("com.dest1256.d256shell", "NativePlugin")?;
            app.manage(Native(handle));
            Ok(())
        })
        .build()
}

/// Passed on to Kotlin as they are. The two that carry the vault key (`bioStore`, `bioRead`) are not among them:
/// the key never reaches the page.
const FORWARDED: &[&str] = &[
    "info",
    "secure",
    "keepAlive",
    "pickFiles",
    "pickFolder",
    "exportFiles",
    "share",
    "takeShared",
    "discard",
    "bioAvailable",
    "bioClear",
    "bars",
    "clipboardRead",
    "clipboardWrite",
    "bioPasswordTyped",
    "phoneStats",
    "phoneApps",
    "openUsageSettings",
    "appSettings",
];

fn error(code: &'static str, message: impl Into<String>) -> ApiError {
    ApiError {
        code,
        message: message.into(),
        details: None,
    }
}

#[tauri::command]
pub async fn native(
    plugin: State<'_, Native>,
    svc: State<'_, Arc<Service>>,
    method: String,
    args: Value,
) -> Result<Value, ApiError> {
    let handle = plugin.0.clone();
    let svc = svc.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let run = |name: &str, args: Value| {
            handle
                .run_mobile_plugin::<Value>(name, args)
                .map_err(|e| error("native", e.to_string()))
        };
        match method.as_str() {
            "bioEnable" => {
                let key = svc.quick_unlock_key()?;
                let secret = Zeroizing::new(Base64::encode_string(key.as_ref()));
                run("bioStore", json!({ "secret": secret.as_str() }))
            }
            "bioUnlock" => {
                let r = run("bioRead", args)?;
                let Some(secret) = r.get("secret").and_then(Value::as_str) else {
                    return Ok(r);
                };
                let mut key = Zeroizing::new([0u8; 32]);
                Base64::decode(secret, key.as_mut())
                    .map_err(|_| error("native", "The stored key is damaged."))?;
                svc.unlock_with_key(&key).map_err(|e| {
                    // the master password was changed since the key was stored
                    let _ = run("bioClear", json!({}));
                    e
                })
            }
            m if FORWARDED.contains(&m) => run(m, args),
            _ => Err(error("invalid", "Unknown method.")),
        }
    })
    .await
    .map_err(|e| error("internal", format!("Internal error: {e}")))?
}
