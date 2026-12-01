//! Which hexa verb a plain-English request names (ADR-2610271308). Pure: the
//! caller confirms and runs what is routed.

/// One routed command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    /// For `Hexa`, the arguments after `hexa`; for `Shell`, the whole command.
    pub command: String,
    /// It changes or deletes something, so it needs confirmation even with `--yes`.
    pub destructive: bool,
    /// One line saying what it will do.
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Routed {
    /// A hexa verb: run as `hexa <command>`.
    Hexa(Route),
    /// A command that is not hexa's, such as `git status`.
    Shell(Route),
    /// Nothing in the table matches: say so, never guess.
    None,
}

/// How strongly a request names a route (ADR-2611291409 §1): the verb's own
/// name, a two-word phrase, one common word, or a word that only hints.
pub const STRONG: u32 = 100;
/// A phrase of two or more cue words.
pub const CLEAR: u32 = 80;
/// One common word.
pub const WEAK: u32 = 60;
/// A word that only hints, such as "setup" for the install check.
pub const FAINT: u32 = 40;

/// The default `hey.min_score`: a top score below it is unsure.
pub const DEFAULT_MIN_SCORE: u32 = 50;
/// The default `hey.min_margin`: a gap to the second below it is unsure.
pub const DEFAULT_MIN_MARGIN: u32 = 20;

/// One route that matched, with its score.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScoredRoute {
    /// The route: `Routed::Hexa` or `Routed::Shell`, never `Routed::None`.
    pub routed: Routed,
    /// How strongly the request named it, 0 to 100.
    pub score: u32,
}

/// The ask band (ADR-2611291409 §2): below `min_score`, or within
/// `min_margin` of the second, a call is unsure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Band {
    /// The least score a sure top may have.
    pub min_score: u32,
    /// The least gap a sure top keeps to the second.
    pub min_margin: u32,
}

impl Default for Band {
    fn default() -> Self {
        Band { min_score: DEFAULT_MIN_SCORE, min_margin: DEFAULT_MIN_MARGIN }
    }
}

/// `hey.min_score` and `hey.min_margin` from a parsed `.hexa/project.json`,
/// each defaulted when absent.
pub fn band_in(cfg: &serde_json::Value) -> Band {
    let get = |k: &str, d: u32| {
        cfg.pointer(&format!("/hey/{k}"))
            .and_then(serde_json::Value::as_u64)
            .map_or(d, |v| v.min(u64::from(u32::MAX)) as u32)
    };
    Band {
        min_score: get("min_score", DEFAULT_MIN_SCORE),
        min_margin: get("min_margin", DEFAULT_MIN_MARGIN),
    }
}

/// Whether a ranking is in the ask band. No candidate is not unsure: it is
/// no route.
pub fn unsure(ranked: &[ScoredRoute], band: &Band) -> bool {
    match ranked {
        [] => false,
        [top] => top.score < band.min_score,
        [top, second, ..] => {
            top.score < band.min_score || top.score.saturating_sub(second.score) < band.min_margin
        }
    }
}

/// Every hexa command `route` can produce. An argument is written as
/// `<placeholder>`; the check runs the words before it with `--help`.
const HEXA_COMMANDS: &[&str] = &[
    "analyze .",
    "loop",
    "go",
    "adr gates",
    "doctor",
    "self-update --check",
    "harden <path>",
    "graph consumers <path>",
    "memory search <words>",
    "dev worktree list",
    "dev worktree cleanup",
    "status",
    "docs check",
    "plan list",
    "plan reconcile --all --update",
    "config inference list",
    "config inference test --all",
    "design brainstorm <idea>",
    "design review <path>",
    "drift",
];

/// Every hexa command the table can route to, so each can be checked against
/// the CLI.
pub fn hexa_commands() -> Vec<String> {
    HEXA_COMMANDS.iter().map(|c| c.to_string()).collect()
}

/// A whitespace-separated word of the request: where it sits in the original
/// text, and its lowercase form with surrounding punctuation dropped.
struct Word<'a> {
    start: usize,
    raw: &'a str,
    key: String,
}

fn words(text: &str) -> Vec<Word<'_>> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, c) in text
        .char_indices()
        .chain(std::iter::once((text.len(), ' ')))
    {
        match (c.is_whitespace(), start) {
            (false, None) => start = Some(i),
            (true, Some(s)) => {
                let raw = &text[s..i];
                let key = raw
                    .trim_matches(|c: char| !c.is_alphanumeric() && c != '-')
                    .to_lowercase();
                out.push(Word { start: s, raw, key });
                start = None;
            }
            _ => {}
        }
    }
    out
}

fn hexa(command: impl Into<String>, destructive: bool, description: impl Into<String>) -> Routed {
    Routed::Hexa(Route {
        command: command.into(),
        destructive,
        description: description.into(),
    })
}

fn shell(command: &str, description: &str) -> Routed {
    Routed::Shell(Route {
        command: command.into(),
        destructive: false,
        description: description.into(),
    })
}

/// A word that names a path: it has a separator or an extension, so "it" or
/// "everything" is never taken for one.
fn path_like(raw: &str) -> Option<&str> {
    let p = raw.trim_end_matches([',', ';', ':', '!', '?']);
    (p.contains('/') || p.contains('.')).then_some(p)
}

/// A rule's score from its cues: the strongest cue that matched, and 10 more
/// for each other cue of the same rule that matched, at most 100. `None` when
/// no cue matched.
fn cue_score(cues: &[(bool, u32)]) -> Option<u32> {
    let hit: Vec<u32> = cues.iter().filter(|(m, _)| *m).map(|(_, s)| *s).collect();
    let top = *hit.iter().max()?;
    Some((top + 10 * (hit.len() as u32 - 1)).min(STRONG))
}

/// The routes matched so far, in table order.
struct Ranking(Vec<ScoredRoute>);

impl Ranking {
    /// Adds what a rule matched. A rule that matches but builds no route
    /// (hardening with no path) ends the ranking empty when it comes first,
    /// because `route` says no route there; after a match it is skipped.
    /// Each later match is held to the first one's score, so the top of a
    /// ranking is always the table's first match. Returns `false` to stop.
    fn add(&mut self, routed: Routed, score: Option<u32>) -> bool {
        let Some(score) = score else { return true };
        match routed {
            Routed::None => !self.0.is_empty(),
            routed => {
                let score = self.0.first().map_or(score, |f| f.score.min(score));
                self.0.push(ScoredRoute { routed, score });
                true
            }
        }
    }

    fn done(mut self) -> Vec<ScoredRoute> {
        // Stable: equal scores keep table order.
        self.0.sort_by_key(|s| std::cmp::Reverse(s.score));
        self.0
    }
}

/// Every route `text` matches, highest score first (ADR-2611291409 §1). The
/// rules are `route`'s table, in its order; each scores how strongly the
/// request named it: [`STRONG`] for the verb's own name, [`CLEAR`] for a
/// phrase, [`WEAK`] for one common word, [`FAINT`] for a hint.
pub fn rank(text: &str) -> Vec<ScoredRoute> {
    let ws = words(text);
    let has = |k: &str| ws.iter().any(|w| w.key == k);
    let starts = |k: &str| ws.iter().any(|w| w.key.starts_with(k));
    let pos = |k: &str| ws.iter().position(|w| w.key == k);
    let mut r = Ranking(Vec::new());
    macro_rules! add {
        ($routed:expr, $score:expr) => {
            if let Some(s) = $score {
                if !r.add($routed, Some(s)) {
                    return Vec::new();
                }
            }
        };
    }

    // Hardening a path. The path comes from the request or there is no route.
    let verb = ws.iter().position(|w| w.key == "harden" || w.key == "bug-hunt");
    let phrase = ws
        .windows(2)
        .position(|p| {
            (p[0].key == "bug" && p[1].key == "hunt")
                || (p[0].key == "hunt" && p[1].key.starts_with("bug"))
        })
        .map(|i| i + 1);
    if let Some(i) = verb.or(phrase) {
        let routed = match ws[i + 1..].iter().find_map(|w| path_like(w.raw)) {
            Some(p) => hexa(
                format!("harden {p}"),
                true,
                format!("Hunt for bugs in {p}, verify each finding, fix each under the gate"),
            ),
            None => Routed::None,
        };
        add!(routed, cue_score(&[(verb.is_some(), STRONG), (phrase.is_some(), CLEAR)]));
    }

    // Who uses a path, and whether deleting it is safe: the excision oracle.
    // The path comes from the request or there is no route.
    let s = cue_score(&[
        (has("who") && (starts("use") || has("calls") || has("imports")), CLEAR),
        (has("depends") || has("depend"), CLEAR),
        (has("consumers"), STRONG),
        (has("safe") && (has("delete") || has("remove")), CLEAR),
    ]);
    if s.is_some() {
        let routed = match ws.iter().find_map(|w| path_like(w.raw)) {
            Some(p) => hexa(
                format!("graph consumers {p}"),
                false,
                format!("List what uses {p}, from the saved code graph (`hexa graph build` refreshes it)"),
            ),
            None => Routed::None,
        };
        add!(routed, s);
    }

    // Design (ADR-2610281011 §7). Brainstorming an idea writes files, so it
    // is confirmed; the idea is the rest of the request.
    if let Some(i) = pos("brainstorm") {
        let mut j = i + 1;
        while ws.get(j).is_some_and(|w| matches!(w.key.as_str(), "about" | "on" | "for")) {
            j += 1;
        }
        let idea = ws
            .get(j)
            .map(|w| text[w.start..].trim().trim_end_matches(['.', '?', '!']).replace('"', "'"))
            .unwrap_or_default();
        let routed = if idea.is_empty() {
            Routed::None
        } else {
            hexa(
                format!("design brainstorm \"{idea}\""),
                true,
                format!("Brainstorm \"{idea}\" into a concepts brief, then have the critic goldfish review it"),
            )
        };
        add!(routed, Some(STRONG));
    }
    // Reviewing a design needs the draft's path; without one there is no route.
    if has("review") && starts("design") {
        let routed = match ws.iter().find_map(|w| path_like(w.raw)) {
            Some(p) => hexa(
                format!("design review {p}"),
                false,
                format!("Review {p} with the goldfish reviewers, stage by stage"),
            ),
            None => Routed::None,
        };
        add!(routed, Some(CLEAR));
    }
    // Whether the docs still describe the code.
    add!(
        hexa("drift", false, "Report where the docs and the code disagree"),
        cue_score(&[
            (has("drift"), STRONG),
            (
                (has("docs") || has("documentation") || has("doc"))
                    && (starts("match") || starts("agree") || starts("disagree") || starts("describ"))
                    && has("code"),
                CLEAR,
            ),
        ])
    );

    // Searching memory: the query is the rest of the request.
    let after = match (pos("search"), pos("memory")) {
        (Some(s), Some(m)) if m == s + 1 || s == m + 1 => Some(s.max(m) + 1),
        _ => pos("recall").map(|r| r + 1),
    };
    if let Some(mut i) = after {
        while ws
            .get(i)
            .is_some_and(|w| matches!(w.key.as_str(), "for" | "about" | "on"))
        {
            i += 1;
        }
        let routed = match ws.get(i) {
            Some(w) => {
                let q = text[w.start..].trim();
                hexa(
                    format!("memory search {q}"),
                    false,
                    format!("Search what was learned for \"{q}\""),
                )
            }
            None => Routed::None,
        };
        add!(routed, Some(CLEAR));
    }

    if starts("worktree") {
        let clean = has("clean") || has("cleanup") || has("remove") || has("delete") || has("prune");
        let routed = if clean {
            hexa(
                "dev worktree cleanup",
                true,
                "Remove worktrees whose branches are merged into main",
            )
        } else {
            hexa("dev worktree list", false, "List every active worktree")
        };
        add!(routed, cue_score(&[(true, STRONG), (clean, CLEAR)]));
    }

    // Git state is git's, not hexa's. `git status` is what a bare "git"
    // names, so it is a match only when no other git route is.
    let log = cue_score(&[
        (starts("commit"), WEAK),
        (has("git") && (has("log") || has("history")), CLEAR),
    ]);
    add!(shell("git log --oneline -20", "Show the last 20 commits"), log);
    let diff = cue_score(&[
        (has("diff"), WEAK),
        (has("git") && (has("changed") || has("changes")), CLEAR),
    ]);
    add!(shell("git diff --stat", "Show what changed and is not committed"), diff);
    if log.is_none() && diff.is_none() {
        add!(shell("git status", "Show git status"), cue_score(&[(has("git"), WEAK)]));
    }

    add!(
        hexa("self-update --check", false, "Check whether a newer hexa release exists"),
        cue_score(&[
            (has("self-update"), STRONG),
            ((has("update") || has("upgrade")) && has("hexa"), CLEAR),
            (has("up") && has("to") && has("date") && has("hexa"), CLEAR),
        ])
    );
    add!(
        hexa("doctor", false, "Check the install, the config and this project"),
        cue_score(&[
            (has("doctor"), STRONG),
            (has("install") || has("installation") || has("setup"), FAINT),
        ])
    );
    add!(
        hexa("adr gates", false, "Run every ADR's gate"),
        cue_score(&[
            (
                starts("gate")
                    && (starts("decision") || has("adr") || has("adrs") || has("every") || has("all")),
                CLEAR,
            ),
            (has("adr") && starts("gate"), CLEAR),
        ])
    );
    add!(
        hexa("analyze .", false, "Grade the architecture of this project"),
        cue_score(&[
            (has("analyze") || has("analyse"), STRONG),
            (starts("architect"), WEAK),
            (starts("boundar"), WEAK),
            (has("grade"), WEAK),
        ])
    );
    add!(
        hexa("loop", false, "Show where the work stands, in this session and every other"),
        cue_score(&[
            (has("loop"), STRONG),
            (has("work") && has("stand"), CLEAR),
            (has("progress"), WEAK),
        ])
    );
    add!(
        hexa("go", false, "Show the next step, read from the loop (the Next: line of hexa status)"),
        cue_score(&[(has("next"), WEAK), (ws.len() == 1 && has("go"), STRONG)])
    );

    add!(
        hexa("config inference test --all", false, "Test every registered inference provider"),
        cue_score(&[(starts("calibrat"), STRONG), (starts("test") && has("inference"), CLEAR)])
    );
    add!(
        hexa("config inference list", false, "List inference providers"),
        cue_score(&[((has("list") || has("show")) && (starts("provider") || has("inference")), CLEAR)])
    );
    add!(
        hexa(
            "plan reconcile --all --update",
            true,
            "Reconcile every workplan's steps with the code, and write the result",
        ),
        cue_score(&[(has("reconcile"), STRONG)])
    );
    add!(
        hexa("plan list", false, "List the workplans"),
        cue_score(&[((has("list") || has("show")) && (starts("plan") || starts("workplan")), CLEAR)])
    );
    add!(
        hexa("docs check", false, "Check the docs for freshness and terminology"),
        cue_score(&[(has("docs") || has("documentation"), WEAK)])
    );
    add!(
        hexa(
            "status",
            false,
            "Show where the work stands: the loop, what is in flight here, and the next step",
        ),
        cue_score(&[
            (ws.len() == 1 && has("status"), STRONG),
            (has("project") && has("status"), CLEAR),
            (has("where") && has("am") && has("i"), CLEAR),
        ])
    );

    add!(
        shell("cargo build -p hexa-cli --release", "Build hexa in release mode"),
        cue_score(&[(has("rebuild"), WEAK), (has("build") && has("release"), CLEAR)])
    );
    add!(
        shell("cargo audit", "Scan dependencies for known vulnerabilities"),
        cue_score(&[(starts("vulnerab"), WEAK), (has("security"), WEAK), (has("dependabot"), CLEAR)])
    );
    add!(
        shell("cargo test --workspace", "Run every test in the workspace"),
        cue_score(&[(has("tests"), WEAK), (has("run") && has("test"), CLEAR)])
    );
    add!(
        shell("ls -la", "List files in this directory"),
        cue_score(&[(has("list") && (starts("file") || has("directory") || has("dir")), CLEAR)])
    );

    r.done()
}

/// The route for `text`, or `Routed::None`: the top of [`rank`].
pub fn route(text: &str) -> Routed {
    rank(text).into_iter().next().map_or(Routed::None, |s| s.routed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commands(text: &str) -> Vec<(String, u32)> {
        rank(text)
            .into_iter()
            .map(|s| match s.routed {
                Routed::Hexa(r) | Routed::Shell(r) => (r.command, s.score),
                Routed::None => unreachable!("no Routed::None in a ranking"),
            })
            .collect()
    }

    #[test]
    fn rank_scores_each_rule_by_its_strongest_cue() {
        assert_eq!(commands("doctor"), vec![("doctor".into(), STRONG)]);
        assert_eq!(commands("help me with my setup"), vec![("doctor".into(), FAINT)]);
        // Two analyze cues: the stronger, and 10 for the other.
        assert_eq!(commands("grade the architecture"), vec![("analyze .".into(), WEAK + 10)]);
        assert!(rank("make me a sandwich").is_empty());
    }

    #[test]
    fn rank_top_is_always_the_route() {
        for t in [
            "check the git history and grade the architecture",
            "list the plans and providers",
            "show the docs and the tests",
            "harden src/parser.rs",
            "what next",
        ] {
            let top = rank(t).into_iter().next().map(|s| s.routed);
            assert_eq!(top.unwrap_or(Routed::None), route(t), "{t:?}");
        }
    }

    #[test]
    fn rank_a_rule_with_no_route_first_means_no_route() {
        // Hardening with no path: no route, and nothing ranked after it.
        assert!(rank("harden the docs").is_empty());
        assert_eq!(route("harden the docs"), Routed::None);
    }

    #[test]
    fn ask_band_close_and_weak_calls_are_unsure() {
        let b = Band::default();
        for t in [
            "list the plans and providers",
            "help me with my setup",
            "check the git history and grade the architecture",
            "show the docs and the tests",
        ] {
            assert!(unsure(&rank(t), &b), "{t:?}: {:?}", commands(t));
        }
    }

    #[test]
    fn ask_band_sure_calls_are_not_unsure() {
        let b = Band::default();
        for t in ["grade the architecture", "check for drift", "update hexa", "what next", "status"] {
            assert!(!unsure(&rank(t), &b), "{t:?}: {:?}", commands(t));
        }
        assert!(!unsure(&[], &b), "no candidate is no route, not unsure");
    }

    #[test]
    fn ask_band_thresholds_come_from_the_config() {
        let cfg = serde_json::json!({"hey": {"min_score": 30, "min_margin": 5}});
        assert_eq!(band_in(&cfg), Band { min_score: 30, min_margin: 5 });
        assert_eq!(band_in(&serde_json::json!({})), Band::default());
        assert!(!unsure(&rank("help me with my setup"), &band_in(&cfg)));
    }
}
