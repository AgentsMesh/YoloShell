//! Native Codex selection for interactive login shells with Yolo's Codex hooks installed.
use portable_pty::CommandBuilder;
use std::{fs, io, os::unix::fs::PermissionsExt, path::Path};
use tempfile::TempDir;
use yolo_hook_installation::{IntegrationStatus, inspect, resolve_home};

const ZDOTDIR: &str = "ZDOTDIR";
const ORIGINAL_ZDOTDIR: &str = "YOLO_CODEX_ORIGINAL_ZDOTDIR";
const ZSHENV: &str = ".zshenv";
const LOGIN_ARGUMENT: &str = "-l";
const OWNER_DIRECTORY_MODE: u32 = 0o700;

// A later user alias or function takes precedence. The native command is looked up
// after the user's shell initialization, including PATH changes made by Node managers.
const NETWORK_FLAGS: &str = crate::identity::NETWORK_PROXY_FLAGS;
const FUNCTION: &str = r#"() {
    case $- in
        *i*) if [ "$#" = 1 ] && [ "$1" = --yolo ] && [ -t 0 ] && [ -t 1 ] &&
                [ -n "${YOLO_TERMINAL_ID:-}" ] && [ -n "${YOLO_RUNTIME_EPOCH:-}" ] &&
                [ -n "${YOLO_CODEX_HOOK_SOCKET:-}" ] && [ -n "${YOLO_HOOK_EXECUTABLE:-}" ]; then
                 if command codex FLAG DISABLE_FLAGS --version </dev/null >/dev/null 2>&1; then
                     MANAGED_CALL
                     return $?
                 fi
             fi ;;
    esac
    RAW_CALL
}"#;
const ZSH_RESTORE: &str = r#"if (( ${+YOLO_CODEX_ORIGINAL_ZDOTDIR} )); then
    export ZDOTDIR=$YOLO_CODEX_ORIGINAL_ZDOTDIR
    unset YOLO_CODEX_ORIGINAL_ZDOTDIR
else
    unset ZDOTDIR
fi
"#;
const ZSH_USER_STARTUP: &str = r#"
if [[ -r "${ZDOTDIR-$HOME}/.zshenv" ]]; then
    builtin source "${ZDOTDIR-$HOME}/.zshenv"
fi
"#;

/// Keep the returned directory alive while the Worker owns the shell. The shell only
/// uses it to load its first startup file and immediately restores the user's ZDOTDIR.
pub fn configure(
    command: &mut CommandBuilder,
    shell: impl AsRef<Path>,
    args: &[String],
) -> Option<TempDir> {
    configure_providers(command, shell, args, &[])
}

/// Export functions only for installed integrations. The shell startup still
/// runs the user's rc and respects their aliases and functions.
pub fn configure_providers(
    command: &mut CommandBuilder,
    shell: impl AsRef<Path>,
    args: &[String],
    providers: &[(
        &str,
        &str,
        &yolo_hook_installation_contract::HookInstallSpec,
    )],
) -> Option<TempDir> {
    prepare(command, shell.as_ref(), args, providers).unwrap_or_else(|error| {
        tracing::warn!(%error, "could not prepare interactive Codex shell integration");
        None
    })
}

fn prepare(
    command: &mut CommandBuilder,
    shell: &Path,
    args: &[String],
    providers: &[(
        &str,
        &str,
        &yolo_hook_installation_contract::HookInstallSpec,
    )],
) -> io::Result<Option<TempDir>> {
    let shell = shell.file_name().and_then(|name| name.to_str());
    if args != [LOGIN_ARGUMENT] || !matches!(shell, Some("bash" | "zsh")) {
        return Ok(None);
    }
    let mut functions = Vec::new();
    let codex_spec = crate::install_spec();
    if configured(command, codex_spec) {
        let flags = format!(
            "{} {NETWORK_FLAGS}",
            crate::identity::managed_launch::NO_DAEMON
        );
        let call = |flags: &str| {
            if providers.is_empty() {
                format!("command codex {flags} \"$@\"")
            } else {
                dispatch("codex", crate::identity::KIND, flags)
            }
        };
        let function = FUNCTION
            .replace("DISABLE_FLAGS", NETWORK_FLAGS)
            .replace("FLAG", crate::identity::managed_launch::NO_DAEMON)
            .replace("MANAGED_CALL", &call(&flags))
            .replace("RAW_CALL", &call(""));
        functions.push(("codex", function));
    }
    for &(name, id, spec) in providers {
        if name != "codex" && configured(command, spec) {
            functions.push((name, format!("() {{ {}\n}}", dispatch(name, id, ""))));
        }
    }
    if functions.is_empty() {
        return Ok(None);
    }
    if shell == Some("bash") {
        for (name, function) in functions {
            let key = format!("BASH_FUNC_{name}%%");
            if command.get_env(&key).is_none() {
                command.env(key, function);
            }
        }
        return Ok(None);
    }
    let directory = tempfile::Builder::new()
        .prefix("yolo-codex-shell-")
        .permissions(fs::Permissions::from_mode(OWNER_DIRECTORY_MODE))
        .tempdir()?;
    yolo_paths::directory::PrivateDirectory::open(directory.path()).map_err(io::Error::other)?;
    let mut script = ZSH_RESTORE.to_owned();
    for (name, function) in functions {
        let body = function.strip_prefix("() ").expect("shell function body");
        script.push_str(&format!("if [[ -o interactive ]] && (( ! $+functions[{name}] && ! $+aliases[{name}] )); then\n    function {name} {body}\nfi\n"));
    }
    script.push_str(ZSH_USER_STARTUP);
    fs::write(directory.path().join(ZSHENV), script)?;
    if let Some(original) = command.get_env(ZDOTDIR).map(ToOwned::to_owned) {
        command.env(ORIGINAL_ZDOTDIR, original);
    } else {
        command.env_remove(ORIGINAL_ZDOTDIR);
    }
    command.env(ZDOTDIR, directory.path());
    Ok(Some(directory))
}

fn configured(
    command: &CommandBuilder,
    spec: &yolo_hook_installation_contract::HookInstallSpec,
) -> bool {
    resolve_home(spec, None, |name| {
        command.get_env(name).map(ToOwned::to_owned)
    })
    .is_ok_and(|home| {
        home.join(spec.file_name).is_file()
            && inspect(spec, &home).is_ok_and(|state| state.status == IntegrationStatus::Configured)
    })
}

fn dispatch(name: &str, kind: &str, flags: &str) -> String {
    format!(
        r#"if [ "${{YOLO_SAVE_AGENT_ENV:-}}" = 1 ] && [ -t 0 ] && [ -t 1 ]; then
        "$YOLO_HOOK_EXECUTABLE" internal host launch-agent {kind} -- {flags} "$@"
    else
        command {name} {flags} "$@"
    fi"#
    )
}

pub fn configure_login_shell(command: &mut portable_pty::CommandBuilder, shell: &Path, args: &[String],
    providers: &yolo_agent_provider_runtime::ProviderRuntimeRegistry) -> Option<impl Drop + use<>> {
    let rows: Vec<_> = providers.runtimes().filter_map(|provider| Some((
        provider.launch_executable()?, provider.descriptor().kind().as_str(), provider.install_spec()?
    ))).collect();
    configure_providers(command, shell, args, &rows)
}
