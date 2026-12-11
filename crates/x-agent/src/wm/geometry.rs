//! Bounded geometry for an exact ordinary floating window.

use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u16,
    pub height: u16,
}

impl Rect {
    pub(crate) fn within(self, area: Self) -> bool {
        self.width > 0
            && self.height > 0
            && self.x >= area.x
            && self.y >= area.y
            && i64::from(self.x) + i64::from(self.width)
                <= i64::from(area.x) + i64::from(area.width)
            && i64::from(self.y) + i64::from(self.height)
                <= i64::from(area.y) + i64::from(area.height)
    }
}

/// Sway's native workspace container identity and usable area from a single tree.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Geometry {
    pub workspace_id: i64,
    pub area: Rect,
    pub rect: Rect,
}

pub(crate) fn size_supported(width: u16, height: u16) -> bool {
    (160..=8192).contains(&width) && (120..=8192).contains(&height)
}

impl WinInfo {
    pub(super) fn floating_geometry(&self) -> Result<Geometry, WmError> {
        self.geometry
            .filter(|geometry| {
                self.floating == Some(true)
                    && self.fullscreen == Some(false)
                    && !self.minimized
                    && WORKSPACES.contains(&self.workspace)
                    && geometry.rect.within(geometry.area)
            })
            .ok_or_else(|| {
                WmError::Unsupported(
                    "Select an ordinary floating window fully inside its numbered workspace".into(),
                )
            })
    }
}

impl Controller {
    pub(super) fn change_geometry(
        &mut self,
        op: &Op,
        win: &WinInfo,
        reviewed: Option<&WindowTarget>,
    ) -> Result<Outcome, WmError> {
        if let Some(WindowTarget::Exact(expected)) = reviewed
            && (expected.window.geometry != win.geometry || expected.window.place != win.place)
        {
            return Err(WmError::NotFound(
                "The reviewed window geometry changed".into(),
            ));
        }
        let before = win.floating_geometry()?;
        let to = destination(op, before)?;
        if before.rect == to {
            self.require(&geometry_command(win, before, to))?;
            return Ok(done(
                format!("{} already has that geometry", label(win)),
                false,
            ));
        }
        self.apply_geometry(win, before, to)?;
        self.push(Undo::Geometry(win.clone(), to));
        Ok(done(
            format!(
                "{} is {} × {} at ({}, {})",
                label(win),
                to.width,
                to.height,
                to.x,
                to.y
            ),
            true,
        ))
    }

    fn apply_geometry(&self, win: &WinInfo, before: Geometry, to: Rect) -> Result<(), WmError> {
        let expected = Geometry { rect: to, ..before };
        self.apply(
            &geometry_command(win, before, to),
            "Window geometry change",
            |controller| {
                controller.window(win).is_ok_and(|current| {
                    current.is_some_and(|current| {
                        current.place == win.place && current.floating_geometry() == Ok(expected)
                    })
                })
            },
        )
    }

    pub(super) fn restore_geometry(
        &self,
        old: &WinInfo,
        current: &WinInfo,
        post_rect: Rect,
    ) -> Result<String, WmError> {
        let original = old.floating_geometry()?;
        let before = Geometry {
            rect: post_rect,
            ..original
        };
        if current.place != old.place || current.floating_geometry() != Ok(before) {
            return Err(WmError::StaleUndo(
                "the window geometry or workspace changed".into(),
            ));
        }
        self.apply_geometry(current, before, original.rect)?;
        Ok(format!("Restored the geometry of {}", label(old)))
    }
}

fn destination(op: &Op, before: Geometry) -> Result<Rect, WmError> {
    let Geometry { area, rect, .. } = before;
    let invalid =
        || WmError::Unsupported("Requested window geometry does not fit this workspace".into());
    let centered = |origin: i32, space: u16, size: u16| {
        origin.checked_add(i32::from(space.checked_sub(size)?) / 2)
    };
    let to = match *op {
        Op::Center => Rect {
            x: centered(area.x, area.width, rect.width).ok_or_else(invalid)?,
            y: centered(area.y, area.height, rect.height).ok_or_else(invalid)?,
            ..rect
        },
        Op::Resize { width, height } if size_supported(width, height) => {
            let far_edge = |origin: i32, space: u16, size: u16| {
                origin.checked_add(i32::from(space.checked_sub(size)?))
            };
            Rect {
                x: rect
                    .x
                    .min(far_edge(area.x, area.width, width).ok_or_else(invalid)?),
                y: rect
                    .y
                    .min(far_edge(area.y, area.height, height).ok_or_else(invalid)?),
                width,
                height,
            }
        }
        _ => {
            return Err(WmError::Unsupported(
                "Expected a supported window size".into(),
            ));
        }
    };
    if to.within(area) {
        Ok(to)
    } else {
        Err(invalid())
    }
}

fn geometry_command(win: &WinInfo, before: Geometry, to: Rect) -> Cmd {
    Cmd::Geometry {
        win: win.into(),
        workspace: win.workspace,
        before,
        to,
    }
}
