/** A checklist step. `closeout`: land or close, which `hexa loop stage done` itself carries out. */
/** A loop step. `waiting`: on something outside the session (`hexa loop task wait N --on`), named in `waitingOn`. */
export type Step = { n: number; title: string; status: 'done' | 'doing' | 'waiting' | 'todo' | string; closeout?: string; waitingOn?: string }

export type Loop = {
  session: string
  adr: string
  stage: string
  gate: string
  age: string
  alive: boolean
  thisSession: boolean
  worktree: string
  checklist: Step[]
}

/** A hexa process. `supervisor`: started by `hexa supervise serve`, so it works in the supervisor's own worktree, not this checkout. */
export type Proc = { pid: number; secs: number; args: string; supervisor?: boolean }

export type Run = { verb: string; target: string; ageSecs: number | null }

export type Task = {
  id: string
  name: string
  status: string
  owner: string
  leases: string[]
  worktree: string
}

export type Subagent = { id: string; type: string; ageSecs: number | null; inWorktree: boolean }

export type Worktree = {
  path: string
  branch: string
  head: string
  ahead: number | null
  behind: number | null
  dirty: number | null
  isMain: boolean
  /** The class `hexa dev worktree cleanup --json` gives it (ADR-2612031730 §5); absent when cleanup gave nothing. */
  class?: WorktreeClass | null
  /** Why cleanup classes it so. */
  why?: string
}

export type WorktreeClass = 'Remove' | 'Prune' | 'Ask' | 'Keep'

/** One entry of `hexa dev worktree cleanup --json`. */
export type CleanupEntry = { path: string; branch: string | null; class: WorktreeClass; why: string }

/** A worktree cleanup removed (or pruned), shown as removed for a while, never as present. */
export type RemovedWorktree = CleanupEntry & { at: number }

export type Board = {
  percent: number
  /** How many ADRs the board lists. */
  adrs: number
  built: number
  units: number
  drift: number
  byState: Record<string, number>
  building: { id: string; done: number; total: number }[]
  builtIds: string[]
  /** Each ADR's title, by id. */
  titles?: Record<string, string>
  /** ADRs whose state and evidence disagree, each with what that means. */
  drifted?: { id: string; why: string }[]
}

export type Git = {
  branch: string
  head: string
  upstream: string
  ahead: number
  behind: number
  dirty: number
}

/** Something that waits on a person: an ADR or a spec to accept, or an edit to a sealed test to record. */
export type Pending = { kind: 'adr' | 'spec' | 'amend'; id: string; title: string; scenarios: number | null; file?: string; /** A spec that changed since it was accepted: accepting it again. */ again?: boolean }

export type Feature = {
  adr: string
  feature: string
  state: string
  done: number
  total: number
  released: string | null
}

export type FinishItem = { kind: string; what: string; fix: string }

export type Snapshot = {
  at: number
  project: string
  person: string
  error: string | null
  git: Git | null
  procs: Proc[]
  runs: Run[]
  tasks: Task[]
  subagents: Subagent[]
  loop: Loop | null
  loopIsPrevious: boolean
  otherLoops: Loop[]
  worktrees: Worktree[]
  /** Whether `hexa dev worktree cleanup --json` answered: without it no worktree has a class. */
  cleanupKnown?: boolean
  /** Worktrees cleanup removed lately (ADR-2612031730 §5). */
  removed?: RemovedWorktree[]
  board: Board | null
  /** hexa status's next step; `kind` such as `record-gate` says what sort of step it is. */
  next: { text: string; command: string; kind?: string } | null
  pending: Pending[]
  features: Feature[]
  finish: FinishItem[]
  /** The main checkout's uncommitted state, read against hexa's commit rules. */
  tree: TreeReport | null
  /** How far the loop's ADR has come through the pipeline, read from its files. */
  work: WorkState | null
  /** GitHub's checks on the commit last pushed (null: gh gave nothing). */
  ci?: Ci | null
  /** hexa's supervisor: whether it runs, and its last pass (null: status gave nothing). */
  supervisor?: Supervisor | null
  /** The hexa binary the pane runs: version and the commit it was built from. */
  hexa?: HexaVersion | null
  /** Questions an agent put to the person (`hexa ask list --json`), oldest first. */
  asks?: Ask[]
  /** The release target (`hexa release status --json`, ADR-2612031602); null when none is open. */
  release?: Release | null
  /** With no release open: how many unbuilt ADRs are in no release (null: release status gave nothing). */
  unscheduled?: number | null
  /** With no release open: the version to start and the ADRs it could hold (ADR-2612041155 §2). */
  startable?: { latestTag: string | null; nextVersion: string; adrs: { adr: string; title: string }[] } | null
}

/** One ADR in a release, open or not. */
export interface ReleaseItem {
  adr: string
  title: string
  /** What is missing (open items only). */
  missing: string[]
  /** The command that closes the first missing thing ('' when done). */
  command: string
  /** The release it was deferred to (deferred items only). */
  to?: string | null
  /** Its counts, from release status (open items, ADR-2612041155 §8). */
  progress?: { scenarios: number; tested: number; builtDone: number; builtTotal: number }
}

/** Where the open release stands. */
export interface Release {
  version: string
  latestTag: string | null
  nextVersion: string
  done: ReleaseItem[]
  open: ReleaseItem[]
  deferred: ReleaseItem[]
  /** Later named releases. */
  later: string[]
  /** Accepted, unbuilt ADRs no release holds. */
  unscheduled: { adr: string; title: string }[]
  unscheduledPlans: string[]
}

/** The Release section's own controls: which ADR is being deferred, whether the unscheduled list is open. */
export interface ReleaseUi {
  deferring: string | null
  choosing: boolean
}

/** One answer to an ask: its label, and the command that carries it out ('' runs nothing). */
export interface AskOption {
  label: string
  command: string
}

/** A question an agent put to the person, shown with a button per answer. */
export interface Ask {
  id: string
  question: string
  options: AskOption[]
  /** The ADR the ask is about, when it names one: it sits in that ADR's lane (ADR-2612041155 §3). */
  adr?: string
}

/** An ask the person answered from the pane: it stays in its lane for ten minutes (ADR-2612041155 §6). */
export type Answered = { id: string; adr: string | null; question: string; choice: string; at: number }

/** What a press of one row's button did, shown on that row (ADR-2612041155 §5).
 *  `refused` stays while the state it was refused in (`fingerprint`) holds. */
export type RowOutcome = { cmd: string; state: 'running' | 'ok' | 'refused'; text: string; fingerprint: string; at: number }

export type HexaVersion = { version: string; commit: string | null; dirty: boolean }

export type Supervisor = {
  running: boolean
  pid: string | null
  pass: number
  at: string | null
  trigger: string | null
  spent: number | null
  acted: number
  errors: string[]
  budgetAlert: boolean
  forYou: { adr: string; why: string; next: string }[]
  waiting: number
  /** What the last pass's worktree cleanup removed, with its class and why. */
  removed?: CleanupEntry[]
}

export type CiRun = { name: string; status: string; conclusion: string; url: string; failed: string[]; running: string[] }
export type Ci = { sha: string; state: 'passing' | 'failing' | 'running' | 'none'; runs: CiRun[] }

/** The loop's ADR as its files record it. */
export type WorkState = {
  adr: string
  title: string
  /** The ADR's **Status:** line, lower case: proposed, accepted, completed… */
  status: string
  /** none: no spec file; draft: not accepted; accepted: no sealed tests; sealed: red recorded. */
  spec: 'none' | 'draft' | 'accepted' | 'sealed'
  scenarios: number
  sealed: string[]
  /** Scenarios with no test bound yet; a sealed spec can still have some. */
  pending?: number
}

/** One step of the pipeline, and whose it is. */
export type GuideStep = { label: string; state: 'done' | 'now' | 'todo'; who: 'you' | 'agent' | 'hexa' }

/** What the guide offers for the step at hand. */
export type GuideAction =
  | { kind: 'run'; label: string; argv: string[] }
  | { kind: 'open'; label: string; doc: 'adr' | 'spec'; id: string }
  | { kind: 'tab'; label: string; tab: Tab }
  | { kind: 'copy'; label: string; cmd: string }
  /** Work Claude does from a request in words: no single command does it.
   *  `cmd`: the command it stands for, shown as text, when that command holds a
   *  placeholder and so is never offered to run or copy (ADR-2612040806 §3). */
  | { kind: 'ask'; label: string; text: string; cmd?: string }

/** Where the work stands and the one thing to do now, in plain words. */
/** One thing hexa says is open, with whose it is and what deals with it. */
/** `optional`: nothing waits on it, such as a push (the person's call, whenever they choose). */
export type Blocker = { text: string; who: 'you' | 'agent' | 'other' | 'hexa'; why: string; action: GuideAction | null; optional?: boolean; /** Other ways to deal with it, shown as buttons under it. */ more?: GuideAction[] }

export type Guide = {
  title: string
  steps: GuideStep[]
  /** What stands between the step at hand and done, when hexa refused it. */
  blockers: Blocker[]
  now: { text: string; why: string; who: 'you' | 'agent' | 'hexa'; action: GuideAction | null }
}

/** One thing the working tree says, with the command that deals with it. */
export type TreeFinding = {
  tone: 'ok' | 'info' | 'warn' | 'error'
  text: string
  detail: string[]
  /** Commands to copy, each with what it does. */
  fixes: { cmd: string; does: string }[]
}

export type TreeReport = {
  staged: string[]
  unstaged: string[]
  untracked: number
  findings: TreeFinding[]
}

/** The tabs, in their order and keyboard keys 1-4 (ADR-2612041155 §7). `overview` is labelled Road. */
export type Tab = 'overview' | 'work' | 'run' | 'inbox'

export type FeatureFilter = 'open' | 'all' | 'proposed' | 'accepted' | 'completed'

/** An ADR or spec opened for reading, and for accepting when it waits on a person. */
export type Detail = {
  kind: 'adr' | 'spec' | 'amend'
  /** For an amend: the sealed file, and its sha256 as hexa showed it. */
  file?: string
  sha?: string
  id: string
  title: string
  body: string
  canAccept: boolean
  rationale: string
  /** Where the accept box is: taking a reason, or recording (one press: no Confirm, ADR-2612041155 §5). */
  step: 'reason' | 'running'
  /** What the box says back: a missing reason, or why hexa refused. */
  message: string | null
  /** The body is Markdown (an ADR, or a spec built from its record), not plain text. */
  markdown?: boolean
  /** The record file has changes no commit holds: hexa accepts only a committed one. */
  uncommitted?: boolean
  /** Said once the document no longer waits, such as when it was accepted meanwhile. */
  settled?: string | null
  /** The worktree the document was read from, when it is not this checkout: accepted and committed there. */
  root?: string
}

export type View = {
  tab: Tab
  showDone: boolean
  showPaths: boolean
  featureFilter: FeatureFilter
  featurePage: number
  detail: Detail | null
  inboxSeenAt: number
  /** The verb picked in the Run tab; the field holds its arguments. */
  cmdVerb: string
  /** A command waiting for the person to confirm before it runs. */
  confirm: Confirm | null
  /** The Supervisor section lists every item that needs the person, not the first six. */
  svAll?: boolean
  /** Asks whose whole question is shown, by ask id; a card shows one line of it otherwise. */
  details?: Record<string, boolean>
  /** Lanes the person folded (true) or unfolded (false) on Road; absent, the default holds. */
  folds?: Record<string, boolean>
}

/** One verb hexa has, from `hexa --help` and `hexa describe`. */
export type Verb = { verb: string; does: string; usage: string; writes: boolean | null; dryRun: boolean }

/** How much running a command changes. */
export type Risk = { level: 'read' | 'local' | 'git' | 'outward' | 'blocked'; why: string; confirm: boolean }

export type Confirm = { argv: string[]; risk: Risk; dryRun: boolean; /** Confirmed, it goes to Claude in the chat, not to the Run tab. */ inClaude?: boolean; /** The row whose button asked: the Confirm sits there, not on the Run tab. */ at?: string }

export type RunRecord = { cmd: string; code: number | null; at: number; secs: number }

export type Runner = {
  cmd: string
  lines: string[]
  running: boolean
  code: number | null
  startedAt: number
  endedAt: number | null
  history: RunRecord[]
  /** Commands hexa refused, with the state they were refused in. */
  refusals: Refusal[]
  /** The row whose button started the run, if one did: its result shows there. */
  row?: string
}

/** hexa's refusal of a command, and the state of the work when it said so. */
export type Refusal = { cmd: string; fingerprint: string; why: string; at: number }

export type Note = {
  id: string
  at: number
  kind: 'approval' | 'done' | 'info' | 'warn'
  text: string
  /** Something that happened (a commit, an accept, an answer, a finished run): the activity strip shows it. */
  outcome?: boolean
}

declare module 'claude-code' {
  interface PluginState {
    'hexa-panel': {
      snapshot: Shaped<Snapshot | null>
      view: Shaped<View>
      inbox: Shaped<Note[]>
      runner: Shaped<Runner>
      catalog: Shaped<Verb[]>
      releaseUi: Shaped<ReleaseUi>
      outcomes: Shaped<Record<string, RowOutcome>>
      answers: Shaped<Answered[]>
    }
  }
}
