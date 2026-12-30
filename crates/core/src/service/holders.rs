//! "Who uses it": of this computer without `session_id`, of a session's server with it.
use super::{ApiError, Service};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// The most things one search is asked about.
const MOST: usize = 100;

impl Service {
    pub(super) fn holders_call(&self, method: &str, params: &Value) -> Result<Value, ApiError> {
        let invalid = |m: &str| ApiError::new("invalid", m);
        let token = params
            .get("token")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("Missing parameter token"))?;
        match method {
            "holders_cancel" => {
                if let Some(c) = self.searches.lock().expect("lock").get(token) {
                    c.store(true, Ordering::Relaxed);
                }
                Ok(json!({}))
            }
            "holders_find" => {
                let paths: Vec<String> = params
                    .get("paths")
                    .and_then(|p| serde_json::from_value(p.clone()).ok())
                    .filter(|p: &Vec<String>| {
                        !p.is_empty() && p.len() <= MOST && p.iter().all(|p| p.starts_with('/'))
                    })
                    .ok_or_else(|| invalid("Missing parameter paths"))?;
                let cancel = Arc::new(AtomicBool::new(false));
                self.searches
                    .lock()
                    .expect("lock")
                    .insert(token.to_string(), cancel.clone());
                let found = match params.get("session_id").and_then(Value::as_str) {
                    Some(id) => self.hub.holders(id, &paths, &cancel),
                    None => self.local_holders(&paths, &cancel),
                };
                self.searches.lock().expect("lock").remove(token);
                Ok(json!(found?))
            }
            _ => Err(ApiError::new("unknown_method", "Unknown method")),
        }
    }

    /// `paths` as the window names them.
    fn local_holders(
        &self,
        paths: &[String],
        cancel: &AtomicBool,
    ) -> Result<crate::holders::Found, ApiError> {
        let mut real = Vec::new();
        for p in paths {
            let path = crate::localfs::real_path(p, cfg!(windows))
                .map_err(|m| ApiError::new("invalid", m))?;
            real.push(path.to_string_lossy().into_owned());
        }
        #[cfg(windows)]
        let mut found = crate::holders_win::find(&real, cancel);
        #[cfg(not(windows))]
        let mut found = crate::holders_run::local(&real, cancel);
        self.hub.mark_local_tabs(&mut found);
        Ok(found)
    }
}
