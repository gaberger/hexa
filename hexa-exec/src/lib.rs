//! hexa-exec — the single-agent execution loop (ADR-2606071340 P1).
//!
//! The ReAct tool-use loop (`direct_react`), the single-shot executor
//! (`direct_exec`), per-run git-worktree isolation (`direct_workspace`,
//! ADR-2606071323), transcript compression, the tool-use protocol
//! (`simple_agent`), and the curated guarded `tools` library. Depends only on
//! hexa-core (ports/types), hexa-graph (code-graph context), and hexa-git
//! (worktree/commit) — no daemon coupling, so the agent loop is reusable
//! outside hexa-nexus.

// `#[async_trait]` marks each method `#[must_use]` and returns a boxed future, which is
// already must-use; clippy 1.99's `double_must_use` flags the pair in the expansion.
#![allow(clippy::double_must_use)]

pub mod local_store;
pub mod provenance;
pub mod adversarial;
pub mod compress;
// Every gate command runs inside a confinement (ADR-2611291346).
pub mod confine;
pub mod confine_container;
pub mod confine_landlock;
pub mod confine_none;
pub mod confine_record;
pub mod confine_sandbox_exec;
pub mod direct_apply;
pub mod direct_exec;
pub mod direct_react;
pub mod do_task;
pub mod egm;
pub mod forge_forgejo;
pub mod forge_github;
pub mod forge_filing;
pub mod frontier;
pub mod git_history;
pub mod git_worktrees;
// The hook event log on disk (ADR-2611291405).
pub mod hook_event_store;
pub mod ports;
pub mod direct_workspace;
pub mod resource_governor;
pub mod simple_agent;
pub mod spec_author;
pub mod telegram_notifier;
// Running a scenario's test or a gate, here or remotely (ADR-2611191120).
pub mod test_exec;
pub mod tool_registry;
// Score a transcript of a model using hexa against a scenario (ADR-2611160910).
pub mod usage_eval;
pub mod tools;

/// The repository the tools operate on.
///
/// `HEXA_REPO_ROOT`, else the CURRENT DIRECTORY. It used to fall back to
/// `/home/gary/hexa-intf` — one contributor's checkout, hardcoded into eleven tools. On any other
/// machine, and in any other project, every `repo_read` and `repo_grep` resolved against a path
/// that does not exist and returned `ok=false`.
///
/// That failure is invisible from the outside. The ReAct loop watched devstral-small-2:24b call
/// `repo_read` thirteen times with perfectly correct arguments, get nothing back each time, and
/// give up — which reads as a model that cannot follow through, not as a tool pointed at a
/// stranger's home directory. hexa "installs INTO a target project"; the tools have to look there.
pub fn repo_root() -> String {
    std::env::var("HEXA_REPO_ROOT").unwrap_or_else(|_| {
        std::env::current_dir()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|_| ".".to_string())
    })
}

/// The tools the agent loop may call — every adapter behind the [`ports::Tool`]
/// port, registered here, at the crate root, so the loop never names one.
pub fn default_tools() -> tool_registry::ToolRegistry {
    use std::sync::Arc;
    use tools::*;
    let ledger: Arc<dyn ports::ToolLedger> = Arc::new(local_store::LocalLedger);
    let mut reg = tool_registry::ToolRegistry::new();
    reg.register(Arc::new(cargo_check::CargoCheck));
    reg.register(Arc::new(dep_audit::DepAudit));
    reg.register(Arc::new(repo_grep::RepoGrep));
    reg.register(Arc::new(repo_read::RepoRead));
    reg.register(Arc::new(repo_read_symbol::RepoReadSymbol::new(hexa_graph::graph_store())));
    reg.register(Arc::new(secret_scan::SecretScan));
    reg.register(Arc::new(web_search::WebSearch));
    reg.register(Arc::new(adr_draft::AdrDraft::new(ledger.clone())));
    reg.register(Arc::new(spec_draft::SpecDraft::new(ledger.clone())));
    reg.register(Arc::new(code_patch::CodePatch::new(ledger.clone())));
    reg.register(Arc::new(cost_meter::CostMeter::new(ledger.clone())));
    reg.register(Arc::new(workplan_emit::WorkplanEmit::new(ledger.clone())));
    reg.register(Arc::new(adr_status_set::AdrStatusSet::new(ledger)));
    reg.register(Arc::new(workspace_boundary_check::WorkspaceBoundaryCheck));
    reg.register(Arc::new(escalate_to_operator::EscalateToOperator::new(Arc::new(telegram_notifier::TelegramNotifier::from_env()))));
    reg.register(Arc::new(typescript_check::TypescriptCheck));
    reg.register(Arc::new(memory_search::MemorySearch::new(Arc::new(memory()))));
    reg
}

/// A run's dependencies, wired: the default tools, and worktrees on git.
pub fn default_deps() -> direct_exec::ExecDeps {
    direct_exec::ExecDeps {
        tools: std::sync::Arc::new(default_tools()),
        worktrees: std::sync::Arc::new(git_worktrees::GitWorktrees),
        frontier: frontier_agent(),
        runs: std::sync::Arc::new(local_store::LocalRuns),
        memory: std::sync::Arc::new(memory()),
    }
}

/// The hook event log, in hexa's state directory (ADR-2611291405 §4): the
/// store the hooks append to and `hexa insight hooks` and `hexa doctor` read.
pub fn hook_events() -> std::sync::Arc<dyn hexa_core::ports::hook_events::HookEventStore> {
    std::sync::Arc::new(hook_event_store::FileHookEvents::at(local_store::state_dir()))
}

/// The branch history harden's batch bisection moves, on git (ADR-2610160756 §4).
pub fn default_git_history() -> std::sync::Arc<dyn ports::GitHistory> {
    std::sync::Arc::new(git_history::GitHistoryCli)
}

/// Run one direct task on the default dependencies.
/// See [`do_task::execute_direct_with`].
pub async fn execute_direct(task: direct_exec::DirectTask) -> direct_exec::DirectResult {
    do_task::execute_direct_with(&default_deps(), task).await
}

/// [`execute_direct`], with what the run's candidates did (ADR-2611291404 §7).
/// See [`do_task::execute_direct_traced_with`].
pub async fn execute_direct_traced(task: direct_exec::DirectTask) -> (direct_exec::DirectResult, direct_react::Cascade) {
    do_task::execute_direct_traced_with(&default_deps(), task).await
}

/// Draft a spec from an ADR and its ports, on the registry-backed backends.
/// See [`spec_author::draft`] (ADR-2610221540 §2).
pub async fn draft_spec(model: &str, root: &std::path::Path, adr_id: &str) -> Result<spec_author::Drafted, String> {
    spec_author::draft(&hexa_infer::wiring::RegistryBackends, model, root, adr_id).await
}

/// Generate an accepted spec's tests, red, on the registry-backed backends.
/// See [`spec_author::generate_tests`] (ADR-2610221540 §5).
pub async fn generate_spec_tests(
    model: &str,
    root: &std::path::Path,
    spec: &hexa_core::ports::spec::Spec,
    krate: &std::path::Path,
    path_env: &str,
    options: &spec_author::TestOptions,
) -> Result<spec_author::Generated, String> {
    spec_author::generate_tests_with(&hexa_infer::wiring::RegistryBackends, model, root, spec, krate, path_env, options).await
}

/// The memory store, wired: `memory.jsonl` files under the project or `~/.hexa`.
/// Pin the project memory store to `dir` for the rest of this process: the session's work
/// checkout (ADR-2612011643 decision 2). The composition root's face of
/// `local_store::pin_memory_project`, so a primary adapter never reaches the store directly.
pub fn pin_memory_project(dir: std::path::PathBuf) {
    local_store::pin_memory_project(dir);
}

pub fn memory() -> impl ports::MemoryStore {
    local_store::LocalMemory
}

/// [`ports::SpendLog`] on hexa-infer's spend log and the project's budget.
/// Wiring, so it lives at the crate root: the frontier adapter holds the
/// port, and only this file names the crate behind it (ADR-2610271649 §5).
struct InferSpend;

impl ports::SpendLog for InferSpend {
    fn check_budget(&self) -> Result<(), String> {
        hexa_infer::spend_budget_check()
    }
    fn record_frontier(&self, reply: &serde_json::Value, input_tokens: u64, output_tokens: u64, cost_usd: Option<f64>, source: &str) {
        let model = hexa_infer::spend::model_from_frontier_json(reply);
        hexa_infer::spend::record_with(&model, input_tokens, output_tokens, cost_usd, source);
    }
    /// The delegate's call row and its run row, under one run id
    /// (ADR-2611300700 §1). Its cost is the one it reported, else the
    /// operator's rates, else unpriced.
    fn record_frontier_run(&self, reply: &serde_json::Value, source: &str, outcome: hexa_core::ports::run_cost::Outcome) {
        use hexa_core::ports::run_cost::{cost, flags, RunRecord};
        let model = hexa_infer::spend::model_from_frontier_json(reply);
        let usage = hexa_infer::spend::run_usage_of_answer(reply);
        let run_id = hexa_infer::new_run_id();
        let call = hexa_infer::ports::Usage {
            input_tokens: usage.input_tokens,
            output_tokens: usage.output_tokens,
            cache_read_tokens: usage.cache_read_tokens,
            cache_write_tokens: usage.cache_write_tokens,
            cost_usd: usage.reported_cost_usd,
        };
        hexa_infer::spend::record_call(&model, &call, Some(&run_id), source);
        let settings = hexa_infer::run_settings();
        hexa_infer::record_run(&RunRecord {
            run_id,
            source: source.to_string(),
            cost_usd: cost(&usage, hexa_infer::run_rates(&model).as_ref()),
            flags: flags(&usage, outcome, &settings.cache),
            model,
            usage,
            outcome,
            upstream_switches: None,
        });
    }
}

/// The frontier agent, wired: the operator's logged-in `claude` CLI.
pub fn frontier_agent() -> std::sync::Arc<dyn ports::Frontier> {
    std::sync::Arc::new(frontier::ClaudeCli::new(std::sync::Arc::new(InferSpend)).with_caps(hexa_infer::run_settings().caps))
}

/// The forge for `target`, wired (ADR-2611031914 §1): `gh` at `gh` for
/// GitHub, the REST API v1 at `base_url` for Forgejo. Callers hold the port;
/// only this file names the adapters.
pub fn forge(
    target: &hexa_core::ports::forge::ForgeTarget,
    base_url: &str,
    gh: &std::path::Path,
) -> Result<Box<dyn ports::ForgeBoth>, hexa_core::ports::forge::ForgeError> {
    use hexa_core::ports::forge::ForgeKind;
    Ok(match target.kind {
        ForgeKind::Github => Box::new(forge_github::ForgeGithub::new(target, gh)),
        ForgeKind::Forgejo => Box::new(forge_forgejo::ForgeForgejo::new(target, base_url)?),
    })
}

/// The forge hosts file, wired: `$HEXA_HOME/forges.json`.
pub fn forge_hosts() -> impl ports::ForgeHosts {
    local_store::LocalForgeHosts
}

/// The per-target filing lock, wired: flock files under `$HEXA_HOME/locks`.
pub fn target_lock() -> impl ports::TargetLock {
    local_store::LocalTargetLock
}

/// The gap log, wired: `~/.hexa/gaps.jsonl` (ADR-2610301500).
pub fn gap_log() -> impl ports::GapLog {
    local_store::LocalGaps
}

/// The run log, wired: the local runs file.
pub fn run_log() -> impl ports::RunLog {
    local_store::LocalRuns
}

/// The confinement adapters, wired (ADR-2611291346 §3): `none`, `landlock`,
/// `container` and `sandbox-exec`, behind the [`ports::Confinement`] port.
/// `confine::resolve` picks one by the project's `sandbox.adapter`.
pub fn confinements() -> Vec<std::sync::Arc<dyn ports::Confinement>> {
    // The launcher is hexa itself, and only hexa answers its hidden verb. A
    // test binary handed `__hexa-confine run <spec>` reads them as test
    // filters and runs tests that start gates, each starting it again: so a
    // process that is not the hexa binary has no launcher, and `auto` falls
    // back to `none` with its note.
    let launcher = std::env::current_exe()
        .ok()
        .filter(|p| p.file_stem().and_then(|s| s.to_str()) == Some("hexa"));
    confine_record::switched(vec![
        std::sync::Arc::new(confine_none::NoConfinement),
        std::sync::Arc::new(confine_landlock::Landlock { launcher }),
        std::sync::Arc::new(confine_container::Container),
        std::sync::Arc::new(confine_sandbox_exec::SandboxExec),
    ])
}

/// The hidden verb the landlock adapter's launcher answers to.
pub const CONFINE_VERB: &str = confine_landlock::VERB;

/// The launcher's entry, called by the binary before it parses its
/// arguments when the first one is [`CONFINE_VERB`]. Returns the exit code.
pub fn confine_main(args: &[String]) -> i32 {
    confine_landlock::main(args)
}

/// Where hexa keeps user-level state: `$HEXA_HOME`, else `~/.hexa`. The run
/// records (`runs/`) live under it, beside the feeds the stores above write.
pub fn state_dir() -> std::path::PathBuf {
    local_store::state_dir()
}

/// Where a build's receipt goes, wired: `PROVENANCE.md` in the target.
pub fn provenance_store() -> impl ports::Provenance {
    provenance::ProvenanceFile
}
