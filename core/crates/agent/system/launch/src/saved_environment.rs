use anyhow::{Context, Result};
use std::{ffi::OsString, os::unix::process::CommandExt, path::PathBuf, process::Command};
use uuid::Uuid;
use yolo_agent_binding_io::environment::{self, SessionEnvironment};
use yolo_agent_contract::AgentBinding;
use yolo_paths::{Paths, namespace_lease::NamespaceLease};
use yolo_terminal_model::WorkerLaunchSpec;
const INVALID: &str = "agent environment belongs to a different resume operation";

fn input(source: Uuid) -> Vec<u8> {
    let executable = yolo_agent_runtime::NATIVE_HOOK_EXECUTABLE_ENV;
    let role = yolo_launch_contract::ProcessRole::Host
        .arguments()
        .join(" ");
    format!(
        "\"${executable}\" {role} {} {source}\n",
        environment::RESUME_COMMAND
    )
    .into_bytes()
}

pub fn source(input_bytes: Option<&[u8]>) -> Option<Uuid> {
    let bytes = input_bytes?;
    let word = std::str::from_utf8(bytes)
        .ok()?
        .trim_end()
        .rsplit_once(' ')?
        .1;
    let epoch = Uuid::parse_str(word).ok()?;
    (input(epoch) == bytes).then_some(epoch)
}

pub fn select(
    namespace: &NamespaceLease,
    paths: &Paths,
    launch: &mut WorkerLaunchSpec,
    binding: &AgentBinding,
    epoch: Uuid,
) -> Result<()> {
    if environment::bound_id(namespace, paths, binding, epoch)?.is_some() {
        launch.initial_input = Some(input(epoch));
    }
    Ok(())
}

/// Keep the original environment source while allocating a new Worker after a failed resume.
pub fn rearm(
    namespace: &NamespaceLease,
    paths: &Paths,
    binding: &AgentBinding,
    previous: &WorkerLaunchSpec,
    launch: &mut WorkerLaunchSpec,
) -> Result<()> {
    if let Some(epoch) = source(previous.initial_input.as_deref()) {
        select(namespace, paths, launch, binding, epoch)?;
        anyhow::ensure!(launch.initial_input == previous.initial_input, INVALID);
    }
    Ok(())
}

/// Executes the native provider plan from the selected transaction inside the new PTY.
pub fn exec_resumed_agent(
    source_epoch: Uuid,
    load_binding: impl FnOnce(&NamespaceLease, &Paths, Uuid, Uuid, Uuid) -> Result<AgentBinding>,
) -> Result<()> {
    let paths = Paths::new(PathBuf::from(
        std::env::var_os(yolo_agent_runtime::NATIVE_HOOK_HOME_ENV).context(INVALID)?,
    ));
    let id = Uuid::parse_str(&std::env::var(
        yolo_agent_core::constants::YOLO_TERMINAL_ID_ENV,
    )?)?;
    let current = Uuid::parse_str(&std::env::var(
        yolo_agent_core::constants::YOLO_RUNTIME_EPOCH_ENV,
    )?)?;
    let namespace = NamespaceLease::capture(&[("session", &paths.session_dir(id))])?;
    let binding = load_binding(&namespace, &paths, id, current, source_epoch)?;
    let snapshot =
        environment::bound_id(&namespace, &paths, &binding, source_epoch)?.context(INVALID)?;
    let registry = yolo_agent_providers::builtin_agent_registry();
    let adapter = registry.adapter(&binding.kind).context(INVALID)?;
    let plan = adapter.resume_plan(&binding);
    let mut command = Command::new(plan.executable);
    SessionEnvironment::current()?.apply(&mut command, binding.kind.as_str(), snapshot)?;
    command.args(plan.args).envs(plan.environment);
    Err(command.exec()).context("resume provider executable")
}

/// Captures the environment the user's shell supplied at exec. No process inspection
/// is involved. The caller can run only an executable registered by a provider.
pub fn exec_agent_launch(provider: &str, managed: bool, args: &[OsString]) -> Result<()> {
    let registry = yolo_agent_providers::builtin_provider_runtime();
    let runtime = registry
        .get(&yolo_agent_contract::AgentKind::from_name(provider))
        .context(INVALID)?;
    let program = runtime.launch_executable().context(INVALID)?;
    let mut command = if managed {
        anyhow::ensure!(args.is_empty(), INVALID);
        let mut cmd = Command::new("/bin/sh");
        cmd.args([
            "-c",
            &format!("exec {}", runtime.launch_command().context(INVALID)?),
        ]);
        cmd
    } else {
        let mut cmd = Command::new(program);
        cmd.args(args);
        cmd
    };
    let id = SessionEnvironment::current()?.save_launch(runtime.descriptor().kind().as_str())?;
    command.env(environment::LAUNCH_ID, id.to_string());
    Err(command.exec()).context("start provider executable")
}
