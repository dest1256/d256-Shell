//! Calls of the task manager: of this computer without `session_id`, of a session's server with it.
use super::{ApiError, Service};
use crate::tasks::{Action, Target};
use serde_json::{json, Value};

/// The most processes one action takes (a tree).
const MOST: usize = 2000;

impl Service {
    pub(super) fn tasks_call(&self, method: &str, params: &Value) -> Result<Value, ApiError> {
        let session = params.get("session_id").and_then(Value::as_str);
        let flag = |k: &str| params.get(k).and_then(Value::as_bool).unwrap_or(false);
        let invalid = |m: &str| ApiError::new("invalid", m);
        match method {
            "tasks_sample" => match session {
                Some(id) => self.hub.tasks_sample(id, flag("full")),
                None => {
                    let gpu = self.localmon.lock().expect("lock").process_gpu();
                    let mut s = self.localtasks.lock().expect("lock").sample(flag("full"));
                    for row in &mut s.procs {
                        if let Some((load, vram)) = gpu.get(&row.pid) {
                            (row.gpu, row.vram) = (*load, *vram);
                        }
                    }
                    Ok(json!(s))
                }
            },
            "tasks_stop" => {
                if let Some(id) = session {
                    self.hub.tasks_stop(id);
                }
                Ok(json!({}))
            }
            "tasks_act" => {
                let text = |k: &str| params.get(k).and_then(Value::as_str).unwrap_or_default();
                let action = Action::parse(text("action"), text("value"))
                    .ok_or_else(|| invalid("Unknown action."))?;
                let targets: Vec<Target> = params
                    .get("targets")
                    .and_then(|t| serde_json::from_value(t.clone()).ok())
                    .filter(|t: &Vec<Target>| !t.is_empty() && t.len() <= MOST)
                    .ok_or_else(|| invalid("Missing parameter targets"))?;
                let results = match session {
                    Some(id) => self.hub.tasks_act(id, &action, &targets)?,
                    None if flag("elevated") => crate::tasks_local::elevated(&action, &targets),
                    None => crate::tasks_local::act(&action, &targets),
                };
                Ok(json!({ "results": results }))
            }
            "tasks_affinity" => {
                let pid = params
                    .get("pid")
                    .and_then(Value::as_u64)
                    .and_then(|p| u32::try_from(p).ok())
                    .ok_or_else(|| invalid("Missing parameter pid"))?;
                let list = match session {
                    Some(id) => self.hub.tasks_affinity(id, pid)?,
                    None => crate::tasks_local::affinity(pid),
                };
                Ok(json!({ "affinity": list }))
            }
            _ => Err(invalid("Unknown method")),
        }
    }
}
