pub const NO_SESSION: &str =
    "No matching terminal. Press c to create one or n to choose a directory.";
pub const AMBIGUOUS_SESSION: &str =
    "Several terminals match; attach using a terminal UUID or HUB/TERMINAL address.";
pub const RETAINED_SESSION: &str =
    "Saved terminal is unavailable. Press h for history, then R to resume.";
pub const ENDED_SESSION: &str =
    "Terminal is not running. Press R to resume it from history.";
pub const PENDING_CREATION: &str =
    "Checking an earlier shell creation; no additional shell was created.";
pub const STARTING_SHELL: &str = "Starting shell…";
pub const SEARCHING_TERMINAL: &str = "Looking for terminal…";
/// An explicit attach may precede the catalogue page that carries its target.
pub const STARTUP_SELECTION_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
