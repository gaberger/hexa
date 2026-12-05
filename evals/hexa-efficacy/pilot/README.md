# Efficacy pilot: the same two tasks with hexa and without it

Two scenarios in the ADR-2611160910 format, each in two arms, for
ADR-2611300030 and the report `docs/analysis/2611300100-hexa-efficacy-report.md`.

- `search`: add `Browse::search` (case-insensitive, on the tidied title, in
  catalogue order). Five hidden tests, written from the prompt.
- `file-store`: load titles from a text file, skipping blank lines, returning
  the I/O error. Needs a new driven adapter, so the architecture can slip. Six
  hidden tests.

`hexa/` runs as every usage scenario does (`hexa init`, hooks, guidance), and
its prompt opens with `../../workflow.md`, hexa's full workflow: the skill, status,
the code graph, the gate and `do gate`. Each step is scored in `expect_verbs`.
`bare/` gets the task alone.
`bare/` is the same scenario with a `setup` step that removes everything
`hexa init` wrote. Until ADR-2611300030 §1 is built, the hexa binary is still
on the bare arm's PATH; check its transcripts for a `hexa` call before
trusting a bare run.

The outcome adds the hidden tests after the model stops, then writes beside
the repository `efficacy-outcome.txt` (hidden exit code, passed and failed,
visible exit code), `efficacy-analyze.txt` (`hexa analyze`, graded with the
scenario's `.hexa/` config in both arms), the status, the commits and the
diff. Run with `--keep` to read them. The outcome passes only when every
hidden test and the visible suite pass.

Needs hexa with `--repeat` and `compare` (PR #101, not merged yet), and a
machine where `claude` runs with permission prompts off (not root):

    hexa eval run --dir evals/hexa-efficacy/pilot/hexa --model <model id> --repeat 3 --keep
    hexa eval run --dir evals/hexa-efficacy/pilot/bare --model <model id> --repeat 3 --keep
    hexa eval compare .hexa/evals/<bare>.json .hexa/evals/<hexa>.json

12 runs, at most $12 (each capped at $1); about $1–3 on Sonnet at the usage
baselines' cost per run.
