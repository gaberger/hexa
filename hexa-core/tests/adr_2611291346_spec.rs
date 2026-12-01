//! ADR-2611291346: a gate runs model-written code inside a confinement.
//! The scenarios the domain decides: the policy `resolve_policy` builds from
//! `.hexa/project.json → sandbox`, the adapter `resolve_adapter` picks, and
//! how a record's `confined` field is read. Written from the accepted spec
//! `docs/specs/ADR-2611291346.json` before the code.

use std::path::PathBuf;

use hexa_core::ports::confinement::{
    read_confined, resolve_adapter, resolve_policy, Availability, Confined, EnvPolicy, Platform, SandboxConfig,
};

fn home() -> PathBuf {
    PathBuf::from("/home/someone")
}

fn worktree() -> PathBuf {
    PathBuf::from("/work/tree")
}

fn caches() -> Vec<PathBuf> {
    vec![PathBuf::from("/work/tree/target"), PathBuf::from("/home/someone/.cargo")]
}

fn config(json: &str) -> SandboxConfig {
    serde_json::from_str(json).unwrap_or_else(|e| panic!("{json}: {e}"))
}

fn vars(names: &[&str]) -> Vec<(String, String)> {
    names.iter().map(|n| (n.to_string(), format!("value-of-{n}"))).collect()
}

fn names(v: &[(String, String)]) -> Vec<String> {
    let mut n: Vec<String> = v.iter().map(|(k, _)| k.clone()).collect();
    n.sort();
    n
}

fn available(_: &str) -> Availability {
    Availability::Available
}

// ── §2 the policy ────────────────────────────────────────────────────────────

/// S03: with no sandbox section, the gate keeps PATH, HOME and CARGO_HOME and
/// loses every credential.
#[test]
fn s03_the_default_environment_keeps_the_toolchain_and_drops_every_credential() {
    let p = resolve_policy(&SandboxConfig::default(), &worktree(), &caches(), &home());
    let env = vars(&["PATH", "HOME", "CARGO_HOME", "AWS_SECRET_ACCESS_KEY", "SSH_AUTH_SOCK", "GH_TOKEN"]);
    let seen = names(&p.env_from(env));
    assert_eq!(seen, vec!["CARGO_HOME", "HOME", "PATH"], "{p:?}");
    for kept in ["PATH", "HOME", "CARGO_HOME", "LC_ALL", "HEXA_TEST_ANYTHING", "HEXA_NO_SKIP", "TMPDIR"] {
        assert!(p.keeps(kept), "{kept} reaches the gate: {p:?}");
    }
    for dropped in ["AWS_SECRET_ACCESS_KEY", "SSH_AUTH_SOCK", "GH_TOKEN", "GITHUB_TOKEN", "OPENAI_API_KEY"] {
        assert!(!p.keeps(dropped), "{dropped} does not reach the gate: {p:?}");
    }
    assert!(!p.env_inherited(), "{p:?}");
}

/// S04: the project's sandbox section extends each default rather than
/// replacing it.
#[test]
fn s04_the_projects_sandbox_section_extends_each_default() {
    let c = config(
        r#"{"env_allow":["DATABASE_URL"],"allow_hosts":["crates.io"],"write_allow":["/tmp/fixtures"],"deny_read":["~/private"]}"#,
    );
    let p = resolve_policy(&c, &worktree(), &caches(), &home());
    assert!(p.keeps("DATABASE_URL"), "{p:?}");
    assert!(p.keeps("PATH"), "the defaults stay: {p:?}");
    assert!(!p.keeps("GH_TOKEN"), "{p:?}");
    assert!(p.allows_host("crates.io"), "{p:?}");
    assert!(!p.allows_host("example.org"), "{p:?}");
    for w in [worktree(), PathBuf::from("/work/tree/target"), home().join(".cargo"), PathBuf::from("/tmp/fixtures")] {
        assert!(p.writable.contains(&w), "{} is writable: {p:?}", w.display());
    }
    for r in [home().join("private"), home().join(".ssh"), home().join(".aws"), home().join(".config/gh")] {
        assert!(p.deny_read.contains(&r), "{} is not readable: {p:?}", r.display());
    }
}

/// S05: with no sandbox section, nothing but loopback is reachable.
#[test]
fn s05_with_no_sandbox_section_only_loopback_is_reachable() {
    let p = resolve_policy(&SandboxConfig::default(), &worktree(), &caches(), &home());
    assert!(p.allow_hosts.is_empty(), "{p:?}");
    for host in ["crates.io", "static.crates.io", "github.com", "10.0.0.1"] {
        assert!(!p.allows_host(host), "{host} is not reachable: {p:?}");
    }
    for host in ["127.0.0.1", "localhost", "::1"] {
        assert!(p.allows_host(host), "{host} is loopback inside the confinement: {p:?}");
    }
}

// ── §3 the adapter ───────────────────────────────────────────────────────────

/// S09: auto on Linux picks landlock when its probe says it can confine.
#[test]
fn s09_auto_on_linux_picks_landlock_when_its_probe_says_available() {
    let p = resolve_policy(&config(r#"{"adapter":"auto"}"#), &worktree(), &caches(), &home());
    let r = resolve_adapter(&p, Platform::Linux, false, &available).expect("resolves");
    assert_eq!(r.adapter, "landlock", "{r:?}");
    assert_eq!(r.confined, "landlock", "{r:?}");
    assert_eq!(r.note, None, "{r:?}");
}

/// S10: an adapter hexa does not know is refused, naming the field and every
/// accepted name.
#[test]
fn s10_an_unknown_adapter_is_refused_naming_the_field_and_the_accepted_names() {
    let p = resolve_policy(&config(r#"{"adapter":"chroot"}"#), &worktree(), &caches(), &home());
    let e = resolve_adapter(&p, Platform::Linux, false, &available).expect_err("chroot is not an adapter");
    assert_eq!(e.setting, "sandbox.adapter", "{e:?}");
    let text = e.to_string();
    assert!(text.contains("chroot"), "{text}");
    for name in ["none", "landlock", "container", "sandbox-exec", "auto"] {
        assert!(text.contains(name), "names {name}: {text}");
    }
}

// ── §4 no silent fallback ────────────────────────────────────────────────────

/// S12 (the resolution): a named adapter whose probe fails is an error with
/// the code, the probe's reason and the setting; it never becomes none.
#[test]
fn s12_a_named_adapter_that_cannot_confine_is_an_error_never_none() {
    let p = resolve_policy(&config(r#"{"adapter":"landlock"}"#), &worktree(), &caches(), &home());
    let probe = |a: &str| {
        if a == "landlock" {
            Availability::Unavailable("no Landlock in the kernel".into())
        } else {
            Availability::Available
        }
    };
    let e = resolve_adapter(&p, Platform::Linux, false, &probe).expect_err("landlock cannot confine here");
    assert_eq!(e.code, "confinement-unavailable", "{e:?}");
    assert!(e.reason.contains("no Landlock in the kernel"), "{e:?}");
    assert_eq!(e.setting, "sandbox.adapter", "{e:?}");
}

/// S13 (the resolution): auto with nothing available resolves to none, and
/// says so in the line every run prints first.
#[test]
fn s13_auto_with_nothing_available_says_so_in_its_note() {
    let p = resolve_policy(&config(r#"{"adapter":"auto"}"#), &worktree(), &caches(), &home());
    let probe = |_: &str| Availability::Unavailable("user namespaces are disabled".into());
    let r = resolve_adapter(&p, Platform::Linux, false, &probe).expect("auto may resolve to none");
    assert_eq!(r.adapter, "none", "{r:?}");
    assert_eq!(r.confined, "none", "{r:?}");
    assert_eq!(
        r.note.as_deref(),
        Some("confinement: none (auto: landlock unavailable: user namespaces are disabled)"),
        "{r:?}"
    );
}

// ── §5 the record ────────────────────────────────────────────────────────────

/// S15: a record from before this decision, with no confined field, reads as
/// unknown, never as confined.
#[test]
fn s15_a_record_without_a_confined_field_reads_as_unknown() {
    assert_eq!(read_confined(None), Confined::Unknown);
    assert!(!read_confined(None).is_confined());
    assert_eq!(read_confined(Some("")), Confined::Unknown);
    assert_eq!(read_confined(Some("chroot")), Confined::Unknown, "an unknown value is not a confinement");
    assert!(!read_confined(Some("chroot")).is_confined());
    assert_eq!(read_confined(Some("none")), Confined::Unconfined);
    assert!(!read_confined(Some("none")).is_confined());
    assert!(!read_confined(Some("remote")).is_confined(), "hexa did not confine a remote run");
    assert!(!read_confined(Some("harness")).is_confined(), "hexa did not confine a managed run");
    assert!(read_confined(Some("landlock")).is_confined());
    assert_eq!(read_confined(Some("landlock")), Confined::By("landlock".into()));
}

// ── §8 where something else confines ────────────────────────────────────────

/// S23: under managed mode with no adapter named, hexa wraps with none and
/// records that the harness confines.
#[test]
fn s23_managed_mode_with_no_adapter_named_records_the_harness() {
    let p = resolve_policy(&SandboxConfig::default(), &worktree(), &caches(), &home());
    let r = resolve_adapter(&p, Platform::Linux, true, &available).expect("resolves");
    assert_eq!(r.adapter, "none", "{r:?}");
    assert_eq!(r.confined, "harness", "{r:?}");
    assert_eq!(r.note, None, "{r:?}");
    assert_eq!(p.confined_as(&r).trailer(), "confined: harness");
}

/// S24: under managed mode, an adapter the project names still wraps.
#[test]
fn s24_managed_mode_with_landlock_named_still_wraps_with_landlock() {
    let p = resolve_policy(&config(r#"{"adapter":"landlock"}"#), &worktree(), &caches(), &home());
    let r = resolve_adapter(&p, Platform::Linux, true, &available).expect("resolves");
    assert_eq!(r.adapter, "landlock", "{r:?}");
    assert_eq!(r.confined, "landlock", "{r:?}");
    assert_eq!(p.confined_as(&r).trailer(), "confined: landlock");
}

// ── §9 the default ───────────────────────────────────────────────────────────

/// S25: with no sandbox section, the adapter is auto.
#[test]
fn s25_the_default_adapter_is_auto() {
    let p = resolve_policy(&SandboxConfig::default(), &worktree(), &caches(), &home());
    assert_eq!(p.adapter, "auto", "{p:?}");
    assert!(!p.named, "{p:?}");
}

/// S26: a project that says none keeps none; the default does not override it.
#[test]
fn s26_an_explicit_none_is_kept() {
    let p = resolve_policy(&config(r#"{"adapter":"none"}"#), &worktree(), &caches(), &home());
    assert_eq!(p.adapter, "none", "{p:?}");
    assert!(p.named, "{p:?}");
    let r = resolve_adapter(&p, Platform::Linux, false, &available).expect("resolves");
    assert_eq!(r.adapter, "none", "{r:?}");
    assert_eq!(r.confined, "none", "{r:?}");
    assert_eq!(r.note, None, "an explicit none prints no auto line: {r:?}");
}

// ── §2 the inherited environment, in the record ─────────────────────────────

/// S07 (the policy): env_allow ["*"] inherits everything and the record says so.
#[test]
fn s07_env_allow_star_inherits_the_environment_and_the_record_says_so() {
    let p = resolve_policy(&config(r#"{"env_allow":["*"],"adapter":"none"}"#), &worktree(), &caches(), &home());
    assert_eq!(p.env, EnvPolicy::Inherited, "{p:?}");
    assert!(p.env_inherited());
    let env = vars(&["PATH", "GH_TOKEN", "AWS_SECRET_ACCESS_KEY"]);
    assert_eq!(names(&p.env_from(env)), vec!["AWS_SECRET_ACCESS_KEY", "GH_TOKEN", "PATH"]);
    let r = resolve_adapter(&p, Platform::Linux, false, &available).expect("resolves");
    assert_eq!(p.confined_as(&r).trailer(), "confined: none; env: inherited");
}
