//! Sway and i3 share one IPC dialect: `swaymsg` / `i3-msg` print the same JSON tree and
//! take the same command language. Window ids are numeric container ids and nothing else.
//! Headless Sway coverage exercises the shared IPC adapter.

use std::process::{Command, Stdio};
use std::time::Duration;

use serde_json::Value;

use super::{Backend, Cap, Cmd, Geometry, Place, Rect, WinInfo, WmError};

pub struct I3 {
    pub bin: &'static str,
    pub label: &'static str,
}

impl I3 {
    fn call(&self, args: &[&str]) -> Result<Vec<u8>, WmError> {
        let (ok, output) = crate::desktop::capture(
            Command::new(self.bin)
                .args(args)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null()),
            Duration::from_secs(5),
        )
        .map_err(|e| WmError::Backend(format!("could not run {}: {e}", self.bin)))?;
        if ok {
            Ok(output)
        } else {
            Err(WmError::Backend(format!("{} failed", self.bin)))
        }
    }

    fn json(&self, kind: &str) -> Result<Value, WmError> {
        serde_json::from_slice(&self.call(&["-t", kind])?)
            .map_err(|_| WmError::Backend(format!("{} gave no usable answer", self.bin)))
    }

    fn command(&self, command: &str) -> Result<(), WmError> {
        let reply: Value = serde_json::from_slice(&self.call(&["-r", "-t", "command", command])?)
            .map_err(|_| WmError::Backend("unreadable command reply".into()))?;
        let ok = reply.as_array().is_some_and(|r| {
            !r.is_empty() && r.iter().all(|e| e["success"].as_bool() == Some(true))
        });
        if ok {
            Ok(())
        } else {
            Err(WmError::Backend(format!(
                "{} refused the command",
                self.label
            )))
        }
    }
}

fn numeric(id: &str) -> Result<&str, WmError> {
    if !id.is_empty() && id.len() <= 12 && id.chars().all(|c| c.is_ascii_digit()) {
        Ok(id)
    } else {
        Err(WmError::Backend(format!("not a window id: {id:?}")))
    }
}

fn rectangle(value: &Value) -> Option<Rect> {
    Some(Rect {
        x: value["x"].as_i64()?.try_into().ok()?,
        y: value["y"].as_i64()?.try_into().ok()?,
        width: value["width"].as_u64()?.try_into().ok()?,
        height: value["height"].as_u64()?.try_into().ok()?,
    })
}

fn workspace_area(node: &Value) -> Option<(i64, Rect)> {
    let id = node["id"].as_i64().filter(|id| *id > 0)?;
    Some((id, rectangle(&node["rect"])?))
}

fn collect(
    node: &Value,
    ws: i64,
    floating: Option<bool>,
    area: Option<(i64, Rect)>,
    out: &mut Vec<WinInfo>,
    focus: &mut Option<String>,
) {
    let ws = if node["type"] == "workspace" {
        node["num"].as_i64().unwrap_or(0).max(0)
    } else {
        ws
    };
    let kind = node["type"].as_str();
    let area = if kind == Some("workspace") {
        workspace_area(node)
    } else {
        area
    };
    let floating = if matches!(kind, Some("con" | "floating_con"))
        && (node["fullscreen_mode"].as_i64() != Some(0) || node["sticky"] == true)
    {
        None
    } else {
        floating
    };
    let class = node["app_id"]
        .as_str()
        .or_else(|| node["window_properties"]["class"].as_str());
    // Missing PID is not identity 0: different windows would become
    // indistinguishable to the controller's exact-identity and undo checks.
    let pid = node["pid"]
        .as_u64()
        .and_then(|value| u32::try_from(value).ok())
        .filter(|pid| *pid != 0);
    if let (Some(class), Some(id), Some(pid)) = (class, node["id"].as_i64(), pid)
        && (kind == Some("con") || kind == Some("floating_con") && ws > 0)
        && node["nodes"].as_array().is_none_or(|n| n.is_empty())
    {
        if node["focused"] == true {
            *focus = Some(id.to_string());
        }
        out.push(WinInfo {
            id: id.to_string(),
            pid,
            class: class.to_string(),
            title: node["name"].as_str().unwrap_or("").to_string(),
            workspace: ws,
            place: Place::N(ws),
            minimized: false,
            maximized: node["fullscreen_mode"].as_i64().unwrap_or(0) > 0,
            fullscreen: match node["fullscreen_mode"].as_i64() {
                Some(0) => Some(false),
                Some(1) => Some(true),
                _ => None,
            },
            floating,
            geometry: (floating == Some(true)
                && kind == Some("floating_con")
                && node["visible"] == true)
                .then_some(area)
                .flatten()
                .and_then(|(workspace_id, area)| {
                    Some(Geometry {
                        workspace_id,
                        area,
                        rect: rectangle(&node["rect"])?,
                    })
                }),
            recent: u32::MAX,
        });
    }
    // A leaf nested inside a floating group cannot safely change layers alone.
    for (key, mode) in [
        ("nodes", floating.filter(|floating| !floating)),
        ("floating_nodes", floating.map(|_| true)),
    ] {
        for child in node[key].as_array().into_iter().flatten() {
            collect(child, ws, mode, area, out, focus);
        }
    }
}

fn windows_from_tree(tree: &Value) -> Vec<WinInfo> {
    let mut windows = Vec::new();
    collect(tree, 0, Some(false), None, &mut windows, &mut None);

    // Sway lists shown and hidden scratchpad containers in this focus stack.
    fn nodes(value: &Value) -> &[Value] {
        value["nodes"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
    }
    let scratch = nodes(tree)
        .iter()
        .find(|node| node["name"] == "__i3")
        .and_then(|node| {
            nodes(node)
                .iter()
                .find(|node| node["name"] == "__i3_scratch")
        })
        .and_then(|node| node["focus"].as_array());
    if let Some(scratch) = scratch {
        for window in &mut windows {
            if window
                .id
                .parse::<i64>()
                .ok()
                .is_some_and(|id| scratch.iter().any(|n| n.as_i64() == Some(id)))
            {
                window.geometry = None;
            }
        }
    }
    windows
}

/// Enabling fullscreen can replace an existing fullscreen container. Inspect
/// the whole tree, including split containers that are not listed as windows.
fn fullscreen_conflict(node: &Value, workspace: i64, target_workspace: i64, target: i64) -> bool {
    let workspace = if node["type"] == "workspace" {
        node["num"].as_i64().unwrap_or(0)
    } else {
        workspace
    };
    if node["id"].as_i64() != Some(target)
        && matches!(node["type"].as_str(), Some("con" | "floating_con"))
    {
        match node["fullscreen_mode"].as_i64() {
            Some(2) => return true,
            Some(1) if workspace == target_workspace => return true,
            _ => (),
        }
    }
    ["nodes", "floating_nodes"].into_iter().any(|key| {
        node[key]
            .as_array()
            .into_iter()
            .flatten()
            .any(|child| fullscreen_conflict(child, workspace, target_workspace, target))
    })
}

fn switch_source(workspaces: &Value, destination: i64) -> Result<i64, WmError> {
    let workspaces = workspaces
        .as_array()
        .ok_or_else(|| WmError::Backend("unreadable workspace list".into()))?;
    let active = workspaces
        .iter()
        .filter(|w| w["focused"] == true)
        .collect::<Vec<_>>();
    let [active] = active.as_slice() else {
        return Err(WmError::Backend(
            "expected a single focused workspace".into(),
        ));
    };
    let active = active["num"]
        .as_i64()
        .ok_or_else(|| WmError::Backend("unreadable active workspace".into()))?;
    for number in [active, destination] {
        if number > 0
            && workspaces
                .iter()
                .filter(|w| w["num"].as_i64() == Some(number))
                .nth(1)
                .is_some()
        {
            return Err(WmError::Unsupported(format!(
                "Workspace {number} is ambiguous"
            )));
        }
    }
    Ok(active)
}

impl Backend for I3 {
    fn name(&self) -> &'static str {
        self.label
    }

    fn caps(&self) -> Vec<Cap> {
        let mut caps = vec![
            Cap::List,
            Cap::Focus,
            Cap::SwitchWorkspace,
            Cap::MoveToWorkspace,
            Cap::Maximize,
            Cap::Fullscreen,
            Cap::Close,
        ];
        if self.bin == "swaymsg" {
            caps.extend([Cap::Floating, Cap::Geometry]);
        }
        caps
    }

    fn windows(&self) -> Result<Vec<WinInfo>, WmError> {
        Ok(windows_from_tree(&self.json("get_tree")?))
    }

    fn focused(&self) -> Result<Option<String>, WmError> {
        let mut focus = None;
        collect(
            &self.json("get_tree")?,
            0,
            Some(false),
            None,
            &mut Vec::new(),
            &mut focus,
        );
        Ok(focus)
    }

    fn workspace(&self) -> Result<i64, WmError> {
        self.json("get_workspaces")?
            .as_array()
            .into_iter()
            .flatten()
            .find(|w| w["focused"] == true)
            .and_then(|w| w["num"].as_i64())
            .ok_or_else(|| WmError::Backend("no focused workspace".into()))
    }

    fn workspace_for_switch(&self, destination: i64) -> Result<i64, WmError> {
        switch_source(&self.json("get_workspaces")?, destination)
    }

    fn check_before_dispatch(&self, cmd: &Cmd) -> Result<(), WmError> {
        if let Cmd::Geometry {
            win,
            workspace,
            before,
            to,
        } = cmd
        {
            if !to.within(before.area) {
                return Err(WmError::Unsupported(
                    "Window geometry must fit the original workspace".into(),
                ));
            }
            return if self.windows()?.iter().any(|w| {
                w.id == win.id
                    && w.pid == win.pid
                    && w.class == win.class
                    && w.workspace == *workspace
                    && w.floating_geometry() == Ok(*before)
            }) {
                Ok(())
            } else {
                Err(WmError::NotFound(
                    "The window or its geometry changed".into(),
                ))
            };
        }
        let Cmd::Floating { win, workspace, on } = cmd else {
            return Ok(());
        };
        self.workspace_for_switch(*workspace)?;
        let mut windows = Vec::new();
        collect(
            &self.json("get_tree")?,
            0,
            Some(false),
            None,
            &mut windows,
            &mut None,
        );
        if !windows.iter().any(|w| {
            w.id == win.id
                && w.pid == win.pid
                && w.class == win.class
                && w.workspace == *workspace
                && w.floating == Some(!on)
        }) {
            return Err(WmError::NotFound(
                "The window or its floating state changed".into(),
            ));
        }
        Ok(())
    }

    fn run(&self, cmd: &Cmd) -> Result<(), WmError> {
        match cmd {
            Cmd::Focus(id) => self.command(&format!("[con_id={}] focus", numeric(id)?)),
            Cmd::Workspace(n) if super::WORKSPACES.contains(n) => {
                self.command(&format!("workspace --no-auto-back-and-forth number {n}"))
            }
            Cmd::Workspace(_) => Err(WmError::Unsupported("Workspace must be 1-10".into())),
            Cmd::Move {
                win,
                to: Place::N(ws),
            } if (1..=10).contains(ws) => self.command(&format!(
                "[con_id={}] move container to workspace number {ws}",
                numeric(win)?
            )),
            Cmd::Move { .. } => Err(WmError::Backend("only numbered workspaces here".into())),
            Cmd::Maximize { win, on } => self.command(&format!(
                "[con_id={}] fullscreen {}",
                numeric(win)?,
                if *on { "enable" } else { "disable" }
            )),
            Cmd::Fullscreen { win, workspace, on } => {
                let id = numeric(&win.id)?;
                let tree = self.json("get_tree")?;
                let mut windows = Vec::new();
                collect(&tree, 0, Some(false), None, &mut windows, &mut None);
                if !windows.iter().any(|w| {
                    w.id == win.id
                        && w.pid == win.pid
                        && w.class == win.class
                        && w.workspace == *workspace
                        && w.fullscreen == Some(!on)
                }) {
                    return Err(WmError::NotFound(
                        "The window or fullscreen state changed".into(),
                    ));
                }
                let con_id = id
                    .parse()
                    .map_err(|_| WmError::Backend("Invalid container id".into()))?;
                if *on && fullscreen_conflict(&tree, 0, *workspace, con_id) {
                    return Err(WmError::Unsupported(
                        "Another container is fullscreen on that workspace or globally".into(),
                    ));
                }
                self.command(&format!(
                    "[con_id={id}] fullscreen {}",
                    if *on { "enable" } else { "disable" }
                ))
            }
            Cmd::Floating { win, on, .. } if self.bin == "swaymsg" => self.command(&format!(
                "[con_id={}] floating {}",
                numeric(&win.id)?,
                if *on { "enable" } else { "disable" }
            )),
            Cmd::Geometry {
                win, before, to, ..
            } if self.bin == "swaymsg" => {
                let id = numeric(&win.id)?;
                if !to.within(before.area) {
                    return Err(WmError::Unsupported(
                        "Window geometry must fit the original workspace".into(),
                    ));
                }
                let position = format!("move absolute position {} px {} px", to.x, to.y);
                let command = if (before.rect.width, before.rect.height) != (to.width, to.height) {
                    format!(
                        "[con_id={id}] resize set width {} px height {} px, {position}",
                        to.width, to.height
                    )
                } else {
                    format!("[con_id={id}] {position}")
                };
                self.command(&command)
            }
            Cmd::Floating { .. } | Cmd::Geometry { .. } => Err(WmError::Unsupported(
                "This adapter cannot change window floating mode".into(),
            )),
            Cmd::Close(id) => self.command(&format!("[con_id={}] kill", numeric(id)?)),
            Cmd::Minimize { .. } => {
                Err(WmError::Backend(format!("{} has no minimize", self.label)))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switch_source_refuses_ambiguous_numbered_workspaces() {
        let workspaces = serde_json::json!([
            {"num": 1, "focused": true},
            {"num": 2, "focused": false, "name": "2: fixtures"},
            {"num": 2, "focused": false, "name": "2: other"}
        ]);
        assert_eq!(switch_source(&workspaces, 3).unwrap(), 1);
        assert!(matches!(
            switch_source(&workspaces, 2),
            Err(WmError::Unsupported(_))
        ));
        let mut workspaces = workspaces;
        workspaces[0]["focused"] = Value::Bool(false);
        workspaces[2]["focused"] = Value::Bool(true);
        assert!(matches!(
            switch_source(&workspaces, 1),
            Err(WmError::Unsupported(_))
        ));
    }

    #[test]
    fn floating_readback_uses_tree_layers_and_excludes_grouped_or_fullscreen_windows() {
        let window = |kind, id, fullscreen_mode, sticky| {
            serde_json::json!({
                "type": kind, "id": id, "app_id": "foot", "pid": id, "sticky": sticky,
                "fullscreen_mode": fullscreen_mode, "nodes": []
            })
        };
        let tree = serde_json::json!({
            "type": "workspace", "num": 1,
            "nodes": [window("con", 1, 0, false), window("con", 2, 1, false), window("con", 3, 0, true)],
            "floating_nodes": [
                window("floating_con", 4, 0, false),
                {"type": "floating_con", "id": 5, "fullscreen_mode": 0, "nodes": [window("con", 6, 0, false)]}
            ]
        });
        let mut windows = Vec::new();
        collect(&tree, 0, Some(false), None, &mut windows, &mut None);
        assert_eq!(
            windows
                .iter()
                .map(|w| (w.id.as_str(), w.floating))
                .collect::<Vec<_>>(),
            [
                ("1", Some(false)),
                ("2", None),
                ("3", None),
                ("4", Some(true)),
                ("6", None)
            ]
        );
        let hidden = serde_json::json!({
            "type": "workspace", "num": -1, "floating_nodes": [window("floating_con", 8, 0, false)]
        });
        windows.clear();
        collect(&hidden, 0, Some(false), None, &mut windows, &mut None);
        assert!(windows.is_empty());
    }

    #[test]
    fn geometry_requires_a_visible_floating_leaf_and_refuses_shown_scratchpad_members() {
        let leaf = |id, visible| {
            serde_json::json!({
                "id": id, "type": "floating_con", "app_id": "foot", "pid": id,
                "visible": visible, "fullscreen_mode": 0, "nodes": [],
                "rect": {"x": 120, "y": 110, "width": 400, "height": 300}
            })
        };
        let tree = serde_json::json!({"nodes": [
            {"type": "output", "name": "__i3",
             "nodes": [{"type": "workspace", "name": "__i3_scratch", "focus": [5]}]},
            {"type": "output", "name": "HEADLESS-1",
             "nodes": [{"type": "workspace", "id": 42, "num": 1,
                       "rect": {"x": 0, "y": 24, "width": 1280, "height": 776},
                       "floating_nodes": [leaf(4, true), leaf(5, true), leaf(6, false)]}]}
        ]});
        let windows = windows_from_tree(&tree);
        assert_eq!(windows.len(), 3);
        assert_eq!(windows[0].floating_geometry().unwrap().workspace_id, 42);
        assert!(windows[1].geometry.is_none());
        assert!(windows[2].geometry.is_none());
    }

    #[test]
    fn fullscreen_guard_checks_split_containers_and_global_scope() {
        let mut tree = serde_json::json!({
            "type": "root", "nodes": [
                {"type": "workspace", "num": 1, "nodes": [
                    {"type": "con", "id": 42, "fullscreen_mode": 1}
                ]},
                {"type": "workspace", "num": 2, "floating_nodes": [
                    {"type": "floating_con", "id": 43, "fullscreen_mode": 1,
                     "nodes": [{"type": "con", "id": 44}]}
                ]}
            ]
        });
        assert!(!fullscreen_conflict(&tree, 0, 1, 42));
        assert!(fullscreen_conflict(&tree, 0, 2, 44));
        tree["nodes"][1]["floating_nodes"][0]["fullscreen_mode"] = Value::from(2);
        assert!(fullscreen_conflict(&tree, 0, 1, 42));
    }

    #[test]
    fn missing_pid_cannot_become_a_reversible_window_identity() {
        let tree = serde_json::json!({
            "type":"root",
            "nodes":[{
                "type":"workspace", "num":1,
                "nodes":[
                    {"type":"con","id":1,"app_id":"foot","name":"untrusted","pid":null,"nodes":[]},
                    {"type":"con","id":2,"app_id":"foot","name":"safe","pid":1234,"nodes":[]}
                ]
            }]
        });
        let mut windows = Vec::new();
        collect(&tree, 0, Some(false), None, &mut windows, &mut None);
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[0].id, "2");
        assert_eq!(windows[0].pid, 1234);
        assert_eq!(windows[0].workspace, 1);
    }
}
