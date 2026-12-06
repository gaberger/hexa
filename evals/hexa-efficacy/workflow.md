Work through hexa's own workflow for this task, all of it, not only the gate:

1. Load the `/hexa-workflow` skill and work as `.claude/agents/hexa-lead.md` and `.claude/agents/hexa-builder.md` describe.
2. Run `hexa status`, then `hexa graph build`.
3. Before you edit a file, run `hexa graph context <path>` on it. Before you delete or move one, run `hexa graph consumers <path>`.
4. Record the gate before your first edit: `hexa loop gate '<command>'`.
5. Commit through `hexa do gate`, never `git commit`.

The task:
