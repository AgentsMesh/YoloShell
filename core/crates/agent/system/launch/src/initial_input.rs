use std::path::Path;
use yolo_agent_providers::ProviderRuntimeRegistry;
use yolo_terminal_model::WorkerLaunchSpec;

/// Keep the original Hub creation request replayable across Host versions.
/// Resolve the opt-in in the execution machine's initialized login shell.
pub fn for_shell(
    launch: &WorkerLaunchSpec,
    providers: &ProviderRuntimeRegistry,
) -> Option<Vec<u8>> {
    let input = launch.initial_input.as_deref()?.strip_suffix(b"\r")?;
    let shell = Path::new(&launch.command).file_name()?.to_str()?;
    let posix = matches!(shell, "bash" | "zsh" | "dash" | "sh" | "ksh");
    if !posix
        && std::env::var_os("YOLO_SAVE_AGENT_ENV").as_deref() != Some(std::ffi::OsStr::new("1"))
    {
        return None;
    }
    let provider = providers
        .runtimes()
        .find(|p| p.launch_command().is_some_and(|s| s.as_bytes() == input))?;
    let kind = provider.descriptor().kind().as_str();
    let role = yolo_launch_contract::ProcessRole::Host
        .arguments()
        .join(" ");
    let helper = yolo_agent_runtime::NATIVE_HOOK_EXECUTABLE_ENV;
    let command = format!(
        "\"${helper}\" {role} {} {kind} --managed",
        yolo_agent_binding_io::environment::LAUNCH_COMMAND
    );
    let line = if posix {
        format!(
            "if [ \"${{YOLO_SAVE_AGENT_ENV:-}}\" = 1 ]; then {command}; else {}; fi\r",
            provider.launch_command()?
        )
    } else {
        format!("{command}\r")
    };
    Some(line.into_bytes())
}
