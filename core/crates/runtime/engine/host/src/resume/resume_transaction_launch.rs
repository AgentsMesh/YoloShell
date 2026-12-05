use crate::agent::launch::{apply_resume_with_registry, matches_previous_resume};
use super::*;
use yolo_agent_launch::saved_environment;

impl Host {
    pub(crate) fn prepare_resume_launch(
        &self,
        manifest: &TerminalManifest,
        binding: &ResumeBinding,
        intent: ResumeIntent,
        previous_runtime_epoch: Uuid,
    ) -> Result<WorkerLaunchSpec> {
        anyhow::ensure!(
            self.namespace
                .file_is_missing(&self.paths.worker_launch(manifest.terminal_id))?,
            RESUME_LAUNCH_WITHOUT_TRANSACTION
        );
        let command = binding.launch_command(manifest);
        let resume = match binding {
            ResumeBinding::Provider(binding) => Some((binding, intent)),
            ResumeBinding::Shell(_) => None,
        };
        let mut launch = self.prepare_worker_launch(manifest, command, resume, None)?;
        if let ResumeBinding::Provider(binding) = binding {
            saved_environment::select(&self.namespace, &self.paths, &mut launch, binding, previous_runtime_epoch)?;
        }
        self.validate_resume_launch(manifest, &launch, binding, intent, previous_runtime_epoch)?;
        Ok(launch)
    }

    pub(crate) fn validate_resume_launch(
        &self,
        manifest: &TerminalManifest,
        launch: &WorkerLaunchSpec,
        binding: &ResumeBinding,
        intent: ResumeIntent,
        previous_runtime_epoch: Uuid,
    ) -> Result<()> {
        anyhow::ensure!(
            launch.schema_version == WORKER_LAUNCH_SCHEMA_VERSION
                && launch.terminal_id == manifest.terminal_id
                && !launch.runtime_epoch.is_nil()
                && launch.runtime_epoch != previous_runtime_epoch
                && !launch.worker_id.is_nil()
                && launch.worker_id != launch.runtime_epoch
                && launch.controller_generation != 0
                && valid_lower_hex(&launch.auth_token, WORKER_AUTH_TOKEN_HEX_LENGTH),
            RESUME_EVIDENCE_MISMATCH
        );
        let command = binding.launch_command(manifest);
        let identity = CreationLaunchIdentity {
            runtime_epoch: launch.runtime_epoch, worker_id: launch.worker_id, auth_token: launch.auth_token.clone(),
        };
        let provider = match binding {
            ResumeBinding::Provider(agent) => Some((agent, intent)),
            ResumeBinding::Shell(_) => None,
        };
        let mut expected = self.prepare_worker_launch(manifest, command, provider, Some(&identity))?;
        expected.controller_generation = launch.controller_generation;
        if let Some((binding, _)) = provider {
            saved_environment::select(&self.namespace, &self.paths, &mut expected, binding, previous_runtime_epoch)?;
        }
        // Caller context is durable launch evidence; the resume plan has no
        // separate source for it, so the persisted launch remains authoritative.
        expected.context = launch.context;
        anyhow::ensure!(&expected == launch, RESUME_EVIDENCE_MISMATCH);
        Ok(())
    }

    pub(crate) fn validate_transaction_launch(
        &self,
        manifest: &TerminalManifest,
        transaction: &ResumeTransaction,
        launch: &WorkerLaunchSpec,
    ) -> Result<()> {
        transaction.validate_launch(launch)?;
        let command = transaction.target.launch_command(manifest);
        anyhow::ensure!(
            launch.schema_version == WORKER_LAUNCH_SCHEMA_VERSION
                && launch.socket_path == self.paths.worker_socket(manifest.terminal_id)?
                && launch.command == command.executable.to_string_lossy()
                && launch.args == command.args
                && launch.cwd == command.cwd
                && normalize_terminal_columns(launch.cols)
                    == normalize_terminal_columns(manifest.cols)
                && normalize_terminal_rows(launch.rows) == normalize_terminal_rows(manifest.rows)
                && launch.controller_generation != 0
                && valid_lower_hex(&launch.auth_token, WORKER_AUTH_TOKEN_HEX_LENGTH),
            RESUME_EVIDENCE_MISMATCH
        );
        let target_matches = match &transaction.target {
            ResumeTarget::Shell { .. } => {
                launch.environment.is_empty() && launch.initial_input.is_none()
            }
            ResumeTarget::Provider { binding, .. } => {
                let mut expected = launch.clone();
                expected.environment.clear();
                expected.initial_input = None;
                apply_resume_with_registry(
                    &mut expected,
                    binding,
                    transaction.intent,
                    self.agent_registry.as_ref(),
                )?;
                if let Some(source) = saved_environment::source(launch.initial_input.as_deref()) {
                    saved_environment::select(&self.namespace, &self.paths, &mut expected, binding, source)?;
                }
                expected == *launch || matches_previous_resume(launch, binding, self.agent_registry.as_ref())?
            }
        };
        anyhow::ensure!(target_matches, RESUME_EVIDENCE_MISMATCH);
        Ok(())
    }
}

pub fn environment_binding(namespace: &crate::namespace_lease::NamespaceLease, paths: &Paths, id: Uuid, current: Uuid, source_epoch: Uuid) -> Result<AgentBinding> {
    let transaction: ResumeTransaction = namespace.read_json(&paths.resume_transaction(id))?;
    transaction.validate_for(id)?;
    anyhow::ensure!(
        transaction.planned_runtime_epoch == current
            && source_epoch != current
            && saved_environment::source(transaction.launch.initial_input.as_deref()) == Some(source_epoch),
        RESUME_EVIDENCE_MISMATCH
    );
    let ResumeTarget::Provider { binding, .. } = transaction.target else { bail!(RESUME_EVIDENCE_MISMATCH) };
    Ok(binding)
}
