//! ADR-2611291404: the do-loop hands a failed attempt forward, and picks
//! among parallel samples. The scenarios the domain decides on its own (§2,
//! §5), through the ports `hexa-core/src/ports/handoff.rs` and
//! `hexa-core/src/ports/consensus.rs`. Written from the accepted spec
//! `docs/specs/ADR-2611291404.json` before the code.

use hexa_core::ports::consensus::{pick_consensus, similarity, CandidatePatch};
use hexa_core::ports::handoff::{handoff_from, Attempt, HandoffCaps, Signal};

/// A patch that adds `lines` to src/b.rs, numbered `sample`.
fn patch(sample: u32, lines: &[&str]) -> CandidatePatch {
    let mut diff = String::from("--- a/src/b.rs\n+++ b/src/b.rs\n");
    diff.push_str(&format!("@@ -1,1 +1,{} @@\n fn b() {{}}\n", lines.len() + 1));
    for l in lines {
        diff.push('+');
        diff.push_str(l);
        diff.push('\n');
    }
    CandidatePatch { sample, diff }
}

/// S05: each part of a handoff is capped, and the record says what was cut.
#[test]
fn s05_each_part_of_a_handoff_is_capped() {
    let output = format!("{}\ntest b ... FAILED\n", "x".repeat(100 * 1024));
    let diff = format!("--- a/src/b.rs\n+++ b/src/b.rs\n{}", "+line\n".repeat(50 * 1024 / 6));
    assert!(output.len() >= 100 * 1024 && diff.len() >= 49 * 1024);
    let attempt = Attempt {
        evidence: "cargo test".into(),
        output,
        diff,
        read: vec!["src/a.rs".into()],
        touched: vec!["src/b.rs".into()],
        signal: Some(Signal::SameFailure),
        steps: 7,
    };
    let caps = HandoffCaps::default();
    assert_eq!((caps.output_bytes, caps.diff_bytes, caps.paths), (4096, 8192, 50), "the defaults of §2");
    let h = handoff_from(&attempt, &caps);
    assert!(h.output_tail.len() <= 4096, "output tail is {} bytes", h.output_tail.len());
    assert!(h.diff.len() <= 8192, "diff is {} bytes", h.diff.len());
    assert!(h.output_cut, "the record says the output was cut");
    assert!(h.diff_cut, "the record says the diff was cut");
    assert!(h.output_tail.contains("test b ... FAILED"), "the tail keeps the end of the output");
    assert!(h.diff.starts_with("--- a/src/b.rs"), "the diff keeps its start");
    assert_eq!(h.evidence, "cargo test");
    assert_eq!(h.signal, Some(Signal::SameFailure));
    assert_eq!(h.steps, 7);
    assert_eq!(h.read, vec!["src/a.rs".to_string()]);
    assert_eq!(h.touched, vec!["src/b.rs".to_string()]);
    let block = h.render();
    assert!(block.contains("cut"), "the rendered record says each part was cut:\n{block}");

    // A path list is capped too.
    let many = Attempt { read: (0..80).map(|i| format!("src/f{i}.rs")).collect(), ..attempt.clone() };
    let h = handoff_from(&many, &caps);
    assert!(h.read.len() + h.touched.len() <= 50, "{} paths", h.read.len() + h.touched.len());
    assert!(h.paths_cut);

    // Nothing is cut that fits.
    let small = Attempt { output: "test b ... FAILED\n".into(), diff: "+x\n".into(), ..attempt };
    let h = handoff_from(&small, &caps);
    assert!(!h.output_cut && !h.diff_cut && !h.paths_cut, "{h:?}");
    assert_eq!(h.output_tail, "test b ... FAILED\n");
}

/// S11: the patch the others agree with most is picked; ties go to the
/// smaller diff, then the lower sample number.
#[test]
fn s11_the_patch_the_others_agree_with_most_is_picked() {
    // 1 and 3 change the same lines, 2 changes others.
    let same = [patch(1, &["let x = 1;", "let y = 2;"]), patch(2, &["let z = 3;"]), patch(3, &["let x = 1;", "let y = 2;"])];
    assert!((similarity(&same[0], &same[2]) - 1.0).abs() < 1e-9);
    assert!(similarity(&same[0], &same[1]).abs() < 1e-9);
    let i = pick_consensus(&same).expect("a pick among three passing patches");
    assert_eq!(same[i].sample, 1, "1 and 3 tie and are the same size: the lower sample number wins");

    // 3 changes a subset of 1's lines: 1 and 3 still tie on agreement, and 3 is smaller.
    let subset = [patch(1, &["let x = 1;", "let y = 2;"]), patch(2, &["let z = 3;"]), patch(3, &["let x = 1;"])];
    assert!((similarity(&subset[0], &subset[2]) - 0.5).abs() < 1e-9, "Jaccard of {{x,y}} and {{x}}");
    let i = pick_consensus(&subset).expect("a pick");
    assert_eq!(subset[i].sample, 3, "the smaller diff wins a tie");
    assert_ne!(subset[i].sample, 2, "the patch no one agrees with is never picked");
}

/// S12: one passing sample is picked alone; no passing sample, no pick.
#[test]
fn s12_one_passing_sample_is_picked_alone_and_none_picks_nothing() {
    let one = [patch(4, &["let x = 1;"])];
    assert_eq!(pick_consensus(&one), Some(0));
    assert_eq!(pick_consensus(&[]), None, "no passing patch: no pick is made");
}

/// S13: whitespace-only differences do not make patches disagree.
#[test]
fn s13_whitespace_only_differences_do_not_make_patches_disagree() {
    let a = patch(1, &["    let x = 1;", "let y =  2;"]);
    let b = patch(2, &["let x = 1;   ", "\tlet y = 2;"]);
    let c = patch(3, &["let other = 9;"]);
    assert!((similarity(&a, &b) - 1.0).abs() < 1e-9, "trailing spaces and indentation are not a difference");
    let all = [a, b, c];
    let i = pick_consensus(&all).expect("a pick");
    assert!(all[i].sample == 1 || all[i].sample == 2, "one of the two that agree is picked, not {}", all[i].sample);
}
