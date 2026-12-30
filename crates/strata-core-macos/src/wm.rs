//! What strata asks of a window manager. Everything specific to one stays in
//! its own module (`aerospace`), so another can take its place.

use strata_ipc::RpcError;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Snapshot {
    pub monitors: Vec<Monitor>,
    pub workspaces: Vec<Workspace>,
    pub windows: Vec<Window>,
    /// The window that has the focus.
    pub focused_window: Option<u32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Monitor {
    pub id: u32,
    pub name: String,
}

/// A workspace with windows, or on show, or kept by the user's config.
#[derive(Debug, Clone, PartialEq)]
pub struct Workspace {
    pub name: String,
    /// The monitor it is on, or will show on.
    pub monitor: u32,
    pub visible: bool,
    pub focused: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    pub id: u32,
    pub pid: i64,
    /// The app's bundle identifier.
    pub app: String,
    pub title: String,
    pub workspace: String,
}

impl Snapshot {
    pub fn focused(&self) -> Option<&Workspace> {
        self.workspaces.iter().find(|w| w.focused)
    }

    /// The workspace `monitor` shows.
    pub fn shown_on(&self, monitor: u32) -> Option<&Workspace> {
        self.workspaces
            .iter()
            .find(|w| w.visible && w.monitor == monitor)
    }

    /// The monitor showing `workspace`.
    pub fn monitor_showing(&self, workspace: &str) -> Option<u32> {
        self.workspaces
            .iter()
            .find(|w| w.visible && w.name == workspace)
            .map(|w| w.monitor)
    }

    pub fn monitor_name(&self, id: u32) -> Option<&str> {
        self.monitors
            .iter()
            .find(|m| m.id == id)
            .map(|m| m.name.as_str())
    }
}

/// Calls block, and are made one at a time.
pub trait WindowManager: Send + Sync {
    fn snapshot(&self) -> Result<Snapshot, RpcError>;
    /// Focuses a workspace on the monitor that has it.
    fn focus(&self, workspace: &str) -> Result<(), RpcError>;
    /// Shows a workspace on the focused monitor, creating it if needed.
    fn summon(&self, workspace: &str) -> Result<(), RpcError>;
    fn focus_window(&self, id: u32) -> Result<(), RpcError>;
    /// Moves a window to a workspace, without following it.
    fn send_window(&self, id: u32, workspace: &str) -> Result<(), RpcError>;
    /// Whether the last move may still be put right, so that what shows now
    /// may be nobody's choice.
    fn settling(&self) -> bool {
        false
    }
}
