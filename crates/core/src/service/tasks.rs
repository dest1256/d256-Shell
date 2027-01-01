//! Calls of the task manager: of this computer without `session_id`, of a session's server with it.
use super::{ApiError, Service};
use crate::procinfo::Section;
use crate::services::Op;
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
            "tasks_details" => {
                let pid = params
                    .get("pid")
                    .and_then(Value::as_u64)
                    .and_then(|p| u32::try_from(p).ok())
                    .ok_or_else(|| invalid("Missing parameter pid"))?;
                let text = |k: &str| params.get(k).and_then(Value::as_str).unwrap_or_default();
                let what = Section::parse(text("section")).ok_or_else(|| {
                    let name = text("section");
                    ApiError::new("invalid", format!("Unknown operation: {name}"))
                })?;
                let found = match session {
                    Some(id) => self.hub.tasks_details(id, pid, text("start"), what)?,
                    None => Some(local_details(pid, text("start"), what)),
                };
                Ok(json!({ "details": found }))
            }
            "tasks_connections" => {
                let found = match session {
                    Some(id) => self.hub.tasks_connections(id)?,
                    None => Some(local_connections()),
                };
                Ok(json!({ "connections": found }))
            }
            "tasks_writing" => {
                let pids: Vec<u32> = params
                    .get("pids")
                    .and_then(|p| serde_json::from_value(p.clone()).ok())
                    .filter(|p: &Vec<u32>| p.len() <= 100)
                    .ok_or_else(|| invalid("Missing parameter pid"))?;
                let found = match session {
                    Some(id) => self.hub.tasks_writing(id, &pids)?,
                    None => Some(local_writing(&pids)),
                };
                Ok(json!({ "files": found }))
            }
            "tasks_services" => {
                let found = match session {
                    Some(id) => self.hub.tasks_services(id)?,
                    None => Some(local_services::list()),
                };
                Ok(json!({ "services": found }))
            }
            "tasks_service" => {
                let text = |k: &str| params.get(k).and_then(Value::as_str).unwrap_or_default();
                let op = Op::parse(text("op")).ok_or_else(|| invalid("Unknown action."))?;
                let name = text("name");
                let done = match session {
                    Some(id) => self.hub.tasks_service_act(id, op, name)?,
                    None if flag("elevated") => Some(local_elevated_service(op, name)),
                    None => Some(local_services::act(op, name)),
                };
                Ok(json!({ "done": done }))
            }
            "tasks_startup" => {
                let id = params.get("id").and_then(Value::as_str).unwrap_or_default();
                let on = flag("on");
                let done = match session {
                    Some(s) => {
                        let op = if on { Op::Auto } else { Op::Disabled };
                        self.hub.tasks_service_act(s, op, id)?
                    }
                    None if flag("elevated") => Some(local_elevated_startup(id, on)),
                    None => Some(local_services::set_startup(id, on)),
                };
                Ok(json!({ "done": done }))
            }
            // the three below are of this computer under Windows only
            "tasks_sessions" => Ok(json!({ "sessions": local_sessions() })),
            "tasks_disconnect" => {
                let id = params
                    .get("id")
                    .and_then(Value::as_u64)
                    .and_then(|p| u32::try_from(p).ok())
                    .ok_or_else(|| invalid("Missing parameter id"))?;
                Ok(json!({ "done": local_disconnect(id, flag("elevated")) }))
            }
            "tasks_window_pick" => Ok(json!({ "pid": local_window_pick() })),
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

#[cfg(windows)]
use crate::procinfo_win::{connections as local_connections, details as local_details};

/// Which file a process writes to is not asked on Windows: it takes a search through all handles.
#[cfg(windows)]
fn local_writing(_: &[u32]) -> std::collections::BTreeMap<u32, String> {
    Default::default()
}

#[cfg(not(windows))]
use crate::procinfo::local::{
    connections as local_connections, details as local_details, writing as local_writing,
};

#[cfg(windows)]
use crate::services_win as local_services;
#[cfg(windows)]
use crate::tasks_win::{
    elevated_service as local_elevated_service, elevated_startup as local_elevated_startup,
};

#[cfg(not(windows))]
use crate::services::local as local_services;

/// Only Windows asks for administrator rights for one action.
#[cfg(not(windows))]
fn local_elevated_service(op: Op, name: &str) -> crate::services::Done {
    local_services::act(op, name)
}

#[cfg(not(windows))]
fn local_elevated_startup(id: &str, on: bool) -> crate::services::Done {
    local_services::set_startup(id, on)
}

#[cfg(windows)]
use crate::tasks_win::{user_sessions as local_sessions, window_pick as local_window_pick};

#[cfg(windows)]
fn local_disconnect(id: u32, elevated: bool) -> crate::services::Done {
    if elevated {
        crate::tasks_win::elevated_disconnect(id)
    } else {
        crate::tasks_win::disconnect_session(id)
    }
}

#[cfg(not(windows))]
fn local_sessions() -> [(); 0] {
    []
}

#[cfg(not(windows))]
fn local_window_pick() -> Option<u32> {
    None
}

#[cfg(not(windows))]
fn local_disconnect(_: u32, _: bool) -> crate::services::Done {
    crate::services::Done::new("failed", "")
}
