import { atom, read, update } from 'claude-code'
import type { Register } from 'claude-code'

import type {
  Answered,
  Ask,
  AskOption,
  RowOutcome,
  Release,
  ReleaseItem,
  ReleaseUi,
  HexaVersion,
  Supervisor,
  Ci,
  Board,
  Detail,
  Feature,
  FeatureFilter,
  FinishItem,
  Git,
  Loop,
  Note,
  Pending,
  Refusal,
  Risk,
  Blocker,
  Guide,
  GuideAction,
  GuideStep,
  TreeFinding,
  WorkState,
  TreeReport,
  Runner,
  Verb,
  Proc,
  Run,
  Snapshot,
  Subagent,
  Tab,
  Task,
  View,
  Worktree,
  CleanupEntry,
  RemovedWorktree,
  WorktreeClass,
} from '../types'

const PANE = 'hexa'
const TITLE = 'hexa'
const EVERY_MS = 10_000

// Change a tag when that value's fields change: a reload keeps the old value.
const snapshot = atom({ plugin: 'hexa-panel', key: 'snapshot' } as const, null, { shape: 'snapshot-5' })
const VIEW0: View = {
  tab: 'overview',
  showDone: false,
  showPaths: false,
  featureFilter: 'open',
  featurePage: 0,
  detail: null,
  inboxSeenAt: 0,
  cmdVerb: '',
  confirm: null,
}
const view = atom({ plugin: 'hexa-panel', key: 'view' } as const, VIEW0, { shape: 'view-6' })
const inbox = atom({ plugin: 'hexa-panel', key: 'inbox' } as const, [] as Note[], { shape: 'inbox-2' })
/** Each row's last press and what came of it (ADR-2612041155 §5). */
const outcomes = atom({ plugin: 'hexa-panel', key: 'outcomes' } as const, {} as Record<string, RowOutcome>, { shape: 'outcomes-1' })
/** Asks answered from the pane, newest first (ADR-2612041155 §6). */
const answers = atom({ plugin: 'hexa-panel', key: 'answers' } as const, [] as Answered[], { shape: 'answers-1' })

type J = any

// ── parsing: plain functions over command output ────────────────────────────

const str = (v: J): string => (typeof v === 'string' ? v : v == null ? '' : String(v))
const num = (v: J): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null)

function toLoop(l: J): Loop {
  return {
    session: str(l.session),
    adr: str(l.adr) || 'none',
    stage: str(l.stage),
    gate: str(l.gate) || 'none',
    age: str(l.age),
    alive: l.alive === true,
    thisSession: l.this_session === true,
    worktree: str(l.worktree),
    checklist: Array.isArray(l.checklist)
      ? l.checklist.map((s: J) => ({ n: num(s.n) ?? 0, title: str(s.title), status: str(s.status), ...(typeof s.closeout === 'string' ? { closeout: s.closeout } : {}), ...(typeof s.waiting_on === 'string' ? { waitingOn: s.waiting_on } : {}) }))
      : [],
  }
}

export function parseStatus(s: J, session: string) {
  const loops: Loop[] = Array.isArray(s?.loop?.loops) ? s.loop.loops.map(toLoop) : []
  let loop = loops.find(l => l.thisSession || l.session === session) ?? null
  let loopIsPrevious = false
  if (!loop && s?.loop?.previous) {
    loop = toLoop(s.loop.previous)
    loopIsPrevious = true
  }
  const otherLoops = loops.filter(l => l.alive && l.session !== loop?.session)
  const g = s?.git
  const git: Git | null = g?.repo
    ? {
        branch: str(g.branch),
        head: str(g.head),
        upstream: str(g.upstream),
        ahead: num(g.ahead) ?? 0,
        behind: num(g.behind) ?? 0,
        dirty: num(g.dirty) ?? 0,
      }
    : null
  const runs: Run[] = (Array.isArray(s?.runs) ? s.runs : []).map((r: J) => ({
    verb: str(r.verb ?? r.kind ?? r.command),
    target: str(r.target ?? r.adr ?? r.file),
    ageSecs: num(r.age_secs),
  }))
  const tasks: Task[] = (Array.isArray(s?.tasks) ? s.tasks : [])
    .filter((t: J) => ['claimed', 'running'].includes(str(t.status)))
    .map((t: J) => ({
      id: str(t.id),
      name: str(t.name),
      status: str(t.status),
      owner: str(t.owner),
      leases: Array.isArray(t.leases) ? t.leases.map(str) : [],
      worktree: str(t.worktree),
    }))
  const subagents: Subagent[] = (Array.isArray(s?.agents) ? s.agents : []).map((a: J) => ({
    id: str(a.agent_id),
    type: str(a.agent_type),
    ageSecs: num(a.age_secs),
    inWorktree: a.in_worktree === true,
  }))
  const next = s?.next?.text ? { text: str(s.next.text), command: str(s.next.command), ...(typeof s.next.kind === 'string' ? { kind: s.next.kind } : {}) } : null
  return { project: str(s?.project), git, loop, loopIsPrevious, otherLoops, runs, tasks, subagents, next }
}

const cleanTitle = (id: string, t: string) => t.replace(new RegExp(`^${id}:\\s*`), '')

export function parseBoard(b: J): { board: Board | null; proposed: Pending[] } {
  const sum = b?.summary
  if (!sum) return { board: null, proposed: [] }
  const adrs: J[] = Array.isArray(b.adrs) ? b.adrs : []
  return {
    board: {
      percent: num(sum.percent) ?? 0,
      adrs: adrs.length,
      built: num(sum.built) ?? 0,
      units: num(sum.units) ?? 0,
      drift: num(sum.drift) ?? 0,
      byState: typeof sum.by_state === 'object' && sum.by_state ? sum.by_state : {},
      building: adrs
        .filter(a => a.state === 'building')
        .map(a => ({ id: str(a.id), done: num(a.units?.done) ?? 0, total: num(a.units?.total) ?? 0 })),
      builtIds: adrs.filter(a => a.state === 'built').map(a => str(a.id)),
      titles: Object.fromEntries(adrs.filter(a => a && a.id).map(a => [str(a.id), cleanTitle(str(a.id), str(a.title))])),
      drifted: adrs
        .filter(a => Array.isArray(a.drift) && a.drift.length)
        .map(a => ({ id: str(a.id), why: a.drift.map((d: J) => DRIFT[str(d)] ?? str(d)).join('; ') })),
    },
    proposed: adrs
      // Only an ADR this checkout holds can be accepted here: one the board
      // found only on another branch or worktree is accepted there.
      .filter(a => a.state === 'proposed' && a.in_current !== false)
      .map(a => ({ kind: 'adr' as const, id: str(a.id), title: cleanTitle(str(a.id), str(a.title)), scenarios: null })),
  }
}

export function parseFeatures(f: J): Feature[] {
  return (Array.isArray(f?.features) ? f.features : []).map((x: J) => ({
    adr: str(x.adr),
    feature: str(x.feature).replace(/`/g, ''),
    state: str(x.state),
    done: num(x.built?.done) ?? 0,
    total: num(x.built?.total) ?? 0,
    released: x.released == null ? null : str(x.released),
  }))
}

export function parseFinish(f: J): FinishItem[] {
  return (Array.isArray(f?.open) ? f.open : []).map((x: J) => ({ kind: str(x.kind), what: str(x.what), fix: str(x.fix) }))
}

export function parseWorktrees(porcelain: string): Worktree[] {
  return porcelain
    .split(/\n\s*\n/)
    .map(block => {
      const w: Worktree = { path: '', branch: '', head: '', ahead: null, behind: null, dirty: null, isMain: false }
      for (const line of block.split('\n')) {
        if (line.startsWith('worktree ')) w.path = line.slice(9)
        else if (line.startsWith('HEAD ')) w.head = line.slice(5, 12)
        else if (line.startsWith('branch ')) w.branch = line.slice(7).replace('refs/heads/', '')
        else if (line === 'detached') w.branch = '(detached)'
      }
      return w
    })
    .filter(w => w.path)
    .map((w, i) => ({ ...w, isMain: i === 0 }))
}

const CLASSES: readonly WorktreeClass[] = ['Remove', 'Prune', 'Ask', 'Keep']

/** `hexa dev worktree cleanup --json` (ADR-2612031730 §2): each worktree's class and why. Null when it gave no list. */
export function parseCleanup(j: J): CleanupEntry[] | null {
  if (!Array.isArray(j)) return null
  return j
    .filter((e: J) => e && typeof e === 'object' && e.path && CLASSES.includes(e.class))
    .map((e: J) => ({ path: str(e.path), branch: e.branch ? str(e.branch) : null, class: e.class as WorktreeClass, why: str(e.why) }))
}

/** What names a worktree on screen: its branch, else its folder. */
export function worktreeName(w: { path: string; branch: string | null }): string {
  return w.branch && w.branch !== '(detached)' ? w.branch : w.path.slice(w.path.lastIndexOf('/') + 1) || w.path
}

/** How long a worktree cleanup removed is shown as removed, in seconds. */
const REMOVED_SECS = 10 * 60
/** Removals the supervisor reported, by pass and path: each is taken once, then ages out. */
const seenRemovals = new Set<string>()

/**
 * The worktrees cleanup removed lately (ADR-2612031730 §5): those the supervisor's last
 * pass says it removed, and those cleanup had classed Remove or Prune that are now gone
 * from both its list and git's. Kept for ten minutes, and never while one is present again.
 */
export function removedWorktrees(prev: Snapshot | null, snap: Snapshot): RemovedWorktree[] {
  const now = snap.at
  const present = new Set(snap.worktrees.map(w => w.path))
  const out: RemovedWorktree[] = (prev?.removed ?? []).filter(r => now - r.at < REMOVED_SECS && !present.has(r.path))
  const add = (e: CleanupEntry) => {
    if (present.has(e.path) || out.some(r => r.path === e.path)) return
    out.push({ ...e, at: now })
  }
  const pass = snap.supervisor?.pass ?? 0
  for (const e of snap.supervisor?.removed ?? []) {
    const k = `${pass}|${e.path}`
    if (seenRemovals.has(k)) continue
    seenRemovals.add(k)
    add(e)
  }
  if (snap.cleanupKnown)
    for (const w of prev?.worktrees ?? [])
      if ((w.class === 'Remove' || w.class === 'Prune') && !w.isMain)
        add({ path: w.path, branch: w.branch && w.branch !== '(detached)' ? w.branch : null, class: w.class, why: w.why ?? '' })
  return out
}

// Our own polling commands are not "what hexa is doing".
const OWN = new Set(['hexa status --json', 'hexa adr board', 'hexa adr features', 'hexa finish --json'])

/**
 * A hexa process that is not work in flight: a poll (this pane's, or another
 * session's: anything asking for --json, a version, help or the verb list),
 * hexa's own internal verbs (`hexa __…`), its hooks and acceptances, which end
 * in a moment, and the supervisor's service, which the header shows as `sup`.
 */
export function isPoll(shown: string): boolean {
  if (OWN.has(shown)) return true
  if (/^hexa (hook|spec show|spec accept|adr accept|describe)\b/.test(shown)) return true
  if (/^hexa __/.test(shown) || /^hexa supervise serve\b/.test(shown)) return true
  return /(^|\s)(--json|--version|--help|-h|-V)(\s|$)/.test(shown)
}

/** `stat -c %N /proc/<pid>/cwd …` lines ("'/proc/20/cwd' -> '/p/x'") as each process's folder. */
export function parseCwds(out: string): Map<number, string> {
  const m = new Map<number, string>()
  for (const line of out.split('\n')) {
    const x = /\/proc\/(\d+)\/cwd'?\s*->\s*'?(.+?)'?\s*$/.exec(line.trim())
    if (x) m.set(Number(x[1]), x[2]!)
  }
  return m
}

/**
 * The processes working in this project: in its checkout or one of its
 * worktrees. One whose folder is unknown stays, and so does the supervisor's,
 * which works in a worktree of its own.
 */
export function inProject(procs: Proc[], cwds: ReadonlyMap<number, string>, roots: readonly string[]): Proc[] {
  const under = (dir: string) => roots.some(r => r && (dir === r || dir.startsWith(`${r.replace(/\/+$/, '')}/`)))
  return procs.filter(p => p.supervisor || !cwds.has(p.pid) || under(cwds.get(p.pid)!))
}

/** `ps -eo pid=,ppid=,etimes=,args=` (the ppid column optional). A hexa
 *  process under `hexa supervise serve` is marked as the supervisor's. */
export function parsePs(out: string): Proc[] {
  const all = new Map<number, { ppid: number | null; args: string }>()
  const rows: { pid: number; secs: number; args: string }[] = []
  for (const line of out.split('\n')) {
    const m = line.trim().match(/^(\d+)\s+(?:(\d+)\s+)?(\d+)\s+(.*)$/)
    if (!m) continue
    const pid = Number(m[1])
    const args = m[4] ?? ''
    all.set(pid, { ppid: m[2] !== undefined ? Number(m[2]) : null, args })
    rows.push({ pid, secs: Number(m[3]), args })
  }
  const underSupervisor = (pid: number): boolean => {
    let at = all.get(pid)?.ppid ?? null
    for (let hops = 0; at !== null && hops < 32; hops++) {
      const p = all.get(at)
      if (!p) return false
      if (/\bhexa supervise serve\b/.test(['hexa', ...p.args.split(/\s+/).slice(1)].join(' ')) && (p.args.split(/\s+/)[0] ?? '').split('/').pop() === 'hexa') return true
      at = p.ppid
    }
    return false
  }
  const procs: Proc[] = []
  for (const r of rows) {
    const argv0 = r.args.split(/\s+/)[0] ?? ''
    if (argv0.split('/').pop() !== 'hexa') continue
    const shown = ['hexa', ...r.args.split(/\s+/).slice(1)].join(' ')
    // hexa's own hooks run on every tool call and end in a moment: not work in flight.
    if (isPoll(shown)) continue
    procs.push(underSupervisor(r.pid) ? { pid: r.pid, secs: r.secs, args: shown, supervisor: true } : { pid: r.pid, secs: r.secs, args: shown })
  }
  return procs
}

// ── the working tree, read against hexa's commit rules ──────────────────────

/** Paths `git commit` may carry by hand: docs, ADRs, specs, markdown, hexa's own state. */
export function isProse(path: string): boolean {
  return /^docs\//.test(path) || /\.md$/i.test(path) || /^\.hexa\//.test(path) || /^\.claude\//.test(path)
}

/** `git status --porcelain` split into staged paths, unstaged paths and the untracked count. */
export function parsePorcelain(out: string): { staged: string[]; unstaged: string[]; untracked: number } {
  const staged: string[] = []
  const unstaged: string[] = []
  let untracked = 0
  for (const line of out.split('\n')) {
    if (line.length < 4) continue
    const x = line[0]
    const y = line[1]
    const path = line.slice(3).replace(/^.* -> /, '').replace(/^"|"$/g, '')
    if (x === '?' && y === '?') {
      untracked++
      continue
    }
    if (x !== ' ') staged.push(path)
    if (y !== ' ') unstaged.push(path)
  }
  return { staged, unstaged, untracked }
}

/** hexa's own state, rewritten as it works: never the person's uncommitted work. */
export const isHexaState = (path: string) => /^\.hexa\//.test(path)

/** Changed paths in `git status --porcelain` output, hexa's own state left out. */
export function workCount(porcelain: string): number {
  return porcelain
    .split('\n')
    .filter(l => l.length > 3)
    .map(l => l.slice(3).replace(/^.* -> /, '').replace(/^"|"$/g, ''))
    .filter(p => !isHexaState(p)).length
}

/**
 * What CI says about one commit, from `gh run list --commit <sha> --json name,status,conclusion,url`
 * and, for a run that failed, its jobs. `null` when gh gave nothing (not installed, not signed in).
 */
export function parseCi(sha: string, runs: J, jobs: Record<string, J>): Ci | null {
  if (!Array.isArray(runs)) return null
  const items = runs.map((r: J) => {
    const failed = (jobs[str(r.url)]?.jobs ?? [])
      .filter((j: J) => j.conclusion === 'failure')
      .map((j: J) => `${str(j.name)}${(j.steps ?? []).find((x: J) => x.conclusion === 'failure') ? `: ${str((j.steps ?? []).find((x: J) => x.conclusion === 'failure').name)}` : ''}`)
    const running = (jobs[str(r.url)]?.jobs ?? []).filter((j: J) => j.status !== 'completed').map((j: J) => str(j.name))
    return { name: str(r.name), status: str(r.status), conclusion: str(r.conclusion ?? ''), url: str(r.url), failed, running }
  })
  const state: Ci['state'] = !items.length
    ? 'none'
    : items.some(i => i.conclusion === 'failure' || i.failed.length)
      ? 'failing'
      : items.some(i => i.status !== 'completed')
        ? 'running'
        : items.every(i => ['success', 'skipped', 'neutral'].includes(i.conclusion))
          ? 'passing'
          : 'failing'
  return { sha, state, runs: items }
}

/** What `hexa supervise status --json` says: the service, and its last pass. `null` when it gave nothing. */
/** The open asks from `hexa ask list --json`; anything malformed is left out. */
/** The spec or ADR an answer's command accepts, if it is an acceptance: the
 *  panel opens it for the person to confirm, never hands it to Claude. */
export function acceptTarget(command: string): { kind: 'spec' | 'adr' | 'amend'; id: string; file?: string } | null {
  const c = command.trim()
  const am = /^hexa spec amend (ADR-[0-9A-Za-z-]+)\b.*--file\s+(\S+)/.exec(c)
  if (am) return { kind: 'amend', id: am[1]!, file: am[2]! }
  const m = /^hexa (spec|adr) accept (ADR-[0-9A-Za-z-]+)\b/.exec(c)
  return m ? { kind: m[1] as 'spec' | 'adr', id: m[2]! } : null
}

/** Specs `hexa spec list --json` reports as changed since they were accepted: each pending again. */
export function staleSpecs(j: J): Pending[] {
  if (!Array.isArray(j)) return []
  return j
    .filter((x: J) => x && x.acceptance === 'stale' && typeof x.adr === 'string')
    .map((x: J) => ({
      kind: 'spec' as const,
      id: x.adr,
      title: `${str(x.feature)} (changed since ${x.accepted_by ? `${x.accepted_by} accepted it` : 'it was accepted'})`,
      scenarios: typeof x.scenarios === 'number' ? x.scenarios : null,
      again: true,
    }))
}

export function parseAsks(j: J): Ask[] {
  if (!Array.isArray(j)) return []
  return j.flatMap((a: J) => {
    if (!a || typeof a.id !== 'string' || typeof a.question !== 'string' || !Array.isArray(a.options)) return []
    const options: AskOption[] = a.options
      .filter((o: J) => o && typeof o.label === 'string')
      .map((o: J) => ({ label: o.label, command: typeof o.command === 'string' ? o.command : '' }))
    if (!options.length) return []
    return [typeof a.adr === 'string' && a.adr ? { id: a.id, question: a.question, options, adr: a.adr } : { id: a.id, question: a.question, options }]
  })
}

export function parseRelease(j: J): Release | null {
  if (!j || typeof j !== 'object' || typeof j.version !== 'string' || !j.is_open) return null
  const items = (xs: J, open = false): ReleaseItem[] =>
    (Array.isArray(xs) ? xs : []).flatMap((x: J) =>
      x && typeof x.adr === 'string'
        ? [{
            adr: x.adr,
            title: str(x.title),
            missing: open && Array.isArray(x.missing) ? x.missing.map(str) : [],
            command: open ? str(x.command) : '',
            ...(open && x.progress && typeof x.progress === 'object'
              ? { progress: { scenarios: num(x.progress.scenarios) ?? 0, tested: num(x.progress.tested) ?? 0, builtDone: num(x.progress.built_done) ?? 0, builtTotal: num(x.progress.built_total) ?? 0 } }
              : {}),
            ...(x.to !== undefined ? { to: typeof x.to === 'string' ? x.to : null } : {}),
          }]
        : [],
    )
  return {
    version: j.version,
    latestTag: typeof j.latest_tag === 'string' ? j.latest_tag : null,
    nextVersion: str(j.next_version),
    done: items(j.done_items),
    open: items(j.open, true),
    deferred: items(j.deferred_items),
    later: Array.isArray(j.later) ? j.later.map(str) : [],
    unscheduled: (Array.isArray(j.unscheduled_adrs) ? j.unscheduled_adrs : []).filter((x: J) => x && typeof x.adr === 'string').map((x: J) => ({ adr: x.adr, title: str(x.title) })),
    unscheduledPlans: Array.isArray(j.unscheduled_workplans) ? j.unscheduled_workplans.map(str) : [],
  }
}

/** One step of an ADR on its way into a release. */
export type ReleaseStep = { step: string; done: boolean; detail?: string }

/**
 * Every step of an open ADR, from accepted to built, done or not, read from
 * what `hexa release status` says it misses. A step after a missing
 * acceptance or spec cannot be done; built is read apart (from the board).
 * Whatever hexa says that is none of these is kept as a step of its own.
 */
export function releaseSteps(missing: string[]): ReleaseStep[] {
  const has = (re: RegExp) => missing.find(m => re.test(m))
  const notAccepted = has(/^not accepted|^status is/)
  const noSpec = has(/^no spec/)
  const specNot = has(/^spec /)
  const tests = has(/scenarios have no test/)
  const built = has(/^built |^not built/)
  const blocked = !!(notAccepted || noSpec)
  const steps: ReleaseStep[] = [
    { step: 'accepted', done: !notAccepted },
    { step: 'spec', done: !notAccepted && !noSpec },
    { step: 'spec accepted', done: !blocked && !specNot },
    tests
      ? { step: 'tests', done: false, detail: tests.replace(/ scenarios have no test$/, ' have none') }
      : { step: 'tests', done: !blocked },
    built ? { step: 'built', done: false, detail: built.replace(/^built /, '') } : { step: 'built', done: !notAccepted },
  ]
  for (const m of missing) if (![notAccepted, noSpec, specNot, tests, built].includes(m)) steps.push({ step: m, done: false })
  return steps
}

/**
 * One short line for an open ADR in Ships next: the spec steps folded into
 * one, then tests and built as counts. `spec ✓ · tests 5 of 15 · built 0 of 1`.
 * Anything hexa said that is none of the steps is kept, after them.
 */
export function releaseSummary(missing: string[], progress?: ReleaseItem['progress']): string {
  const steps = releaseSteps(missing)
  const at = (name: string) => steps.find(x => x.step === name)!
  const spec = !at('accepted').done ? 'ADR not accepted' : !at('spec').done ? 'no spec' : !at('spec accepted').done ? 'spec waits on you' : 'spec ✓'
  const tests = at('tests').done ? 'tests ✓' : progress && progress.scenarios ? `tests ${progress.tested} of ${progress.scenarios}` : at('tests').detail ? `tests: ${at('tests').detail}` : 'tests'
  const built = at('built').done ? 'built ✓' : progress && progress.builtTotal ? `built ${progress.builtDone} of ${progress.builtTotal}` : at('built').detail ? `built ${at('built').detail}` : 'built'
  const extra = steps.slice(5).map(x => x.step)
  return [spec, tests, built, ...extra].join(' · ')
}

/** With no release open: the next version and the ADRs in no release, to start one with (ADR-2612041155 §2). */
export function parseStartable(j: J): Snapshot['startable'] {
  if (!j || typeof j !== 'object' || j.is_open) return null
  const tag = typeof j.latest_tag === 'string' ? j.latest_tag : null
  const next = typeof j.next_version === 'string' && j.next_version ? j.next_version : tag ? bumpPatch(tag) : ''
  const adrs = (Array.isArray(j.unscheduled_adrs) ? j.unscheduled_adrs : []).filter((x: J) => x && typeof x.adr === 'string').map((x: J) => ({ adr: x.adr, title: str(x.title) }))
  return next ? { latestTag: tag, nextVersion: next, adrs } : null
}

/** `26.12.2` → `26.12.3`. */
function bumpPatch(v: string): string {
  const m = /^(\d+)\.(\d+)\.(\d+)$/.exec(v.replace(/^v/, ''))
  return m ? `${m[1]}.${m[2]}.${Number(m[3]) + 1}` : ''
}

/**
 * The health header (ADR-2612041155 §1): the version, CI, the supervisor,
 * main, what runs and what needs the person, each a glyph and a short value.
 * One line at 60 columns or more; two below.
 */
export function header(s: Snapshot, columns: number): string[] {
  const ci = s.ci
  // At most two failed jobs, each short: the header is one line.
  const failedJobs = [...new Set(ci?.runs.flatMap(r => r.failed.map(f => f.split(':')[0]!.trim())).filter(Boolean) ?? [])]
  const jobs = failedJobs.slice(0, 2).map(j => (j.length > 14 ? `${j.slice(0, 13)}…` : j)).join(',') + (failedJobs.length > 2 ? `,+${failedJobs.length - 2}` : '')
  const sv = s.supervisor
  const ahead = s.git?.ahead ?? 0
  // The main checkout's own changes: hexa's records under .hexa/ are not the person's work.
  const dirty = s.worktrees.find(w => w.isMain)?.dirty ?? s.git?.dirty ?? 0
  const branch = s.git?.branch || 'main'
  const running = s.procs.length + s.subagents.length
  const needs = needCount(s)
  const build = (words: boolean) => {
    const w = (glyph: string, word: string) => (words ? `${glyph} ${word}` : glyph)
    const ciPart = ci === null || ci === undefined
      ? 'CI ?'
      : ci.state === 'none'
        ? 'CI none'
        : ci.state === 'passing'
          ? 'CI ✓'
          : ci.state === 'running'
            ? w('CI ◌', 'running')
            : `CI ✗${jobs ? ` ${jobs}` : ''}`
    const supPart = sv == null ? 'sup ?' : sv.running ? 'sup ●' : 'sup off'
    const mainPart = ahead || dirty ? `${branch}${ahead ? ` ↑${ahead}` : ''}${dirty ? ` ${w(`±${dirty}`, 'changed')}` : ''}` : `${branch} ✓`
    return { a: [`hexa ${s.hexa?.version ?? '?'}`, ciPart, supPart], b: [mainPart, w(`⚙${running}`, 'running'), w(`◆${needs}`, 'for you')] }
  }
  const full = build(true)
  const line = [...full.a, ...full.b].join(' │ ')
  if (columns >= 60) {
    if (line.length <= columns) return [line]
    // Too long with words: the glyphs alone, and the needs never cut off.
    const bare = build(false)
    const short = [...bare.a, ...bare.b].join(' │ ')
    if (short.length <= columns) return [short]
    return [[bare.b[2]!, bare.a[1]!, bare.a[2]!, bare.b[1]!].join(' │ '), [bare.a[0]!, bare.b[0]!].join(' │ ')]
  }
  const bare = build(false)
  return [bare.a.join(' │ '), bare.b.join(' │ ')]
}

/** The acceptances an open ask already offers: such a pending acceptance is that ask's card, not a second one. */
export function askedAcceptances(asks: readonly Ask[]): Set<string> {
  const out = new Set<string>()
  for (const a of asks) for (const o of a.options) {
    const t = acceptTarget(o.command)
    if (t) out.add(`${t.kind}:${t.id}`)
  }
  return out
}

/** What waits on the person, each thing once: the asks, the supervisor's items, and the acceptances no ask offers. */
export function needCount(s: Snapshot): number {
  const asked = askedAcceptances(s.asks ?? [])
  return (s.asks?.length ?? 0) + (s.supervisor?.forYou.length ?? 0) + s.pending.filter(p => !asked.has(`${p.kind}:${p.id}`)).length
}

/** A question's first clause, for a one-line title: up to its first full stop, colon, bracket or dash. */
export function firstClause(q: string): string {
  const t = q.trim()
  const m = /^(.+?)(?:[.?!](?:\s|$)|\s*[:;(]\s|\s+[—–]\s)/.exec(t)
  const c = (m?.[1] ?? t).trim()
  return c ? c[0]!.toUpperCase() + c.slice(1) + (/[?]$/.test(t) && !m ? '' : '') : t
}

/** Colour cells for a Raster: `[glyph, foreground, background]` each, packed as the element wants them. */
export function rasterCells(cells: readonly (readonly [string, number, number])[]): string {
  const bytes = new Uint8Array(cells.length * 12)
  const dv = new DataView(bytes.buffer)
  cells.forEach(([ch, fg, bg], i) => {
    dv.setUint32(i * 12, ch.codePointAt(0) ?? 32, true)
    dv.setUint32(i * 12 + 4, fg >>> 0, true)
    dv.setUint32(i * 12 + 8, bg >>> 0, true)
  })
  const A = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/'
  let out = ''
  for (let i = 0; i < bytes.length; i += 3) {
    const n = (bytes[i]! << 16) | ((bytes[i + 1] ?? 0) << 8) | (bytes[i + 2] ?? 0)
    out += A[(n >> 18) & 63]! + A[(n >> 12) & 63]! + (i + 1 < bytes.length ? A[(n >> 6) & 63]! : '=') + (i + 2 < bytes.length ? A[n & 63]! : '=')
  }
  return out
}

/** The cell colours: done, in progress, waiting on the person, to do, and the terminal's own. */
export const CELL = { done: 0x5faf5f, part: 0xd7af5f, you: 0xaf87ff, todo: 0x585858, none: 0x01000000 } as const

/** One ADR's cell in the release gauge, and whether it waits on the person. */
function cell(missing: string[], width: number): { text: string; you: boolean; frac: number } {
  const steps = releaseSteps(missing)
  const frac = steps.filter(x => x.done).length / steps.length
  const you = missing.some(m => /^not accepted|^spec /.test(m))
  const k = Math.min(width - 1, Math.round(frac * width))
  return { text: `${'█'.repeat(k)}${you ? '◆' : '▓'}${'░'.repeat(Math.max(0, width - k - 1))}`, you, frac }
}

/**
 * The release gauge (ADR-2612041155 §2): the share of steps done across the
 * release, one cell per ADR (█ done, ▓ in progress, ◆ waiting on the
 * person, ░ to do), and how many ADRs are ready.
 */
export function gauge(r: Release, columns: number): { percent: number; cells: string; ready: number; total: number } {
  const total = r.done.length + r.open.length
  const width = Math.max(3, Math.min(10, Math.floor((columns - 4) / Math.max(1, total)) - 1))
  const open = r.open.map(o => cell(o.missing, width))
  const cells = [...r.done.map(() => '█'.repeat(width)), ...open.map(c => c.text)].join(' ')
  const sum = r.done.length + open.reduce((n, c) => n + c.frac, 0)
  return { percent: total ? Math.round((sum / total) * 100) : 0, cells, ready: r.done.length, total }
}

/** How many unbuilt ADRs `hexa release status --json` says are in no release; null when it gave nothing. */
export function unscheduledCount(j: J): number | null {
  return j && typeof j === 'object' && Array.isArray(j.unscheduled_adrs) ? j.unscheduled_adrs.length : null
}

/** What Claude is told when the person answers an ask: the answer, and the command it chose, to run. */
export function answerText(a: Ask, o: AskOption): string {
  const said = `My answer to "${a.question}": ${o.label}.`
  return o.command ? `${said} Run \`${o.command}\` and tell me what it did.` : `${said} Carry on with that.`
}

export function parseSupervisor(j: J): Supervisor | null {
  if (!j || typeof j !== 'object' || !j.service) return null
  const last = j.last ?? null
  const items: J[] = Array.isArray(last?.items) ? last.items : []
  return {
    running: j.service.running === true,
    pid: j.service.pid ? str(j.service.pid) : null,
    pass: num(j.pass) ?? 0,
    at: last?.at ? str(last.at) : null,
    trigger: last?.trigger ? str(last.trigger) : null,
    spent: num(last?.spent_today_usd),
    acted: Array.isArray(last?.actions) ? last.actions.length : 0,
    errors: Array.isArray(last?.errors) ? last.errors.map((e: J) => (typeof e === 'string' ? e : str(e.message ?? e.why ?? JSON.stringify(e)))) : [],
    budgetAlert: last?.budget_alert === true,
    forYou: items
      .filter(i => i.class === 'person')
      .map(i => ({ adr: str(i.adr), why: str(i.why), next: str(i.action?.command ?? ''), kind: str(i.action?.kind) })),
    waiting: items.filter(i => i.class === 'waiting').length,
    removed: (Array.isArray(last?.actions) ? last.actions : []).flatMap((a: J) => parseCleanup(a?.removed) ?? []),
  }
}

/** `hexa --version` ("hexa 26.11.19 (1a99fa6-dirty)") as the version and the commit it was built from. */
export function parseVersion(out: string): HexaVersion | null {
  const m = /hexa\s+(\S+)(?:\s+\(([0-9a-f]{4,40})(-dirty)?\))?/.exec(out ?? '')
  if (!m) return null
  return { version: m[1] ?? "", commit: m[2] ?? null, dirty: !!m[3] }
}

/** ADR and spec ids whose uncommitted change records an acceptance, from `git diff -U0`. */
export function parseAcceptances(diff: string): { id: string; file: string }[] {
  const out: { id: string; file: string }[] = []
  let file = ''
  for (const line of diff.split('\n')) {
    const f = line.match(/^\+\+\+ b\/(.+)$/)
    if (f) {
      file = f[1] ?? ''
      continue
    }
    if (!file || out.some(o => o.file === file)) continue
    if (/^\+\*\*Status:\*\*\s*Accepted/.test(line) || /^\+\s*"accepted":\s*\{/.test(line)) {
      const id = file.match(/(ADR-[\w-]*?\d{6,})/)?.[1] ?? file
      out.push({ id, file })
    }
  }
  return out
}

const quote = (p: string) => (/^[\w./@+-]+$/.test(p) ? p : `'${p.replace(/'/g, `'\\''`)}'`)

/**
 * What the main checkout's uncommitted state means: source staged by hand,
 * a merge that stopped partway, acceptances waiting to be committed. Each
 * finding names the command that deals with it.
 */
export function diagnoseTree(
  porcelain: string,
  acceptDiff: string,
  branchFiles: Record<string, string[]>,
): TreeReport {
  const { staged, unstaged, untracked } = parsePorcelain(porcelain)
  const findings: TreeFinding[] = []
  const stagedSource = staged.filter(p => !isProse(p))
  const acceptances = parseAcceptances(acceptDiff)

  if (stagedSource.length) {
    // Which branch these came from: the one whose changes hold every staged source file.
    let merge: { branch: string; have: number; total: number; missing: string[] } | null = null
    for (const [branch, files] of Object.entries(branchFiles)) {
      if (!files.length || !stagedSource.every(p => files.includes(p))) continue
      const missing = files.filter(p => !staged.includes(p))
      if (!merge || files.length < merge.total) merge = { branch, have: files.length - missing.length, total: files.length, missing }
    }
    const fixes = [
      { cmd: `git restore --staged ${staged.map(quote).join(' ')}`, does: 'unstage them; the edits stay in the files' },
    ]
    if (merge) fixes.push({ cmd: `hexa dev worktree merge ${merge.branch} --force`, does: `land all of ${merge.branch} instead` })
    findings.push({
      tone: 'error',
      text: merge
        ? `${stagedSource.length} source file${stagedSource.length === 1 ? ' is' : 's are'} staged from ${merge.branch}: ${merge.have} of its ${merge.total} files${merge.missing.length ? ', so a merge stopped partway' : ''}`
        : `${stagedSource.length} source file${stagedSource.length === 1 ? ' is' : 's are'} staged by hand`,
      detail: [
        ...(merge?.missing.length ? [`not staged from the branch: ${merge.missing.join(', ')}`] : []),
        'hexa refuses a git commit while source is staged, and a verb that commits could carry them along.',
        `staged: ${stagedSource.join(', ')}`,
      ],
      fixes,
    })
  }

  if (acceptances.length) {
    const files = acceptances.map(a => a.file)
    findings.push({
      tone: 'warn',
      text: `${acceptances.length} acceptance${acceptances.length === 1 ? '' : 's'} not committed: ${acceptances.map(a => a.id).join(', ')}`,
      detail: stagedSource.length
        ? ['Commit them after the staged source above is dealt with; git commit is refused until then.']
        : ['Recorded in the files; until committed, the history does not show them.'],
      fixes: [
        {
          cmd: `git commit -m ${quote(`docs(adr): accepted ${acceptances.map(a => a.id).join(', ')}`)} -- ${files.map(quote).join(' ')}`,
          does: 'commit only these files',
        },
      ],
    })
  }

  const loose = unstaged.filter(p => !isProse(p) && !staged.includes(p))
  if (loose.length)
    findings.push({
      tone: 'info',
      text: `${loose.length} source file${loose.length === 1 ? '' : 's'} edited, not staged`,
      detail: [loose.join(', '), 'Commit an edit through its gate: hexa do gate --files <files> -e <tests> -m <message>.'],
      fixes: [],
    })

  const accepted = new Set(acceptances.map(a => a.file))
  const prose = [...new Set([...staged, ...unstaged])].filter(p => isProse(p) && !accepted.has(p) && !/^\.hexa\/(loop|memory)/.test(p))
  if (prose.length)
    findings.push({ tone: 'info', text: `${prose.length} doc${prose.length === 1 ? '' : 's'} changed`, detail: [prose.join(', ')], fixes: [] })

  if (!findings.length)
    findings.push({ tone: 'ok', text: 'Nothing waits to be committed.', detail: untracked ? [`${untracked} untracked`] : [], fixes: [] })
  return { staged, unstaged, untracked, findings }
}

// ── what changed between two reads: the inbox's notes ───────────────────────

const waitText = (p: Pending) =>
  p.kind === 'amend'
    ? `A sealed test of ${p.id} was edited and waits for you to review and record it`
    : p.kind === 'spec'
    ? `Spec for ${p.id} waits for your acceptance${p.scenarios ? ` (${p.scenarios} scenarios)` : ''}`
    : `${p.id} is proposed and waits for your acceptance`

/** A run seen for less than this, in seconds, was a poll or a blink: its end is not news. */
const FINISHED_MIN_SECS = 10

/**
 * The notes of a read that echo what the pane itself already noted since the
 * last read: an acceptance it recorded, a commit one of its own acts made.
 * `recent` holds the pane's own outcome notes.
 */
export function dropEchoes(notes: Omit<Note, 'id' | 'at'>[], recent: readonly Note[], since: number): Omit<Note, 'id' | 'at'>[] {
  const mine = recent.filter(n => n.outcome && n.at >= since)
  return notes.filter(n => {
    const acc = /^(.*) accepted$/.exec(n.text)
    if (acc && mine.some(m => m.text.startsWith(`${acc[1]} accepted`))) return false
    if (/^Sealed test edit of (\S+) recorded$/.test(n.text) && mine.some(m => m.text.startsWith(n.text))) return false
    if (/^New commit on /.test(n.text) && mine.some(m => m.kind === 'done')) return false
    return true
  })
}

export function diff(prev: Snapshot | null, s: Snapshot): Omit<Note, 'id' | 'at'>[] {
  if (!prev) return s.pending.map(p => ({ kind: 'approval' as const, text: waitText(p) }))
  const notes: Omit<Note, 'id' | 'at'>[] = []
  const key = (p: Pending) => `${p.kind}:${p.id}`
  const before = new Set(prev.pending.map(key))
  const after = new Set(s.pending.map(key))
  for (const p of s.pending) if (!before.has(key(p))) notes.push({ kind: 'approval', text: waitText(p) })
  for (const p of prev.pending)
    if (!after.has(key(p)))
      notes.push({ kind: 'done', outcome: true, text: p.kind === 'amend' ? `Sealed test edit of ${p.id} recorded` : `${p.kind === 'spec' ? 'Spec for ' : ''}${p.id} accepted` })

  // A run that starts is not news; one that finishes is, once it ran long enough to be work, not a poll.
  const live = new Set(s.procs.map(p => p.pid))
  const between = Number.isFinite(s.at - prev.at) ? Math.max(0, (s.at - prev.at) / 1000) : 0
  for (const p of prev.procs) {
    const ran = Math.round(p.secs + between)
    if (!live.has(p.pid) && ran >= FINISHED_MIN_SECS) notes.push({ kind: 'done', text: `Finished: ${p.args.replace(/^hexa /, '')} (${ago(ran)})` })
  }

  const built = new Set(prev.board?.builtIds ?? [])
  if (prev.board) for (const id of s.board?.builtIds ?? []) if (!built.has(id)) notes.push({ kind: 'done', outcome: true, text: `${id} is now built` })

  if (prev.loop && s.loop && prev.loop.session === s.loop.session) {
    if (prev.loop.stage !== s.loop.stage) notes.push({ kind: 'info', text: `Loop moved to ${s.loop.stage}` })
    if (prev.loop.gate !== s.loop.gate) notes.push({ kind: 'info', text: `Gate is now: ${s.loop.gate}` })
    // The steps one change ticked off, as one note.
    const doneBefore = new Set(prev.loop.checklist.filter(c => c.status === 'done').map(c => c.n))
    const ticked = s.loop.checklist.filter(c => c.status === 'done' && !doneBefore.has(c.n)).map(c => c.title)
    if (ticked.length === 1) notes.push({ kind: 'done', text: `Step done: ${ticked[0]}` })
    else if (ticked.length > 1) notes.push({ kind: 'done', text: `${ticked.length} steps done: ${ticked.join(' · ')}` })
  }

  const trees = new Set(prev.worktrees.map(w => w.path))
  for (const w of s.worktrees) if (!trees.has(w.path)) notes.push({ kind: 'info', text: `New worktree: ${w.branch}` })
  const nowTrees = new Set(s.worktrees.map(w => w.path))
  for (const w of prev.worktrees)
    if (!nowTrees.has(w.path)) {
      // A pass that removed it is reported once, with why (ADR-2612031730 §5).
      const r = s.removed?.find(x => x.path === w.path)
      notes.push({ kind: 'info', text: r ? `Worktree removed: ${worktreeName(r)}: ${r.why}` : `Worktree removed: ${worktreeName(w)}` })
    }

  if (s.git && prev.git && s.git.head !== prev.git.head)
    notes.push({ kind: 'done', outcome: true, text: `New commit on ${s.git.branch}: ${s.git.head}` })
  return notes
}

// ── gathering ───────────────────────────────────────────────────────────────

/**
 * Variables every command the pane runs gets: this session's id, so hexa
 * answers for this session's loop and records the pane's steps under it.
 * Without it hexa sees a new session with no loop (loop_cmd::resolve_session).
 */
let hostEnv: Record<string, string> = {}

/** The session's folder and whether it is a hexa project; null until the session starts. */
let here: { cwd: string; isHexa: boolean; checking?: boolean } | null = null
/** Bumped when `here` is settled, so an open pane draws again (a reload draws it while the look is in flight). */
const place = atom({ plugin: 'hexa-panel', key: 'place' } as const, 0, { shape: 'place-1' })

/** A hexa project is a folder holding `.hexa/`. */
async function isHexaProject($: J, cwd: string): Promise<boolean> {
  try {
    if (await $.fs.exists(`${cwd.replace(/\/+$/, '')}/.hexa`)) return true
  } catch {
    // Asked another way below.
  }
  try {
    return (await $.fs.stat(`${cwd.replace(/\/+$/, '')}/.hexa`))?.kind === 'directory'
  } catch {
    return false
  }
}

async function learnSession($: J) {
  if (hostEnv.HEXA_SESSION_ID) return
  try {
    const id = await $.session.id()
    if (id) hostEnv = { HEXA_SESSION_ID: String(id) }
  } catch {
    // No session id: hexa falls back to its own guess.
  }
}

async function run($: J, argv: string[], cwd?: string, timeoutMs = 20_000) {
  // Outside a hexa project the pane runs nothing (ADR-2612030826 §3), whatever started the call.
  if (here && !here.isHexa) return null
  if (!hostEnv.HEXA_SESSION_ID) await learnSession($)
  try {
    return await $.process.run(argv, { timeoutMs, env: hostEnv, ...(cwd ? { cwd } : {}) })
  } catch {
    return null
  }
}

function json(r: J): J {
  if (!r || !r.stdout) return null
  try {
    return JSON.parse(r.stdout)
  } catch {
    return null
  }
}

/** Each accepted spec's sealed test files, by ADR: an edit to one waits for a person's amend. */
const sealedFiles = new Map<string, string[]>()
/** Each sealed file's recorded sha256, from the spec record in the working tree (what hexa spec amend reads). */
const sealHashes = new Map<string, string>()

/**
 * Sealed tests changed in the tree: each waits for a person to review the diff
 * and record it with hexa spec amend, before anything can commit it.
 */
export function pendingAmends(sealed: ReadonlyMap<string, readonly string[]>, changed: readonly string[], matched: ReadonlySet<string> = new Set()): Pending[] {
  const out: Pending[] = []
  for (const [adr, files] of sealed)
    for (const f of files)
      // A file that already matches its seal was amended: amend has nothing to do (factum, 2026-12-04).
      if (changed.includes(f) && !matched.has(f)) out.push({ kind: 'amend', id: adr, title: `Sealed test edited: ${f}`, scenarios: null, file: f })
  return out
}

/** A spec's sealed files: hexa writes a map of file to sha256; older specs, a list. */
export function sealedOf(sealed: unknown): string[] {
  if (Array.isArray(sealed)) return sealed.map(String)
  if (sealed && typeof sealed === 'object') return Object.keys(sealed)
  return []
}

async function pendingSpecs($: J, project: string): Promise<Pending[]> {
  if (!project) return []
  const dir = `${project}/docs/specs`
  let entries: J[] = []
  try {
    entries = await $.fs.list(dir)
  } catch {
    return []
  }
  const out: Pending[] = []
  for (const e of entries) {
    if (e.kind !== 'file' || !String(e.name).endsWith('.json')) continue
    try {
      const j = JSON.parse(await $.fs.read(`${dir}/${e.name}`))
      if (j?.adr && sealedOf(j.sealed).length) sealedFiles.set(str(j.adr), sealedOf(j.sealed))
      if (j?.sealed && typeof j.sealed === 'object' && !Array.isArray(j.sealed))
        for (const [f, h] of Object.entries(j.sealed)) if (typeof h === 'string') sealHashes.set(f, h)
      if (j && !j.accepted && j.adr) {
        out.push({
          kind: 'spec',
          id: str(j.adr),
          title: str(j.feature || j.description),
          scenarios: Array.isArray(j.specs) ? j.specs.length : null,
        })
      }
    } catch {
      // A spec that does not parse is hexa spec check's to report, not the pane's.
    }
  }
  // A spec that changed since it was accepted needs accepting again; only
  // hexa can tell (it hashes the accepted text), so ask it.
  const listR = await run($, ['hexa', 'spec', 'list', '--json'])
  for (const st of staleSpecs(listR?.exitCode === 0 ? json(listR) : null)) {
    if (!out.some(p => p.id === st.id)) out.push(st)
  }
  return out
}

let person = ''

/** The loop's ADR and its spec, as their files say: the guide's facts. */
/** A spec file's state. Sealed once a file is sealed and a red commit is
 *  recorded: on the spec (older records) or on its scenarios (`spec red`). */
export function specState(j: J): { spec: WorkState['spec']; scenarios: number; sealed: string[]; pending: number } {
  const specs: J[] = Array.isArray(j?.specs) ? j.specs : []
  const sealed = sealedOf(j?.sealed)
  const red = !!j?.red || specs.some(x => x && typeof x.red === 'string' && x.red)
  return {
    spec: !j?.accepted ? 'draft' : sealed.length && red ? 'sealed' : 'accepted',
    scenarios: specs.length,
    sealed,
    pending: specs.filter(x => x && !x.test).length,
  }
}

/** The crate a gate tests: its first `cargo test -p <crate>` (or `--package`). */
export function crateOfGate(gate: string): string | null {
  return gate.match(/cargo\s+test\b[^|;&]*?(?:-p|--package)[\s=]+([A-Za-z0-9_-]+)/)?.[1] ?? null
}

async function workState($: J, project: string, adr: string): Promise<WorkState | null> {
  if (!project || !/^ADR-\S+$/.test(adr)) return null
  let title = adr
  let status = 'unknown'
  try {
    const files: J[] = await $.fs.list(`${project}/docs/adrs`)
    const f = files.find(e => String(e.name).startsWith(adr))
    if (f) {
      const text: string = await $.fs.read(`${project}/docs/adrs/${f.name}`)
      title = (text.match(/^#\s+(.+)$/m)?.[1] ?? adr).replace(/^ADR-\S+:\s*/, '')
      status = (text.match(/^\*\*Status:\*\*\s*(\w+)/m)?.[1] ?? text.match(/^status:\s*(\w+)/m)?.[1] ?? 'unknown').toLowerCase()
    }
  } catch {
    // No ADR folder: the guide says what it can.
  }
  let spec: WorkState['spec'] = 'none'
  let scenarios = 0
  let sealed: string[] = []
  let pending = 0
  try {
    const j = JSON.parse(await $.fs.read(`${project}/docs/specs/${adr}.json`))
    ;({ spec, scenarios, sealed, pending } = specState(j))
  } catch {
    // No spec yet.
  }
  return { adr, title, status, spec, scenarios, sealed, pending }
}

/** CI for the commit last pushed, kept until every run on it has finished: gh reaches the network. */
let ciCache: { sha: string; ci: Ci | null; at: number } | null = null
const CI_EVERY_MS = 60_000

async function readCi($: J): Promise<Ci | null> {
  const up = await run($, ['git', '--no-optional-locks', 'rev-parse', '@{u}'])
  const sha = up?.exitCode === 0 ? up.stdout.trim() : ''
  if (!sha) return null
  const nowMs = (await $.clock.now()) * 1000
  if (ciCache && ciCache.sha === sha && (ciCache.ci?.state === 'passing' || ciCache.ci?.state === 'failing' && !ciCache.ci.runs.some(r => r.status !== 'completed') || nowMs - ciCache.at < CI_EVERY_MS))
    return ciCache.ci
  const r = await run($, ['gh', 'run', 'list', '--commit', sha, '--json', 'name,status,conclusion,url,databaseId'], undefined, 30_000)
  const runs = r?.exitCode === 0 ? json(r) : null
  const jobs: Record<string, J> = {}
  if (Array.isArray(runs))
    for (const x of runs) {
      if (x.conclusion === 'success') continue
      const j = await run($, ['gh', 'run', 'view', String(x.databaseId), '--json', 'jobs'], undefined, 30_000)
      if (j?.exitCode === 0) jobs[str(x.url)] = json(j)
    }
  const ci = parseCi(sha.slice(0, 7), runs, jobs)
  ciCache = { sha, ci, at: nowMs }
  return ci
}

async function gather($: J): Promise<Snapshot> {
  const [statusR, boardR, wtR, psR, featR, finR, cleanR] = await Promise.all([
    run($, ['hexa', 'status', '--json']),
    run($, ['hexa', 'adr', 'board']),
    run($, ['git', '--no-optional-locks', 'worktree', 'list', '--porcelain']),
    run($, ['ps', '-eo', 'pid=,ppid=,etimes=,args=']),
    run($, ['hexa', 'adr', 'features']),
    run($, ['hexa', 'finish', '--json']),
    run($, ['hexa', 'dev', 'worktree', 'cleanup', '--json']),
  ])
  {
    // The person who accepts: HEXA_PERSON, else git config hexa.person. Never
    // git user.name, which names the checkout, not a person (ADR-2612011643 §4).
    const e = await run($, ['printenv', 'HEXA_PERSON'])
    const p = e?.exitCode === 0 && e.stdout.trim() ? e : await run($, ['git', 'config', 'hexa.person'])
    person = p?.exitCode === 0 ? p.stdout.trim() : ''
  }

  const status = json(statusR)
  const st = parseStatus(status, str(status?.loop?.session))
  const cleanup = cleanR?.exitCode === 0 ? parseCleanup(json(cleanR)) : null
  const worktrees = (wtR?.exitCode === 0 ? parseWorktrees(wtR.stdout) : []).map(w => {
    const c = cleanup?.find(e => e.path === w.path)
    return c ? { ...w, class: c.class, why: c.why } : w
  })
  const base = worktrees[0]?.branch || 'main'
  const { board, proposed } = parseBoard(json(boardR))
  const specs = await pendingSpecs($, st.project)

  const detailed = await Promise.all(
    worktrees.map(async w => {
      const [lr, dirty] = await Promise.all([
        w.isMain ? null : run($, ['git', '--no-optional-locks', '-C', w.path, 'rev-list', '--left-right', '--count', `${base}...HEAD`]),
        run($, ['git', '--no-optional-locks', '-C', w.path, 'status', '--porcelain']),
      ])
      const m = lr?.exitCode === 0 ? lr.stdout.trim().split(/\s+/) : null
      return {
        ...w,
        behind: m ? Number(m[0]) : null,
        ahead: m ? Number(m[1]) : null,
        dirty: dirty?.exitCode === 0 ? workCount(dirty.stdout) : null,
      }
    }),
  )

  // The main checkout's tree, and, when source is staged, each branch's files to match it against.
  let tree: TreeReport | null = null
  const porc = await run($, ['git', '--no-optional-locks', 'status', '--porcelain'])
  if (porc?.exitCode === 0) {
    const { staged } = parsePorcelain(porc.stdout)
    const acc = await run($, ['git', '--no-optional-locks', 'diff', 'HEAD', '-U0', '--', 'docs/adrs', 'docs/specs'])
    const branchFiles: Record<string, string[]> = {}
    if (staged.some(p => !isProse(p))) {
      for (const w of detailed) {
        if (w.isMain || !w.branch || !w.ahead) continue
        const r = await run($, ['git', '--no-optional-locks', 'diff', '--name-only', `${base}...${w.branch}`])
        if (r?.exitCode === 0) branchFiles[w.branch] = r.stdout.split('\n').filter(Boolean)
      }
    }
    tree = diagnoseTree(porc.stdout, acc?.exitCode === 0 ? acc.stdout : '', branchFiles)
  }
  let matched = new Set<string>()
  if (tree) {
    const changed = [...tree.staged, ...tree.unstaged]
    const candidates = [...sealedFiles.values()].flat().filter(f => changed.includes(f) && sealHashes.has(f))
    if (candidates.length) {
      const h = await run($, ['sha256sum', '--', ...candidates])
      if (h?.exitCode === 0)
        matched = new Set(
          h.stdout
            .split('\n')
            .map((l: string) => /^([0-9a-f]{64})\s+\*?(.+)$/.exec(l.trim()))
            .filter((m: RegExpExecArray | null): m is RegExpExecArray => !!m && sealHashes.get(m[2]!) === m[1])
            .map((m: RegExpExecArray) => m[2]!),
        )
    }
  }
  const amends = tree ? pendingAmends(sealedFiles, [...tree.staged, ...tree.unstaged], matched) : []

  const work = await workState($, st.project, st.loop?.adr ?? '')
  const ci = await readCi($)
  const supR = await run($, ['hexa', 'supervise', 'status', '--json'])
  const supervisor = supR?.exitCode === 0 ? parseSupervisor(json(supR)) : null
  const askR = await run($, ['hexa', 'ask', 'list', '--json'])
  const asks = askR?.exitCode === 0 ? parseAsks(json(askR)) : []
  const relR = await run($, ['hexa', 'release', 'status', '--json'])
  const relJ = relR?.exitCode === 0 ? json(relR) : null
  const release = parseRelease(relJ)
  const unscheduled = unscheduledCount(relJ)
  const startable = parseStartable(relJ)
  const verR = await run($, ['hexa', '--version'])
  const hexa = verR?.exitCode === 0 ? parseVersion(verR.stdout) : null

  // Only the hexa processes working in this project and its worktrees: another
  // project's run, or another session's panel there, is not work here. Where
  // /proc cannot say (not Linux), every one stays.
  let procs = psR?.exitCode === 0 ? parsePs(psR.stdout) : []
  if (procs.length) {
    const cw = await run($, ['stat', '-c', '%N', ...procs.map(p => `/proc/${p.pid}/cwd`)])
    if (cw?.stdout) procs = inProject(procs, parseCwds(cw.stdout), [st.project, ...worktrees.map(w => w.path)])
  }

  return {
    at: await $.clock.now(),
    person,
    tree,
    work,
    ci,
    supervisor,
    hexa,
    asks,
    release,
    unscheduled,
    startable,
    error: status ? null : `hexa status failed${statusR?.stderr ? `: ${statusR.stderr.trim().split('\n')[0]}` : ''}`,
    procs,
    worktrees: detailed,
    cleanupKnown: cleanup !== null,
    removed: [],
    board,
    pending: [...amends, ...specs, ...proposed],
    features: parseFeatures(json(featR)),
    finish: parseFinish(json(finR)),
    ...st,
  }
}

let busy = false

async function refresh($: J) {
  if (here && !here.isHexa) return
  if (busy) return
  busy = true
  try {
    const reading = gather($)
    const prev = await read($, snapshot)
    const snap = await reading
    snap.removed = removedWorktrees(prev, snap)
    await update($, snapshot, () => snap)
    await syncDetail($, snap)
    const notes = dropEchoes(diff(prev, snap), (await read($, inbox)) ?? [], prev?.at ?? 0)
    if (notes.length) {
      const at = snap.at
      await update($, inbox, list => [...notes.map((n, i) => ({ ...n, at, id: `${at}-${i}` })).reverse(), ...list].slice(0, 50))
      // Only a change seen while watching is news; what waited at start is listed, not announced.
      // A toast is for what waits on the person or what came of work, never for history alone.
      if (prev) {
        for (const a of notes.filter(n => n.kind === 'approval'))
          void $.ui.notify(a.text, { title: 'hexa: waiting for you' }).catch(() => {})
        const news = notes.filter(n => n.kind === 'approval' || n.outcome)
        const first = news[0]
        if (first) $.ui.toast(news.length === 1 ? first.text : `${first.text} (+${news.length - 1} more)`)
      }
    }
    // Read while the Inbox is open: what it lists has been seen.
    if ((await read($, view))?.tab === 'inbox') await setView($, { inboxSeenAt: snap.at })
  } catch {
    // A read that fails leaves the last snapshot standing; the next tick tries again.
  } finally {
    busy = false
  }
}

// ── actions the person takes from the pane ──────────────────────────────────

async function setView($: J, patch: Partial<View>) {
  await update($, view, v => ({ ...v, ...patch }))
}

async function openTab($: J, tab: Tab) {
  const now = await $.clock.now()
  await setView($, tab === 'inbox' ? { tab, detail: null, inboxSeenAt: now } : { tab, detail: null })
}

/**
 * Where an ADR's file is: this checkout first, then each worktree (`git worktree list`) and
 * each other loop's worktree. An ADR written on a branch exists only in the worktree holding it.
 */
async function findAdr($: J, s: Snapshot, id: string): Promise<{ root: string; path: string } | null> {
  const roots = recordRoots(s)
  for (const root of roots) {
    const path = await adrFile($, root, id)
    if (path) return { root, path }
  }
  return null
}

/**
 * Where to look for a decision record, in order: the main checkout first (the
 * first entry of git worktree list), then the folder the session is in, then
 * every other worktree. The session may have moved into another agent's
 * worktree; an acceptance still belongs on main whenever main holds the record.
 */
export function recordRoots(s: Pick<Snapshot, 'project' | 'worktrees' | 'otherLoops'>): string[] {
  const main = s.worktrees.find(w => w.isMain)?.path
  return [main, s.project, ...s.worktrees.map(w => w.path), ...s.otherLoops.map(o => o.worktree)]
    .filter((r, i, a): r is string => !!r && a.indexOf(r) === i)
}

/** The checkout an acceptance is recorded and committed in: the first of recordRoots() that holds the record. */
async function recordRoot($: J, s: Snapshot, kind: 'adr' | 'spec', id: string): Promise<string | null> {
  for (const root of recordRoots(s)) {
    if (kind === 'adr' && (await adrFile($, root, id))) return root
    if (kind === 'spec') {
      const there = await $.fs.read(`${root}/docs/specs/${id}.json`).then(() => true, () => false)
      if (there) return root
    }
  }
  return null
}

async function adrFile($: J, project: string, id: string): Promise<string | null> {
  try {
    const entries: J[] = await $.fs.list(`${project}/docs/adrs`)
    const hit = entries.find(e => String(e.name).startsWith(`${id}-`) || e.name === `${id}.md`)
    return hit ? `${project}/docs/adrs/${hit.name}` : null
  } catch {
    return null
  }
}

async function openAdr($: J, id: string, from?: Feature) {
  typedReason = ''
  const s = await read($, snapshot)
  if (!s) return
  const hit = await findAdr($, s, id)
  const path = hit?.path ?? null
  const body = path ? await $.fs.read(path).catch(() => '') : ''
  // In another worktree, the ADR waits when its own file says Proposed: the inbox reads this checkout only.
  const elsewhere = hit && hit.root !== s.project ? hit.root : null
  const pending = s.pending.find(p => p.kind === 'adr' && p.id === id)
    ?? (elsewhere && /^\*\*Status:\*\*\s*Proposed/im.test(body) ? { kind: 'adr' as const, id, title: body.match(/^# (.+)$/m)?.[1] ?? id, scenarios: null } : undefined)
  const where = elsewhere ? ` (in the worktree ${s.worktrees.find(w => w.path === elsewhere)?.branch || elsewhere})` : ''
  const feature = from ?? s.features.find(f => f.adr === id)
  // Opened from a feature, the heading says where that feature stands.
  const about = from
    ? `${from.feature} · ${from.state}${from.total ? ` · built ${from.done} of ${from.total}` : ''}${from.released ? ` · first in ${from.released}` : ' · not in a release yet'}`
    : null
  const detail: Detail = {
    kind: 'adr',
    id,
    title: `${about ?? pending?.title ?? feature?.feature ?? id}${where}`,
    body: body || `No file for ${id} in docs/adrs of this checkout or any of its worktrees.`,
    canAccept: !!pending,
    ...(elsewhere ? { root: elsewhere } : {}),
    rationale: '',
    step: 'reason',
    message: null,
  }
  await setView($, { detail })
}

/**
 * A spec record as Markdown: its feature, then each decision's scenarios with Given, When and Then
 * on their own lines, negatives and properties marked. `null` when the record does not parse.
 */
export function specMarkdown(j: J): string | null {
  const list: J[] = Array.isArray(j?.specs) ? j.specs : Array.isArray(j?.scenarios) ? j.scenarios : []
  if (!j || !list.length) return null
  const decisionOf = (x: J) => (Array.isArray(x.decision) ? x.decision.flat().join(', ') : str(x.decision)) || 'Other'
  const order: string[] = []
  for (const x of list) if (!order.includes(decisionOf(x))) order.push(decisionOf(x))
  const accepted = j.accepted ? `Accepted by ${str(j.accepted.by)} on ${str(j.accepted.at).slice(0, 10)}.` : 'Not accepted yet.'
  const out = [`# ${str(j.feature || j.adr)}`, '', str(j.description), '', `*${list.length} scenarios · ${accepted}*`]
  for (const dec of order) {
    out.push('', `## ${dec}`)
    for (const x of list.filter(y => decisionOf(y) === dec)) {
      const tag = x.kind === 'negative' ? ' *(must refuse)*' : x.kind === 'property' ? ' *(for every case)*' : ''
      out.push('', `### ${str(x.id)} · ${str(x.description)}${tag}`, '', `- **Given** ${str(x.given)}`, `- **When** ${str(x.when)}`, `- **Then** ${str(x.then)}`)
    }
  }
  return out.join('\n')
}

/** Whether `path` (relative to the project) has changes no commit holds yet. */
async function uncommitted($: J, path: string): Promise<boolean> {
  const r = await run($, ['git', '--no-optional-locks', 'status', '--porcelain', '--', path])
  return r?.exitCode === 0 && r.stdout.trim().length > 0
}

/**
 * Commit one decision record (an ADR or a spec record) by itself, as hexa wants an acceptance
 * committed: only files under docs/adrs or docs/specs, never source.
 */
async function commitRecord($: J, path: string, message: string, root?: string): Promise<string | null> {
  if (!/^docs\/(adrs|specs)\/[^/]+$/.test(path)) return `not a decision record: ${path}`
  const s = await read($, snapshot)
  const cwd = root || s?.project || undefined
  const add = await run($, ['git', 'add', '--', path], cwd)
  if (add?.exitCode !== 0) return (add?.stderr || 'git add failed').trim()
  const c = await run($, ['git', 'commit', '-q', '-m', message, '--', path], cwd)
  return c?.exitCode === 0 ? null : (c?.stderr || c?.stdout || 'git commit failed').trim().split('\n').pop() ?? 'git commit failed'
}

/** The record file an open document stands for, relative to the project. */
async function recordPath($: J, d: Pick<Detail, 'kind' | 'id' | 'root'>): Promise<string | null> {
  if (d.kind === 'spec') return `docs/specs/${d.id}.json`
  if (d.kind !== 'adr') return null
  const s = await read($, snapshot)
  const root = d.root || s?.project || ''
  const abs = s ? await adrFile($, root, d.id) : null
  return abs ? abs.slice(root.replace(/\/+$/, '').length + 1) : null
}

/**
 * Keeps an open document in step with the project after each refresh: accepted elsewhere, it stops
 * offering Accept; with changes no commit holds, it says so; a refusal from an earlier state goes.
 */
async function syncDetail($: J, snap: Snapshot) {
  const v = await read($, view)
  const d = v.detail
  if (!d || d.step === 'running' || (d.kind !== 'spec' && d.kind !== 'adr')) return
  const waiting = snap.pending.some(p => p.kind === d.kind && p.id === d.id)
  const path = await recordPath($, d)
  const dirty = path ? await uncommitted($, path) : false
  const patch: Partial<Detail> = {}
  // An ADR read from another worktree is not in this checkout's inbox: its own file decides.
  if (d.canAccept && !waiting && !d.root) {
    patch.canAccept = false
    patch.settled = `${d.kind === 'spec' ? 'This spec' : d.id} is accepted.${dirty ? ' The acceptance is not committed yet.' : ''}`
  }
  if ((d.uncommitted ?? false) !== dirty) patch.uncommitted = dirty
  if (d.message?.startsWith('hexa refused') && (d.uncommitted ?? false) !== dirty) patch.message = null
  if (Object.keys(patch).length) await patchDetail($, patch)
}

async function openSpec($: J, id: string) {
  typedReason = ''
  const s = await read($, snapshot)
  let md: string | null = null
  try {
    md = s ? specMarkdown(JSON.parse(await $.fs.read(`${s.project}/docs/specs/${id}.json`))) : null
  } catch {
    md = null
  }
  const r = md ? null : await run($, ['hexa', 'spec', 'show', id])
  const pending = s?.pending.find(p => p.kind === 'spec' && p.id === id)
  const detail: Detail = {
    kind: 'spec',
    id,
    title: pending?.title ?? id,
    markdown: !!md,
    uncommitted: await uncommitted($, `docs/specs/${id}.json`),
    body: md ?? (r?.stdout || r?.stderr || `hexa spec show ${id} gave nothing.`).replace(/\u001b\[[0-9;]*m/g, ''),
    canAccept: !!pending,
    rationale: '',
    step: 'reason',
    message: null,
  }
  await setView($, { detail })
}

/** The sha256 hexa spec amend's preview asks to be confirmed with. */
export function amendSha(out: string): string | null {
  return out.match(/--confirm\s+([0-9a-f]{64})/)?.[1] ?? null
}

/** Open a sealed test's edit for review: hexa spec amend's own preview, the diff. */
async function openAmend($: J, id: string, file: string) {
  typedReason = ''
  const s = await read($, snapshot)
  const r = await run($, ['hexa', 'spec', 'amend', id, '--file', file, '--reason', 'preview'], s?.project || undefined, 60_000)
  const out = `${r?.stdout ?? ''}\n${r?.stderr ?? ''}`.replace(/\u001b\[[0-9;]*m/g, '')
  const sha = amendSha(out)
  const body = out.split('\n').filter(l => !/^\s*(To record it|hexa spec amend .*--confirm)/.test(l)).join('\n').trim()
  const detail: Detail = {
    kind: 'amend',
    id,
    file,
    sha: sha ?? undefined,
    title: `Sealed test edited: ${file}`,
    body: body || `hexa spec amend ${id} showed nothing.`,
    canAccept: !!sha,
    rationale: '',
    step: 'reason',
    message: sha ? null : 'hexa gave no sha to confirm; the edit cannot be recorded from here.',
  }
  await setView($, { detail })
}

async function patchDetail($: J, patch: Partial<Detail>) {
  await update($, view, v => (v.detail ? { ...v, detail: { ...v.detail, ...patch } } : v))
}

// What is in the reason field this instant. A press handler holds the drawing
// it was drawn in, so its own `d` can predate the last keystrokes.
let typedReason = ''

/** Reasons the person can press instead of typing one. */
export const AMEND_REASONS = ['Read the diff; the tests still assert what the spec says', 'Fixes tests that were red for the wrong reasons'] as const
export const REASONS = ['Reviewed and approved', 'The right call for now; revisit if it hurts', 'Needed by the work in flight'] as const

async function setRationale($: J, text: string) {
  typedReason = text
  await patchDetail($, { rationale: text, message: null })
}

/** The detail as it stands now, not as an older drawing captured it. */
async function currentDetail($: J, fallback: Detail): Promise<Detail> {
  const v = await read($, view)
  return v.detail && v.detail.id === fallback.id && v.detail.kind === fallback.kind ? v.detail : fallback
}

/** What the accept box says when no person is named: git user.name names the checkout, not a person. */
const NO_PERSON = 'No person is named to accept as. Set yours once for this checkout: git config hexa.person "<your name>" (or HEXA_PERSON), then press r.'

/** A press or Enter in the accept box: check what hexa needs, then record it. */
async function askAccept($: J, drawn: Detail, typed?: string) {
  const d = await currentDetail($, drawn)
  const s = await read($, snapshot)
  const rationale = [typed, typedReason, d.rationale].map(x => (x ?? '').trim()).find(Boolean) ?? ''
  if (!s?.person) {
    await patchDetail($, { message: NO_PERSON })
    return
  }
  if ((d.kind === 'adr' || d.kind === 'amend') && !rationale) {
    await patchDetail($, { message: 'The reason is empty: type it in the field, then press Enter.' })
    return
  }
  // One press records it: no second Confirm (ADR-2612041155 §5).
  await patchDetail($, { rationale, step: 'running', message: null })
  const r = await recordAcceptance($, d, rationale)
  if (r.ok) {
    $.ui.toast(r.text)
    await setView($, { detail: null })
  } else {
    await patchDetail($, { step: 'reason', message: r.text })
  }
  await refresh($)
}

/**
 * Record an acceptance with hexa (an ADR, a spec, or an edit to a sealed
 * test) as the named person, then commit the record alone, as hexa asks.
 */
async function recordAcceptance($: J, d: Pick<Detail, 'kind' | 'id' | 'root' | 'file' | 'sha'>, rationale: string): Promise<{ ok: boolean; text: string }> {
  const s = await read($, snapshot)
  const who = s?.person || ''
  if (!who) return { ok: false, text: NO_PERSON }
  // Recorded where the record is, main first: never the worktree the session happens to be in.
  if (!d.root && s && d.kind !== 'amend') {
    const root = await recordRoot($, s, d.kind, d.id)
    if (root && root !== s.project) d = { ...d, root }
  }
  const argv =
    d.kind === 'spec'
      ? ['hexa', 'spec', 'accept', d.id, '--by', who]
      : d.kind === 'amend'
        ? ['hexa', 'spec', 'amend', d.id, '--file', d.file ?? '', '--reason', rationale.trim(), '--confirm', d.sha ?? '', '--by', who]
        : ['hexa', 'adr', 'accept', d.id, '--rationale', rationale.trim(), '--by', who]
  const r = await run($, argv, d.root || s?.project || undefined, 60_000)
  if (r?.exitCode === 0) {
    // An acceptance counts once a commit holds it: commit the record alone, as hexa asks.
    const path = d.kind === 'amend' ? null : await recordPath($, d)
    const failed = path ? await commitRecord($, path, `${d.kind === 'spec' ? 'spec' : 'adr'}: ${d.id} accepted by ${who}`, d.root) : null
    const text =
      d.kind === 'amend'
        ? `Sealed test edit of ${d.id} recorded by ${who}`
        : `${d.kind === 'spec' ? 'Spec for ' : ''}${d.id} accepted by ${who}${failed ? `; not committed: ${failed}` : ', and committed'}`
    await noteOutcome($, true, text)
    return { ok: true, text }
  }
  const why = (r?.stderr || r?.stdout || '').replace(/\u001b\[[0-9;]*m/g, '').trim().split('\n').filter(Boolean).pop()
  return { ok: false, text: `hexa refused: ${why || 'the command failed to run'}` }
}

/** Accept from a lane, one press, with the default reason (ADR-2612041155 §5); the result shows on the row. */
async function acceptNow($: J, p: Pending, row: string) {
  const s = await read($, snapshot)
  if (!s?.person) {
    await setOutcome($, row, { cmd: '', state: 'refused', text: NO_PERSON })
    return
  }
  await setOutcome($, row, { cmd: '', state: 'running', text: '' })
  const r = await recordAcceptance($, { kind: p.kind, id: p.id }, p.kind === 'adr' ? REASONS[0] : '')
  await setOutcome($, row, { cmd: '', state: r.ok ? 'ok' : 'refused', text: r.text })
  await refresh($)
}

const OPEN_ROW = 'open-browser'

/**
 * Open the panel's web page (ADR-2612051106 §6): `hexa panel open` starts the
 * server when it is not running and opens the URL. A server that cannot start
 * is said on the row, with hexa's reason, and nothing is opened.
 */
async function openInBrowser($: J) {
  const cmd = 'hexa panel open'
  const s = await read($, snapshot)
  await setOutcome($, OPEN_ROW, { cmd, state: 'running', text: '' })
  const r = await run($, ['hexa', 'panel', 'open'], s?.project || undefined, 30_000)
  if (r?.exitCode === 0) {
    const url = (r.stdout || '').trim().split('\n').filter(Boolean).pop() ?? ''
    await setOutcome($, OPEN_ROW, { cmd, state: 'ok', text: url ? `opened ${url}` : 'opened' })
    return
  }
  const said = (r?.stderr || r?.stdout || '').replace(/\u001b\[[0-9;]*m/g, '').split('\n')
  await setOutcome($, OPEN_ROW, { cmd, state: 'refused', text: `the page did not open: ${r ? refusalReason(said) : 'hexa panel open did not run'}` })
}

async function copy($: J, text: string, surface: J) {
  await $.ui.copy({ text, surface })
  $.ui.toast(`Copied: ${text}`)
}

async function clearInbox($: J) {
  await update($, inbox, () => [])
}

// ── the runner: hexa verbs run from the pane ────────────────────────────────

const RUNNER0: Runner = { cmd: '', lines: [], running: false, code: null, startedAt: 0, endedAt: null, history: [], refusals: [] }
const runner = atom({ plugin: 'hexa-panel', key: 'runner' } as const, RUNNER0, { shape: 'runner-2' })

/**
 * The state of the work a refusal depends on: the commit, uncommitted files,
 * the open work hexa finish lists, the loop's stage and checklist, and the
 * worktrees. A refusal stands while this is unchanged.
 */
export function fingerprint(s: Snapshot | null): string {
  if (!s) return ''
  return JSON.stringify([
    s.git?.head ?? '',
    s.git?.dirty ?? 0,
    s.finish.map(f => `${f.kind}:${f.what}`),
    s.loop?.stage ?? '',
    s.loop?.checklist.map(c => `${c.n}:${c.status}`) ?? [],
    s.worktrees.map(w => `${w.branch}@${w.head}:${w.dirty ?? ''}`),
  ])
}

/** What hexa finish says stands between the work and main: files not committed, branches not landed. */
export function notOnMain(s: Pick<Snapshot, 'finish'>): FinishItem[] {
  return s.finish.filter(f => f.kind === 'uncommitted' || f.kind === 'unlanded')
}

/** The command that finishes a checklist step: a close-out step is closed by `hexa loop stage done`, never ticked. */
export function doneArgv(c: { n: number; closeout?: string }): string[] {
  return c.closeout === 'close' ? ['hexa', 'loop', 'stage', 'done'] : ['hexa', 'loop', 'task', 'done', String(c.n)]
}

/** The label of the button that finishes a step. */
function doneLabel(c: { title: string; closeout?: string }, adr: string): string {
  return c.closeout === 'close' ? `Close ${adr} (hexa loop stage done: runs the gate, sets it Completed)` : `mark "${c.title}" done`
}

/** The line of a failed run's output that says why: hexa's error, else its first line. */
export function refusalReason(lines: readonly string[]): string {
  const said = lines.map(l => l.trim()).filter(Boolean)
  const err = said.find(l => /^(error|✗)|not done|refused|cannot|can't|must /i.test(l)) ?? said[0] ?? 'it failed'
  return err.replace(/^(Error:\s*|✗\s*)/i, '').slice(0, 160)
}

/**
 * Why a command must not be offered now, or null when it may be.
 * A rule the pane can read from the loop comes first, then hexa's own refusal
 * of the same command in the same state.
 */
export function blockedReason(argv: readonly string[], s: Snapshot | null, refusals: readonly Refusal[], now: number): string | null {
  const cmd = joinArgs(asCommand(argv))
  if (s?.loop && !s.loopIsPrevious && cmd === 'hexa loop stage done') {
    // The close-out steps are what `stage done` itself carries out: they never block it.
    const open = s.loop.checklist.filter(c => c.status !== 'done' && !c.closeout)
    if (open.length)
      return `${open.length} checklist step${open.length === 1 ? ' is' : 's are'} not done (first: ${open[0]?.title})`
  }
  // hexa's own rules for closing (loop_cmd.rs, finish::not_on_main): everything on main first.
  const offMain = s ? notOnMain(s) : []
  if (s && cmd === 'hexa loop stage done' && offMain.length) return `the work is not all on main yet: ${offMain[0]!.what}`
  const tick = /^hexa loop task done (\d+)$/.exec(cmd)
  const step = tick && s?.loop ? s.loop.checklist.find(c => c.n === Number(tick[1])) : undefined
  if (step?.closeout === 'close' && s?.work?.status !== 'completed')
    return `"${step.title}" is closed by hexa loop stage done, which checks that everything is on main, runs the gate and sets ${s?.loop?.adr} Completed`
  if (step?.closeout === 'land' && offMain.length) return `"${step.title}" is done once the work is all on main: ${offMain[0]!.what}`
  const fp = fingerprint(s)
  const r = refusals.find(x => x.cmd === cmd && x.fingerprint === fp)
  if (r) return `hexa refused it ${ago(Math.max(0, Math.floor((now - r.at) / 1000)))} ago and nothing has changed since: ${r.why}`
  return null
}
const releaseUi = atom({ plugin: 'hexa-panel', key: 'releaseUi' } as const, { deferring: null, choosing: false } as ReleaseUi, { shape: 'release-ui-1' })

/** The ADR file a `hexa release scope|defer` line names, as `(docs/adrs/….md)`. */
export function releasedPath(stdout: string): string | null {
  return stdout.match(/\((docs\/adrs\/[^)]+\.md)\)/)?.[1] ?? null
}

/** The person scopes or defers from the pane: hexa writes the line, and the ADR file alone is committed. */
async function releaseStep($: J, argv: string[], message: string) {
  const s = await read($, snapshot)
  const r = await run($, argv, s?.project || undefined, 60_000)
  if (r?.exitCode !== 0) {
    $.ui.toast(`hexa refused: ${(r?.stderr || r?.stdout || 'no answer').trim().split('\n').pop()}`)
    return
  }
  const path = releasedPath(r.stdout)
  const failed = path ? await commitRecord($, path, message) : 'hexa named no file'
  $.ui.toast(failed ? `Written, not committed: ${failed}` : message)
  await update($, releaseUi, () => ({ deferring: null, choosing: false }))
  await refresh($)
}

const catalog = atom({ plugin: 'hexa-panel', key: 'catalog' } as const, [] as Verb[], { shape: 'catalog-1' })

const MAX_LINES = 500

/** A command line split as a shell would: quotes group, a backslash escapes. */
export function splitArgs(line: string): string[] {
  const out: string[] = []
  let cur = ''
  let quote: string | null = null
  let has = false
  for (let i = 0; i < line.length; i++) {
    const c = line[i] as string
    if (quote) {
      if (c === quote) quote = null
      else if (c === '\\' && quote === '"' && i + 1 < line.length) cur += line[++i]
      else cur += c
    } else if (c === '"' || c === "'") {
      quote = c
      has = true
    } else if (c === '\\' && i + 1 < line.length) {
      cur += line[++i]
      has = true
    } else if (/\s/.test(c)) {
      if (has || cur) out.push(cur)
      cur = ''
      has = false
    } else {
      cur += c
      has = true
    }
  }
  if (has || cur) out.push(cur)
  return out
}

/** A command as a person would type it again. */
export function joinArgs(argv: readonly string[]): string {
  return argv.map(a => (/^[\w@%+=:,./-]+$/.test(a) ? a : `'${a.replace(/'/g, `'\\''`)}'`)).join(' ')
}

/** The top-level verbs `hexa --help` lists. */
export function parseHelpVerbs(help: string): Verb[] {
  const at = help.indexOf('Commands:')
  if (at < 0) return []
  const end = help.indexOf('\nOptions:', at)
  const verbs: Verb[] = []
  for (const line of help.slice(at, end < 0 ? undefined : end).split('\n')) {
    const m = line.match(/^ {2}([a-z][\w-]*)\s{2,}(.*)$/)
    if (!m || m[1] === 'help' || m[1] === 'hook') continue
    verbs.push({ verb: m[1] ?? '', does: m[2] ?? '', usage: `hexa ${m[1]}`, writes: null, dryRun: false })
  }
  return verbs
}

/** The verbs `hexa describe` states for a runner: what each writes, and whether it has a dry run. */
export function parseDescribe(j: J): Verb[] {
  return (Array.isArray(j?.verbs) ? j.verbs : []).map((v: J) => ({
    verb: str(v.verb),
    does: str(v.does),
    usage: str(v.usage),
    writes: typeof v.writes === 'boolean' ? v.writes : null,
    dryRun: v.dry_run === true,
  }))
}

const READ_ONLY = new Set([
  'status', 'go', 'finish', 'analyze', 'verify', 'describe', 'doctor', 'spend', 'docs', 'forge', 'loop',
  'adr list', 'adr board', 'adr features', 'adr search', 'adr status', 'adr gates', 'adr schema', 'adr specs',
  'adr governing', 'adr doctor', 'adr abandoned',
  'graph context', 'graph consumers', 'graph query', 'graph path', 'graph explain',
  'spec list', 'spec show', 'spec check', 'spec verify', 'spec workplan',
  'plan list', 'plan status', 'plan ready', 'memory search', 'memory list', 'agent list', 'skill list',
  'assets list', 'gap list', 'api list', 'api check', 'api spec', 'dev build-keys', 'loop show',
])

// Writes only hexa's own records (.hexa/): run without asking.
const RECORDS = new Set([
  'loop gate', 'loop stage', 'loop adr', 'loop task', 'loop resume', 'graph build', 'memory store',
  'agent register', 'agent report', 'agent release', 'adr reindex', 'gap add',
])

const GIT: Record<string, string> = {
  do: 'commits on this branch when its gate passes',
  build: 'commits every file that changes while it runs',
  harden: 'resets and reverts as it fixes: best run in a worktree',
  scaffold: 'writes a new project and commits it',
  bench: 'runs models in worktrees; costs inference',
  eval: 'runs claude -p; real runs cost money',
  design: 'runs models and writes design files',
  drift: 'runs a model per document; costs inference',
  insight: 'runs a model over recent transcripts',
  'spec tests': 'writes sealed tests and commits them at red',
  'spec seal': 'seals test files',
  'spec amend': 'records an edit to a sealed test',
  'spec red': 'checks out a commit and records a red',
  'spec retire': 'stops a spec guarding its files',
  'spec draft': 'writes a spec draft from the ADR',
  'spec drop': 'removes a scenario from a draft',
  'spec accept': 'records your acceptance of the spec',
  'adr accept': 'records your acceptance of the decision',
  'adr complete': 'sets the ADR to Completed',
  'adr supersede': 'sets the ADR to Superseded',
  'dev worktree': 'merges or removes worktrees',
  'plan drafts': 'changes draft workplans',
  init: 'writes hexa files into the project',
  refresh: 'rewrites the managed sections of CLAUDE.md and AGENTS.md',
  skill: 'installs or changes skills',
  config: 'changes the project configuration',
}

/**
 * How much a command changes, and whether the person confirms it first. A
 * press runs at once (ADR-2612041155 §5): only what reaches outside this
 * machine (a push, a --send), a self-update, installing the supervisor and a
 * worktree removal that discards commits wait for Confirm.
 */
export function risk(argvIn: readonly string[], verbs: readonly Verb[] = []): Risk {
  if (argvIn[0] === 'git') {
    if (argvIn[1] === 'push') return { level: 'outward', why: 'pushes your commits to the remote: others will see them', confirm: true }
    return { level: 'git', why: `git ${argvIn[1] ?? ''} changes this checkout`.trim(), confirm: false }
  }
  if (argvIn[0] !== 'hexa' && (NOT_HEXA.has(argvIn[0] ?? '') || (argvIn[0] ?? '').includes('/')))
    return { level: 'local', why: `runs ${argvIn[0]} in this checkout, as hexa named it`, confirm: false }
  const argv = argvIn[0] === 'hexa' ? argvIn.slice(1) : [...argvIn]
  const v1 = argv[0] ?? ''
  const v2 = argv.slice(0, 2).join(' ')
  if (!v1) return { level: 'blocked', why: 'type a verb, or pick one below', confirm: false }
  if (argv.includes('--help') || argv.includes('-h') || v1 === 'help')
    return { level: 'read', why: 'shows help', confirm: false }
  if (v1 === 'hook') return { level: 'blocked', why: 'hexa hook is for Claude Code to call, not a person', confirm: false }
  if (v1 === 'hey')
    return { level: 'blocked', why: 'hexa hey asks a question on the terminal; pick the verb it would choose instead', confirm: false }
  if (v2 === 'supervise serve')
    return { level: 'blocked', why: 'the supervisor is a long-running service: systemd runs it', confirm: false }
  if (argv.includes('--send')) return { level: 'outward', why: 'sends to your forge (GitHub): others will see it', confirm: true }
  if (v1 === 'self-update') return { level: 'outward', why: 'downloads and installs a new hexa binary', confirm: true }
  if (argv.includes('--dry-run')) return { level: 'read', why: 'a dry run: shows what it would do', confirm: false }
  const described = verbs.find(x => x.verb === v2) ?? verbs.find(x => x.verb === v1)
  if (v2 === 'supervise wake') return { level: 'local', why: 'asks the running supervisor for a pass now', confirm: false }
  if (v2 === 'supervise install')
    return { level: 'local', why: 'installs and starts a systemd service in your account that drives every ADR; it can push, open pull requests and spend up to its daily budget', confirm: true }
  if (v2 === 'supervise uninstall') return { level: 'local', why: 'stops the supervisor and takes its systemd service out; its record of past passes is kept', confirm: false }
  if (argv.slice(0, 3).join(' ') === 'dev worktree remove' && argv.includes('--discard'))
    return { level: 'outward', why: `drops ${argv[3] ?? 'that branch'} and its commits that are not on main, here and on the remote main tracks; it prints the commit, so it can be restored. Use it on a superseded branch`, confirm: true }
  if (argv.slice(0, 3).join(' ') === 'dev worktree remove')
    return { level: 'git', why: `removes the worktree on ${argv[3] ?? 'that branch'} and its branch; hexa refuses, removing nothing, if it holds uncommitted files or commits not on main`, confirm: false }
  // Discarding: what these drop is not kept anywhere (ADR-2612041155 §5).
  if (v2 === 'loop clear') return { level: 'local', why: "drops this session's loop record: its gate and checklist", confirm: true }
  if (argv.slice(0, 3).join(' ') === 'plan drafts clear') return { level: 'local', why: 'deletes every draft workplan: notes someone wrote', confirm: true }
  const git = GIT[v2] ?? GIT[v1]
  if (git) return { level: 'git', why: git, confirm: false }
  // The two-word verb decides before the one-word one: `loop` reads, `loop resume` writes.
  if (READ_ONLY.has(v2)) return { level: 'read', why: 'reads only', confirm: false }
  if (RECORDS.has(v2)) return { level: 'local', why: "writes hexa's own records (.hexa/)", confirm: false }
  if ((argv.length === 1 && READ_ONLY.has(v1)) || (!RECORDS.has(v2) && READ_ONLY.has(v1) && !argv[1]?.match(/^[a-z]/)) || described?.writes === false)
    return { level: 'read', why: 'reads only', confirm: false }
  if (['pr', 'issue', 'gap'].includes(v1)) return { level: 'read', why: 'prints only: nothing is sent without --send', confirm: false }
  return { level: 'local', why: described?.writes ? 'writes files in the project' : 'may write files in the project', confirm: false }
}

async function loadCatalog($: J) {
  const [help, desc] = await Promise.all([run($, ['hexa', '--help']), run($, ['hexa', 'describe'])])
  const top = help?.stdout ? parseHelpVerbs(help.stdout) : []
  const sub = parseDescribe(json(desc))
  const seen = new Set<string>()
  const all = [...top, ...sub].filter(v => (seen.has(v.verb) ? false : (seen.add(v.verb), true)))
  if (all.length) await update($, catalog, () => all.sort((a, b) => a.verb.localeCompare(b.verb)))
}

const ANSI = /\u001b\[[0-9;?]*[A-Za-z]/g

/** Output text as lines a pane can draw: no colour codes, a carriage return keeps what follows it. */
export function toLines(text: string): string[] {
  return text
    .replace(ANSI, '')
    .split('\n')
    .map(l => l.slice(l.lastIndexOf('\r') + 1))
}

/**
 * The hexa commands a run's output tells the person to run next, such as
 * `land it: hexa dev worktree merge agent/x --force`, in order and once each,
 * leaving out the command that ran.
 */
export function suggestedCommands(lines: readonly string[], ran = ''): string[] {
  const out: string[] = []
  for (const line of lines) {
    // A step that waits on something else first is not offered now.
    if (/^\s*(?:[-*]\s*)?(finish it, then|when it arrives)\b/i.test(line)) continue
    const m = line.match(/(?:^|[\s:→>`(])(hexa\s+[a-z][\w-]*(?:\s+[^`]*)?)/)
    if (!m) continue
    const cmd = (m[1] ?? '').replace(/[`).,;]+\s*$/, '').replace(/\s+/g, ' ').trim()
    if (!cmd || cmd === ran.trim() || out.includes(cmd) || /\s<[^>]+>/.test(cmd)) continue
    out.push(cmd)
  }
  return out.slice(0, 4)
}

let current: J = null
let stopped = false

/** Asks first when the command changes anything; runs at once when it only reads. */
/** What to do about one item the supervisor says needs the person: run its
 * command where it is a complete hexa command, else hand it to Claude. */
export type SvAction =
  | { kind: 'run'; argv: string[] }
  | { kind: 'ask'; text: string }
  | { kind: 'accept'; target: NonNullable<ReturnType<typeof acceptTarget>> }

/**
 * What to do about one item the supervisor says needs the person. An
 * acceptance is the person's own (the pane's Accept, never Claude). `hexa loop
 * stage done` closes the loop it runs in: offered only in that ADR's own loop.
 * A shell comment the supervisor appends (`# under ADR-x`) is never part of the command.
 */
export function svAction(x: { adr: string; why: string; next: string }, loopAdr: string | null = null): SvAction {
  const next = x.next.replace(/\s+#.*$/, '').trim()
  const acc = acceptTarget(next)
  if (acc) return { kind: 'accept', target: acc }
  if (/^hexa loop stage done\b/.test(next) && x.adr && loopAdr !== x.adr)
    return {
      kind: 'ask',
      text: `The hexa supervisor says ${x.adr} needs me: ${plainWhy(x.why)}. Its next step is hexa loop stage done, in ${x.adr}'s own loop (its worktree), not this one. Do that step there, or tell me what you need from me.`,
    }
  if (/^hexa\s/.test(next) && !/[<>]/.test(next)) return { kind: 'run', argv: splitArgs(next) }
  return {
    kind: 'ask',
    text: `The hexa supervisor says ${x.adr} needs me: ${plainWhy(x.why)}.${next ? ` Its next step: ${next}.` : ''} Do that step for me, or tell me what you need from me.`,
  }
}

/** A supervisor reason as a person reads it: `run run-2026… (harden)` is "a harden run". */
export function plainWhy(why: string): string {
  return why.replace(/\brun run-[\w-]+ \(([^)]+)\)/g, 'a $1 run')
}

/** Programs a next step may name that are not hexa verbs: never run as `hexa <it>`. */
const NOT_HEXA = new Set(['git', 'cargo', 'npm', 'npx', 'pnpm', 'yarn', 'bun', 'deno', 'node', 'go', 'make', 'just', 'bash', 'sh', 'python', 'python3', 'pytest', 'uv', 'gh', 'claude', 'docker'])

/**
 * A command as the pane runs it. What the person types in the Run tab is a
 * hexa verb (`typed`); a command from hexa's output is run as written, so a
 * red gate `cargo test` never becomes `hexa cargo test`.
 */
export function asCommand(argv: readonly string[], typed = false): string[] {
  const a0 = argv[0] ?? ''
  if (a0 === 'hexa' || a0 === 'git') return [...argv]
  if (!typed && (NOT_HEXA.has(a0) || a0.includes('/'))) return [...argv]
  return ['hexa', ...argv]
}

/** Whether a command still holds a placeholder for someone to fill in, such as
 *  `--crate <dir>`: run as it stands, its words reach hexa as `'<dir>'`, or
 *  split as `'<crate' 'dir>'`. Such a command is never run; Claude fills it in. */
export function hasPlaceholder(argv: string[]): boolean {
  return !runnable(argv.join(' ')) || argv.some(a => a.startsWith('<') || a.endsWith('>'))
}

/**
 * Whether a command can be offered to run or copy as it stands: false when it
 * holds a `<placeholder>` such as `<crate dir>` (ADR-2612040806 §3). guide() and
 * every Overview action go through this one check.
 */
export function runnable(cmd: string): boolean {
  return !/<[^>]+>/.test(cmd)
}

/** What Claude is asked when a suggested command holds a placeholder. */
export function fillInText(argv: string[]): string {
  return fillInCmd(joinArgs(argv))
}

/** The same, for a command as hexa wrote it, placeholder and all. */
export function fillInCmd(cmd: string): string {
  return `hexa suggests \`${cmd}\`, which has a placeholder to fill in. Work out the right value from this project, run it, and tell me what it did.`
}

/** A guide action for a command: run or copy when it is runnable, else Claude is asked to fill it in. */
function cmdAction(kind: 'run' | 'copy', label: string, cmd: string): GuideAction {
  if (!runnable(cmd)) return { kind: 'ask', label: 'Ask Claude to fill it in', text: fillInCmd(cmd), cmd }
  return kind === 'run' ? { kind: 'run', label, argv: splitArgs(cmd) } : { kind: 'copy', label, cmd }
}

/** Any run or copy action left holding a placeholder becomes Claude's to fill in. */
function safeAction(a: GuideAction | null): GuideAction | null {
  if (!a) return a
  if (a.kind === 'run' && hasPlaceholder(a.argv)) return { kind: 'ask', label: 'Ask Claude to fill it in', text: fillInText(a.argv), cmd: a.argv.join(' ') }
  if (a.kind === 'copy' && !runnable(a.cmd)) return { kind: 'ask', label: 'Ask Claude to fill it in', text: fillInCmd(a.cmd), cmd: a.cmd }
  return a
}

/** The ADR an ask is about: the one it names, else the first ADR id its question opens with. */
export function askAdr(a: Ask): string | null {
  return a.adr || /^\s*(ADR-[0-9A-Za-z-]*\d)\b/.exec(a.question)?.[1] || null
}

/** A clock reading (ms) as the hour and minute it was, for the activity strip. */
export function clockTime(ms: number): string {
  const d = new Date(ms)
  return `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`
}

/** Something that happened, for the activity strip and the inbox's history (ADR-2612041155 §6). */
async function noteOutcome($: J, ok: boolean, text: string) {
  const at = await $.clock.now()
  await update($, inbox, list => [{ id: `${at}-o${list.length}`, at, kind: ok ? ('done' as const) : ('warn' as const), text, outcome: true }, ...list].slice(0, 50))
}

/** What one row's press came to: its result stays on the row (ADR-2612041155 §5). */
async function setOutcome($: J, row: string, o: Omit<RowOutcome, 'at' | 'fingerprint'>) {
  const at = await $.clock.now()
  const fp = fingerprint(await read($, snapshot))
  await update($, outcomes, m => ({ ...m, [row]: { ...o, at, fingerprint: fp } }))
}

/** The person answers an ask: hexa records it, and Claude is told, to carry it out. */
/**
 * Whether what an acceptance answer names still waits on the person: a spec
 * with no acceptance (or one changed since), an ADR still Proposed, here or in
 * the worktree that holds it. With `root`, where it is when not this checkout.
 */
async function stillWaits($: J, s: Snapshot, acc: { kind: 'spec' | 'adr'; id: string }): Promise<{ waits: boolean; root?: string }> {
  if (s.pending.some(p => p.kind === acc.kind && p.id === acc.id)) return { waits: true }
  if (acc.kind === 'spec') {
    try {
      const j = JSON.parse(await $.fs.read(`${s.project}/docs/specs/${acc.id}.json`))
      return { waits: !!j && !j.accepted }
    } catch {
      return { waits: false }
    }
  }
  const hit = await findAdr($, s, acc.id)
  if (!hit) return { waits: false }
  const body = await $.fs.read(hit.path).catch(() => '')
  return { waits: /^\*\*Status:\*\*\s*Proposed/im.test(body), ...(hit.root !== s.project ? { root: hit.root } : {}) }
}

/** An answer whose label asks to read first ("Open it to accept"): it opens the document, it does not accept. */
const OPENS = /^(open|read|show|review)\b/i

async function answerAsk($: J, a: Ask, o: AskOption, row?: string) {
  // An acceptance is the person's alone and never goes through Claude. Pressed,
  // it is recorded at once with the default reason, as the person, like every
  // Accept in the pane (ADR-2612041155 §5), and then the ask is answered. An
  // answer that says to open or read it opens the document instead, and an
  // edit to a sealed test always opens: it is confirmed against its diff.
  const acc = acceptTarget(o.command)
  const s0 = acc ? await read($, snapshot) : null
  const direct = acc && acc.kind !== 'amend' && !OPENS.test(o.label.trim()) && s0 ? await stillWaits($, s0, { kind: acc.kind, id: acc.id }) : null
  if (acc && acc.kind !== 'amend' && direct?.waits && row) {
    if (!s0?.person) {
      await setOutcome($, row, { cmd: '', state: 'refused', text: NO_PERSON })
      return
    }
    await setOutcome($, row, { cmd: '', state: 'running', text: '' })
    const r = await recordAcceptance($, { kind: acc.kind, id: acc.id, ...(direct.root ? { root: direct.root } : {}) }, acc.kind === 'adr' ? REASONS[0] : '')
    if (!r.ok) {
      // Refused: the ask stays open, with hexa's reason on the row that was pressed.
      await setOutcome($, row, { cmd: '', state: 'refused', text: r.text })
      return
    }
    await setOutcome($, row, { cmd: '', state: 'ok', text: r.text })
    await update($, outcomes, m => ({ ...m, [`acc-${acc.kind}-${acc.id}`]: m[row]! }))
    await run($, ['hexa', 'ask', 'answer', a.id, o.label], undefined, 8_000)
    await update($, snapshot, x => (x ? { ...x, asks: (x.asks ?? []).filter(y => y.id !== a.id) } : x))
    await answered($, a, o)
    await refresh($)
    return
  }
  if (acc) {
    await (acc.kind === 'spec' ? openSpec($, acc.id) : acc.kind === 'amend' ? openAmend($, acc.id, acc.file ?? '') : openAdr($, acc.id))
    // Accepted since the question was put: there is nothing to accept, so say so
    // where the Accept box would be, and close the question.
    const sn = await read($, snapshot)
    const opened = (await read($, view))?.detail
    if (acc.kind !== 'amend' && sn && opened && !opened.canAccept && !opened.body.startsWith('No file')) {
      await patchDetail($, { canAccept: false, settled: `${acc.kind === 'spec' ? 'This spec' : acc.id} is already accepted: there is nothing to accept. The question is closed.` })
      await run($, ['hexa', 'ask', 'answer', a.id, o.label], undefined, 8_000)
      await update($, snapshot, x => (x ? { ...x, asks: (x.asks ?? []).filter(y => y.id !== a.id) } : x))
      await answered($, a, o)
    }
    return
  }
  const r = await run($, ['hexa', 'ask', 'answer', a.id, o.label], undefined, 8_000)
  if (r?.exitCode !== 0) {
    $.ui.toast(`hexa did not take the answer${r?.stderr ? `: ${r.stderr.trim().split('\n')[0]}` : ''}`)
    return
  }
  await update($, snapshot, sn => (sn ? { ...sn, asks: (sn.asks ?? []).filter(x => x.id !== a.id) } : sn))
  await answered($, a, o)
  await askClaudeText($, answerText(a, o))
}

/** An answer taken: it stays in its lane and on the activity strip (ADR-2612041155 §6). */
async function answered($: J, a: Ask, o: AskOption) {
  const at = await $.clock.now()
  const question = a.question.replace(/^\s*ADR-[0-9A-Za-z-]*\d\s*:\s*/, '')
  await update($, answers, list => [{ id: a.id, adr: askAdr(a), question, choice: o.label, at }, ...list.filter(x => x.id !== a.id)].slice(0, 20))
  await noteOutcome($, true, `answered "${o.label}": ${question}`)
}

/** Hand Claude a request in words, as the person's own message. The tab stays where it is. */
async function askClaudeText($: J, text: string) {
  await setView($, { confirm: null })
  void Promise.resolve()
    .then(() => $.prompt.submit({ text, asUser: true }))
    .catch(() => $.ui.toast('Claude could not take it'))
  $.ui.toast('Sent to Claude')
}

/** Hand a hexa command to Claude in the chat: it runs there, in the terminal, and Claude reads what it prints. */
async function askClaude($: J, argv: string[]) {
  if (hasPlaceholder(argv)) return askClaudeText($, fillInText(argv))
  const cmd = joinArgs(argv)
  await setView($, { confirm: null })
  // Not awaited: while Claude is mid-turn the prompt waits for the turn to end,
  // and a press may not hold the pane past its 10s budget.
  void Promise.resolve()
    .then(() => $.prompt.submit({ text: `Run \`${cmd}\` and tell me what it did.`, asUser: true }))
    .catch(() => $.ui.toast(`Claude could not take it: ${cmd}`))
  $.ui.toast(`Sent to Claude: ${cmd}`)
}

/**
 * A press: it runs at once, and its result shows on the row that was pressed
 * (`row`); the tab never changes (ADR-2612041155 §5). Only an outward-facing
 * or discarding command asks to confirm, on that row.
 */
async function requestRun($: J, argv: string[], inClaude = false, row?: string, typed = false) {
  const cat = await read($, catalog)
  const full = asCommand(argv, typed)
  const blocked = blockedReason(full, await read($, snapshot), (await read($, runner)).refusals ?? [], await $.clock.now())
  const r = blocked ? { level: 'blocked' as const, why: blocked, confirm: false } : risk(full, cat)
  if (r.level === 'blocked' || r.confirm) {
    const desc = cat.find(x => x.verb === full.slice(1, 3).join(' ')) ?? cat.find(x => x.verb === full[1])
    await setView($, { confirm: { argv: full, risk: r, dryRun: !!desc?.dryRun && !full.includes('--dry-run'), inClaude, ...(row ? { at: row } : {}) } })
    return
  }
  if (inClaude) {
    await askClaude($, full)
    // The row says where its command went: Claude runs it in the chat.
    if (row && !hasPlaceholder(full)) await setOutcome($, row, { cmd: joinArgs(full), state: 'ok', text: 'sent to Claude' })
    return
  }
  await startRun($, full, row)
}

async function startRun($: J, argv: string[], row?: string) {
  const was = await read($, runner)
  if (was.running) {
    $.ui.toast(`Still running: ${was.cmd}. Stop it first.`)
    return
  }
  const s = await read($, snapshot)
  const cmd = joinArgs(argv)
  const startedAt = await $.clock.now()
  stopped = false
  await setView($, { confirm: null })
  await update($, runner, r => ({ ...r, cmd, lines: [], running: true, code: null, startedAt, endedAt: null, row }))
  if (row) await setOutcome($, row, { cmd, state: 'running', text: '' })

  void (async () => {
    let buf: string[] = []
    let tail = ''
    let last = startedAt
    const flush = async () => {
      if (!buf.length) return
      const add = buf
      buf = []
      await update($, runner, r => ({ ...r, lines: [...r.lines, ...add].slice(-MAX_LINES) }))
    }
    let code: number | null = null
    try {
      await learnSession($)
      const stream = $.process.spawn({ argv, cwd: s?.project || undefined, env: { ...hostEnv, HEXA_OUTPUT: 'text' } })
      current = stream
      for await (const chunk of stream) {
        const parts = toLines(tail + chunk.text)
        tail = parts.pop() ?? ''
        buf.push(...parts)
        const now = await $.clock.now()
        if (now - last > 250) {
          last = now
          await flush()
        }
      }
      const res = await stream.result.catch(() => null)
      code = stopped ? null : (res?.code ?? 1)
    } catch (err) {
      buf.push(`could not run: ${String((err as J)?.message ?? err)}`)
      code = stopped ? null : 127
    } finally {
      current = null
    }
    if (tail) buf.push(tail)
    if (stopped) buf.push('— stopped —')
    await flush()
    const endedAt = await $.clock.now()
    const secs = Math.round((endedAt - startedAt) / 1000)
    // hexa's verdict on this command, against the state it was given in.
    const fp = fingerprint(await read($, snapshot))
    const said = (await read($, runner)).lines
    const why = refusalReason(said)
    await update($, runner, r => {
      const others = (r.refusals ?? []).filter(x => x.cmd !== cmd)
      const refusals =
        code != null && code !== 0 ? [{ cmd, fingerprint: fp, why, at: endedAt }, ...others].slice(0, 20) : others
      return {
        ...r,
        running: false,
        code,
        endedAt,
        refusals,
        history: [{ cmd, code, at: endedAt, secs }, ...r.history].slice(0, 20),
      }
    })
    const shortCmd = cmd.replace(/^hexa /, '')
    const result = code === 0 ? (said.map(l => l.trim()).filter(Boolean).pop() ?? 'done') : code == null ? 'stopped' : why
    if (row) await setOutcome($, row, { cmd, state: code === 0 ? 'ok' : 'refused', text: result })
    await noteOutcome($, code === 0, code === 0 ? `${shortCmd}: ${result}` : `${shortCmd}: ${code == null ? 'stopped' : `refused: ${why}`}`)
    $.ui.toast(stopped ? `Stopped: ${cmd}` : code === 0 ? `Done: ${cmd}` : `Failed (exit ${code}): ${cmd}`)
    void refresh($)
  })()
}

async function stopRun($: J) {
  stopped = true
  try {
    await current?.return?.()
  } catch {
    // The child is gone either way.
  }
}

async function pickVerb($: J, verb: string) {
  await setView($, { cmdVerb: verb, confirm: null })
}

async function clearOutput($: J) {
  await update($, runner, r => (r.running ? r : { ...r, cmd: '', lines: [], code: null, endedAt: null }))
}

// ── wording ─────────────────────────────────────────────────────────────────

export function ago(secs: number | null): string {
  if (secs == null) return ''
  if (secs < 60) return `${secs}s`
  if (secs < 3600) return `${Math.floor(secs / 60)}m`
  if (secs < 86400) return `${Math.floor(secs / 3600)}h`
  return `${Math.floor(secs / 86400)}d`
}

/**
 * A path as a person reads it beside this project: `this checkout`, `./x`
 * inside it, `../x` beside it, `~/x` under home; anything else as given.
 */
/** A path with the home directory as `~`: /var/home/u/x and /home/u/x are ~/x. */
export function homePath(p: string): string {
  return p.replace(/\/+$/, '').replace(/^\/(?:var\/)?home\/[^/]+(?=\/|$)/, '~') || '/'
}

export function tidyPath(p: string, project: string): string {
  const path = p.replace(/\/+$/, '')
  if (project) {
    if (path === project) return 'this checkout'
    if (path.startsWith(`${project}/`)) return `./${path.slice(project.length + 1)}`
    const parent = project.replace(/\/[^/]+$/, '')
    if (parent && path.startsWith(`${parent}/`)) return `../${path.slice(parent.length + 1)}`
  }
  const home = path.match(/^\/(?:var\/)?home\/[^/]+/)
  return home ? `~${path.slice(home[0].length)}` : path
}

const short = tidyPath

/** Every absolute path inside a sentence, tidied. */
export function tidyText(text: string, project: string): string {
  return text.replace(/\/(?:[\w.@+-]+\/)+[\w.@+-]+/g, m => tidyPath(m, project))
}

/**
 * A `hexa finish` line split into its words and the path it names in
 * parentheses, so the path can sit on a line of its own.
 */
export function splitPath(text: string, project: string): { what: string; path: string | null } {
  const m = text.match(/^(.*?)\s*\((\/[^)]+)\)\s*$/)
  return m ? { what: tidyText(m[1] ?? '', project), path: tidyPath(m[2] ?? '', project) } : { what: tidyText(text, project), path: null }
}

/**
 * The guide: where the work stands in hexa's gate-first pipeline, and the one
 * thing to do now, whose it is, and why. hexa has many verbs; this picks one.
 */
/** The command in a hexa finish fix such as `land it: hexa dev worktree merge x --force`, if it names one. */
export function fixCommand(fix: string): string | null {
  const m = fix.match(/(?:^|:\s*)((?:hexa|git)\s+[^<>]+?)\s*$/)
  return m?.[1] ?? null
}

/**
 * hexa finish's open items, each with whose it is: yours to decide, another
 * session's to finish, or a chore any agent can run.
 */
export function blockers(s: Snapshot): Blocker[] {
  const mine = new Set((s.loop && !s.loopIsPrevious ? s.loop.checklist : []).map(c => c.title))
  const others = s.otherLoops.filter(l => l.alive)
  return s.finish.map(f => {
    const cmd = fixCommand(f.fix)
    const run = (label: string): GuideAction | null => (cmd && cmd.startsWith('hexa') ? { kind: 'run', label, argv: splitArgs(cmd) } : cmd ? { kind: 'copy', label, cmd } : null)
    const title = f.what.replace(/^\[.\]\s*\d+\s*/, '')
    switch (f.kind) {
      case 'unpushed':
        return { text: f.what, who: 'you', optional: true, why: 'Optional, whenever you choose: pushing publishes your commits, so no agent does it for you.', action: cmd ? { kind: 'copy', label: 'Copy git push', cmd } : null }
      case 'unlanded':
        return {
          text: f.what.replace(/\s*\(.*\)$/, ''),
          who: 'you',
          why: 'Land it on main (ask Claude: when a merge stops partway it leaves the branch\'s files staged in main to sort out), or drop the branch if it is superseded.',
          // Not a pane run: a merge that stops partway stages files in main, so Claude runs it and sorts that out.
          action: cmd ? { kind: 'copy', label: 'Copy the merge command', cmd } : null,
          more: [{ kind: 'run', label: 'Drop the branch', argv: ['hexa', 'dev', 'worktree', 'remove', (f.what.split(':')[0] ?? '').trim(), '--discard'] }],
        }
      case 'task':
        if (mine.has(title)) return { text: `Your loop: ${title}`, who: 'you', why: f.fix, action: null }
        return {
          text: `Another session's step: ${title}`,
          who: 'other',
          why: others.length
            ? `Session ${others.map(o => o.session.slice(0, 8)).join(', ')} is on ${others[0]?.adr}. It finishes this; wait for it.`
            : 'A session recorded this step and is gone. Resume it with hexa loop resume, or remove the step.',
          action: null,
        }
      case 'adr':
        return { text: f.what, who: others.length ? 'other' : 'agent', why: 'It closes last, once the work above is done.', action: null }
      case 'landed':
        return { text: f.what.replace(/\s*\(.*\)$/, ''), who: 'agent', why: 'Housekeeping: everything it holds is already on main, so removing it loses nothing.', action: run('Remove it') }
      case 'draft':
        // Discarding deletes notes someone wrote: the person decides, so it is copied, not run.
        return {
          text: f.what.split(':')[0] ?? f.what,
          who: 'you',
          why: 'Your call: turn one into a plan with hexa plan, or discard them all. Discarding deletes them.',
          action: cmd ? { kind: 'copy', label: 'Copy the discard command', cmd } : null,
        }
      case 'orientation':
        return {
          text: f.what.split(':')[0] ?? f.what,
          who: 'agent',
          why: /graph/.test(f.what)
            ? 'Housekeeping: hexa graph context and consumers answer about old code until it is rebuilt. Safe to run.'
            : 'Housekeeping: the hexa-written part of AGENTS.md is regenerated; your own notes in it are kept. Safe to run.',
          action: run(/graph/.test(f.what) ? 'Rebuild the graph' : 'Refresh it'),
        }
      default:
        return { text: f.what, who: 'agent', why: f.fix, action: run('Run the fix') }
    }
  })
}

export function guide(s: Snapshot, blocked: string | null = null): Guide {
  // The supervisor's jobs run in its own worktree: they cannot collide with work here.
  const busy = s.procs.find(p => !p.supervisor && !/^hexa supervise serve\b/.test(p.args))?.args.replace(/^.*?\bhexa /, 'hexa ')
  const treeError = s.tree?.findings.find(f => f.tone === 'error')
  const w = s.work
  const steps: GuideStep[] = []
  let now: Guide['now'] | null = null

  if (w) {
    const adrDone = ['accepted', 'completed'].includes(w.status)
    const built = !!s.board?.builtIds.includes(w.adr) || w.status === 'completed'
    const plan: { label: string; who: GuideStep['who']; done: boolean; now: Guide['now'] }[] = [
      {
        label: 'Accept the decision',
        who: 'you',
        done: adrDone,
        now: {
          text: `Read ${w.adr} and accept it if it is right.`,
          why: 'An ADR says what will be built and why. Accepting it is a person\'s call; an agent never makes it.',
          who: 'you',
          action: { kind: 'open', label: `Open ${w.adr}`, doc: 'adr', id: w.adr },
        },
      },
      {
        label: 'Draft the spec',
        who: 'agent',
        done: w.spec !== 'none',
        now: {
          text: `Turn the decision into scenarios: given, when, then.`,
          why: 'The spec is written from the ADR, never from code, so it can catch code that is wrong.',
          who: 'agent',
          action: { kind: 'run', label: 'Draft it', argv: ['hexa', 'spec', 'draft', w.adr] },
        },
      },
      {
        label: 'Accept the spec',
        who: 'you',
        done: w.spec === 'accepted' || w.spec === 'sealed',
        now: {
          text: `Read the ${w.scenarios} scenarios and accept them if they say what "correct" means.`,
          why: 'This is where the business logic is checked. Only a person accepts a spec.',
          who: 'you',
          action: { kind: 'open', label: 'Open the spec', doc: 'spec', id: w.adr },
        },
      },
      {
        label: 'Seal failing tests',
        who: 'agent',
        done: w.spec === 'sealed' && !w.pending,
        now:
          w.spec === 'sealed' && w.pending
            ? {
                // Some are sealed already: `spec tests` would replace that file, so the rest are written apart.
                text: `${w.pending} of ${w.scenarios} scenarios have no test yet. Write them in a new test file from those scenarios only, commit them failing, then bind and seal them.`,
                why: '`hexa spec tests` regenerates the sealed file, which is a new seal: the tests already sealed stay as they are.',
                who: 'agent',
                action: {
                  kind: 'ask',
                  label: 'Ask Claude to write them',
                  text: `${w.adr} has ${w.pending} scenarios with no test. Write them by hand in a new test file from the accepted scenarios only, commit them red with \`hexa do gate --expect-red --files <the new test file> -e '${s.loop?.gate && s.loop.gate !== 'none' ? s.loop.gate : '<the gate>'}' -m '<message>'\`, bind each scenario to its test with \`hexa spec red ${w.adr} <that red commit> --test S<n>=<file>::<test>\`, and seal with \`hexa spec seal ${w.adr}\`. Do not regenerate the sealed file.`,
                },
              }
            : (() => {
                const krate = crateOfGate(s.loop?.gate ?? '')
                return {
                  text: 'Generate one test per scenario. Every one must fail now, before the code exists.',
                  why: 'A test that passes before the code is written proves nothing. Once sealed, no one edits them.',
                  who: 'agent' as const,
                  action: krate
                    ? { kind: 'run' as const, label: 'Generate the tests', argv: ['hexa', 'spec', 'tests', w.adr, '--crate', krate] }
                    : cmdAction('copy', 'Copy the command', `hexa spec tests ${w.adr} --crate <crate>`),
                }
              })(),
      },
      {
        label: 'Build to the tests',
        who: 'agent',
        done: built,
        now: {
          text: 'Write the code until the sealed tests pass.',
          why: 'The tests decide when it is done, not the person or agent writing the code.',
          who: 'agent',
          action: { kind: 'run', label: 'Check the tests', argv: ['hexa', 'spec', 'verify', w.adr] },
        },
      },
      {
        label: 'Land and close',
        who: 'agent',
        done: w.status === 'completed',
        now: {
          text: 'Harden it, land it on main, and close the ADR.',
          why: 'Work counts when it is on main and the ADR records it as built. hexa loop stage done checks that everything is on main, runs the gate and sets the ADR Completed.',
          who: 'agent',
          action: /^hexa loop stage done\b/.test(s.next?.command ?? '')
            ? { kind: 'run', label: 'Close it: hexa loop stage done', argv: ['hexa', 'loop', 'stage', 'done'] }
            : { kind: 'tab', label: 'See what is open', tab: 'work' },
        },
      },
    ]
    // A completed ADR is done, every step of it: one decided before specs never had one to draft.
    const closed = w.status === 'completed'
    for (const p of plan) {
      if (closed) p.done = true
      const isNow = !p.done && !now
      if (isNow) now = p.now
      steps.push({ label: p.label, state: p.done ? 'done' : isNow ? 'now' : 'todo', who: p.who })
    }
  }

  // hexa status's next is one input: it never asks to seal a spec that is sealed with
  // nothing pending, whatever it says (ADR-2612040806 §2).
  const sealedNext = !!w && w.spec === 'sealed' && !w.pending && /^hexa\s+spec\s+tests\b/.test(s.next?.command ?? '')

  // What stands in the way comes before the pipeline's next step.
  if (treeError)
    now = {
      text: 'Sort out the working tree first.',
      why: `${treeError.text}. Every step that commits would trip on it. The Working tree section on the Work tab has the commands.`,
      who: 'you',
      action: null,
    }
  else if (s.pending.some(p => p.kind === 'amend')) {
    const p = s.pending.find(x => x.kind === 'amend')!
    now = {
      text: `Review the edit to a sealed test of ${p.id} and record it.`,
      why: `${p.file} changed after it was sealed. Nothing can commit it until a person reads the diff and records why; hexa cannot judge whether an edit weakened an assertion.`,
      who: 'you',
      action: { kind: 'tab', label: 'Review it', tab: 'inbox' },
    }
  } else if (busy && /hexa (spec|do|build|harden|loop|dev)\b/.test(busy))
    now = { text: `Wait: ${busy} is running.`, why: 'It may commit. Starting another change now can collide with it.', who: 'hexa', action: null }

  if (!now) {
    if (s.pending.length)
      now = {
        text: `${s.pending.length} decision${s.pending.length === 1 ? '' : 's'} wait for you.`,
        why: 'Accepting is a person\'s step; the work behind them waits until you do.',
        who: 'you',
        action: { kind: 'tab', label: 'Review them', tab: 'inbox' },
      }
    else if (s.next?.command && (blocked || /^hexa loop stage done\b/.test(s.next.command)) && s.finish.length) {
      // Yours first, then housekeeping, then other sessions'; pushing, being optional, last of yours.
      const rank = (b: Blocker) => (b.who === 'other' ? 3 : b.who === 'you' ? (b.optional ? 1 : 0) : 2)
      const bs = [...blockers(s)].sort((x, y) => rank(x) - rank(y))
      const needsYou = bs.filter(b => b.who === 'you' && !b.optional)
      const chores = bs.filter(b => b.who === 'agent')
      const allDone = steps.length > 0 && steps.every(st => st.state === 'done')
      now = needsYou.length
        ? {
            text: needsYou[0]!.text,
            why: needsYou[0]!.why,
            who: 'you',
            action: null,
          }
        : {
            text: `${allDone ? 'This work is done. ' : ''}Nothing here needs you.`,
            why: chores.length
              ? `${chores.length} housekeeping item${chores.length === 1 ? ' is' : 's are'} left: press its button, or ask Claude to clear ${chores.length === 1 ? 'it' : 'them'}. hexa closes the stage once nothing is open.`
              : 'Only optional steps are left.',
            who: chores.length ? 'agent' : 'you',
            action: null,
          }
      return { title: guideTitle(s), steps, blockers: bs.map(safeBlocker), now: { ...now!, action: safeAction(now!.action) } }
    } else if (s.next?.command && !sealedNext && s.next.kind === 'record-gate')
      // hexa can only guess the test command: the gate is chosen from the project, never run as written.
      now = {
        text: plainNext(s.next.text),
        why: 'A gate is the command that proves this change; hexa cannot know it, so it is chosen, not run as hexa wrote it.',
        who: 'agent',
        action: { kind: 'ask', label: 'Ask Claude to record the gate', text: `hexa says to record a gate (it suggests \`${s.next.command}\`). Work out the test command that proves this change in this project, record it with hexa loop gate, and tell me which command you chose.`, cmd: s.next.command },
      }
    else if (s.next?.command && !sealedNext)
      now = { text: plainNext(s.next.text), why: 'hexa status picks this as the next step.', who: 'agent', action: cmdAction('run', 'Run it', s.next.command) }
    else
      now = {
        text: 'Nothing is in flight.',
        why: 'Start a change with an ADR (a decision), or a small fix with a gate: hexa loop gate \'<test command>\'.',
        who: 'you',
        action: null,
      }
  }
  return { title: guideTitle(s), steps, blockers: [], now: { ...now!, action: safeAction(now!.action) } }
}

/** A blocker whose actions hold no placeholder to run or copy. */
function safeBlocker(b: Blocker): Blocker {
  return { ...b, action: safeAction(b.action), ...(b.more ? { more: b.more.map(m => safeAction(m)!) } : {}) }
}

function guideTitle(s: Snapshot): string {
  if (s.work) return `${s.work.adr}: ${s.work.title}`
  const l = s.loop
  if (l && !s.loopIsPrevious) return `A small change (no ADR) · stage ${l.stage}${l.gate ? ` · gate ${l.gate}` : ''}`
  return 'Nothing in the loop'
}

export const STAGES = ['design', 'decide', 'gate', 'build', 'harden', 'done'] as const

export function worktreeNote(w: Worktree, base: string): { text: string; tone: 'ok' | 'warn' | 'dim' } {
  if (w.isMain) return { text: 'you are here', tone: 'dim' }
  if (w.ahead == null || w.behind == null) return { text: 'distance unknown', tone: 'dim' }
  const dirty = w.dirty ? ` · ${w.dirty} uncommitted` : ''
  if (w.ahead === 0 && w.behind === 0) return { text: `same as ${base}${dirty}`, tone: 'ok' }
  if (w.ahead === 0)
    return { text: `${w.behind} behind ${base}, nothing of its own${dirty} → safe to remove`, tone: w.dirty ? 'warn' : 'dim' }
  const behind = w.behind ? `, ${w.behind} behind` : ''
  return {
    text: `${w.ahead} commit${w.ahead === 1 ? '' : 's'} not on ${base}${behind}${dirty}`,
    tone: w.behind > 50 ? 'warn' : 'ok',
  }
}

/** What each drift hexa adr board reports means, for the person. */
const DRIFT: Record<string, string> = {
  'status-behind-evidence': 'work is built from it, but its status has not caught up: if it is still Proposed, it needs your acceptance; if every part is built, close it from its loop with hexa loop stage done',
}

/**
 * hexa's next-step sentence without its bookkeeping: "ADR-1 (worktree /p/x): stage build: the gate is
 * recorded and no task is pending — move to harden" reads "The gate is recorded and no task is pending:
 * move to harden".
 */
export function plainNext(text: string): string {
  const t = text
    .replace(/^(ADR-\S+|none)\s*\(worktree [^)]*\):\s*/, '')
    .replace(/^stage \w+:\s*/, '')
    .replace(/session [0-9a-f-]{36}/, 'the last session')
    .replace(/\s+—\s+/, ': ')
  return t ? t[0]!.toUpperCase() + t.slice(1) : text
}

/** A command line with the project's own path written as `.`. */
export function tidyArgs(args: string, project: string): string {
  return project ? args.split(project.replace(/\/+$/, '')).join('.') : args
}

export function headline(s: Snapshot): string {
  const running = s.procs.length + s.runs.length
  if (running) {
    const first = tidyArgs(s.procs[0]?.args.replace(/^hexa /, '') ?? `${s.runs[0]?.verb} ${s.runs[0]?.target}`, s.project)
    return running === 1 ? `Running: ${first}` : `${running} hexa jobs running`
  }
  if (s.pending.length) return `${s.pending.length} waiting for your approval`
  if (s.loop && !s.loopIsPrevious) return `Working: ${s.loop.adr === 'none' ? 'no ADR' : s.loop.adr} · ${s.loop.stage}`
  if (s.loopIsPrevious) return 'Idle · last session left work to resume'
  return 'Idle'
}

const FEATURE_MARK: Record<string, string> = { proposed: '◇', accepted: '◐', building: '◐', completed: '●', retired: '×' }
const FILTERS: FeatureFilter[] = ['open', 'proposed', 'accepted', 'completed', 'all']
const FILTER_LABEL: Record<FeatureFilter, string> = {
  open: 'Not done',
  proposed: 'Proposed',
  accepted: 'Accepted',
  completed: 'Completed',
  all: 'All',
}

export function filterFeatures(list: Feature[], f: FeatureFilter): Feature[] {
  const kept = list.filter(x =>
    f === 'all' ? true : f === 'open' ? !['completed', 'retired'].includes(x.state) : x.state === f,
  )
  const rank: Record<string, number> = { proposed: 0, accepted: 1, completed: 2, retired: 3 }
  return [...kept].sort((a, b) => (rank[a.state] ?? 9) - (rank[b.state] ?? 9) || a.adr.localeCompare(b.adr))
}

/**
 * One option per feature. An ADR may declare several features, so the value is
 * the ADR id and the feature's place in the list (a Select's values are unique);
 * `adrOf` takes the id back out.
 */
export function featureOptions(list: Feature[], from = 0): { value: string; label: string }[] {
  return list.map((f, i) => ({
    value: `${f.adr}#${from + i}`,
    label: `${FEATURE_MARK[f.state] ?? '?'} ${f.feature}  · ${f.adr}${f.released ? ` · ${f.released}` : ''}`,
  }))
}

/** A Select holds 1 to 64 options: the list is shown a page at a time. */
export const SELECT_MAX = 64

export function pageOf<T>(list: T[], page: number, size: number): { items: T[]; page: number; pages: number; from: number } {
  const per = Math.max(1, Math.min(SELECT_MAX, size))
  const pages = Math.max(1, Math.ceil(list.length / per))
  const at = Math.min(Math.max(0, page), pages - 1)
  return { items: list.slice(at * per, at * per + per), page: at, pages, from: at * per }
}

export const adrOf = (value: string) => value.replace(/#\d+$/, '')

// ── hooks ───────────────────────────────────────────────────────────────────

export const register: Register = on => {
  // Everything at session start in one hook; the command is registered last,
  // because a throw there would skip what follows (mods docs, "interface").
  // ADR-2612030826 §3: setup installs the pane for every session on the
  // machine, so it opens itself and polls only where the folder is a hexa
  // project. Elsewhere it costs one file check and nothing after.
  on('session.start', async ($, e, next) => {
    // Nothing runs until this folder is known to be a hexa project: a read
    // still in flight from an earlier session must not run here.
    here = { cwd: e.cwd, isHexa: false, checking: true }
    const started = await next(e)
    await $.command.register({ name: 'hexa-panel', description: 'Open the hexa pane: state, approvals, features' })
    here = { cwd: e.cwd, isHexa: await isHexaProject($, e.cwd) }
    await update($, place, n => n + 1)
    if (!here.isHexa) return started
    await learnSession($)
    void $.ui.open({ id: PANE, title: TITLE })
    void refresh($)
    void loadCatalog($)
    $.clock.every(EVERY_MS, () => void (here?.isHexa ? refresh($) : undefined))
    return started
  })

  // /clear, /resume and /branch empty $.state but do not raise session.start
  // again: read hexa afresh so the pane is not blank until the next tick.
  on('classic.SessionStart', { source: ['clear', 'resume', 'fork'] }, async ($, e, next) => {
    if (here?.isHexa) {
      void refresh($)
      void loadCatalog($)
    }
    return next(e)
  }).catch(() => ({}))

  on('command.run', { command: 'hexa-panel' }, async $ => {
    // A look that said no is looked at again: it may have failed, or .hexa/ may be new.
    if (!here?.isHexa) {
      const saidNo = !!here
      const cwd = here?.cwd || (await $.session.cwd().catch(() => ''))
      here = { cwd, isHexa: !!cwd && (await isHexaProject($, cwd)) }
      await update($, place, n => n + 1)
      // The session started here and said no, so nothing polls yet: start it now.
      if (here.isHexa && saidNo) {
        await learnSession($)
        $.clock.every(EVERY_MS, () => void (here?.isHexa ? refresh($) : undefined))
      }
    }
    await $.ui.open({ id: PANE, title: TITLE, focus: true } as J)
    if (!here.isHexa) return { text: `${here.cwd || 'This folder'} is not a hexa project; the pane says how to start one.` }
    await Promise.all([refresh($), loadCatalog($)])
    return { text: 'hexa pane opened with the keyboard: 1–4 switch tabs, Esc returns to the prompt.' }
  })

  // A shell command can change everything the pane shows: refresh after it.
  on('tool.call', { tool: 'Bash' }, async ($, e, next) => {
    const ran = await next(e)
    if (here?.isHexa) void refresh($)
    return ran
  })

  on('ui.render', { component: 'Pane', requestId: PANE }, async ($, e) => {
    const { Box, Text, Button, Progress, Select, Code, Markdown, Input, Raster } = $.ui.resolve(e) as J
    await read($, place)
    if (here && !here.isHexa && !here.checking)
      return <Text wrap="wrap">{`${here.cwd || 'This folder'} is not a hexa project: there is no .hexa/ here. Run hexa init in it to start one, then /hexa-panel again.`}</Text>
    const s = await read($, snapshot)
    const v = await read($, view)
    const notes = await read($, inbox)
    const rn = await read($, runner)
    const ru = (await read($, releaseUi)) ?? { deferring: null, choosing: false }
    const verbs = await read($, catalog)
    const outs = (await read($, outcomes)) ?? {}
    const taken = (await read($, answers)) ?? []
    if (!s) return <Text dimColor>Reading hexa state…</Text>

    const width = Math.max(24, (e as J).props?.bodyColumns ?? 48)
    const rows = Math.max(10, (e as J).props?.scroll?.bodyRows ?? (e as J).viewport?.rows ?? 30)
    const now = Math.floor((await $.clock.now()) / 1000)
    const fresh = Math.max(0, now - Math.floor(s.at / 1000))
    const base = s.worktrees[0]?.branch || 'main'
    const rule = '─'.repeat(Math.min(width, 60))
    // The Inbox counts only what failed since it was last open: history is not a to-do.
    const unread = notes.filter(n => n.at > v.inboxSeenAt && n.kind === 'warn').length
    const fp = fingerprint(s)

    const Section = ({ title, note, children }: { title: string; note?: string; children?: J }) => (
      <Box flexDirection="column" marginTop={1}>
        <Text>
          <Text bold>{title.toUpperCase()}</Text>
          {note ? <Text dimColor>{`  ${note}`}</Text> : null}
        </Text>
        <Box flexDirection="column" paddingLeft={1}>{children}</Box>
      </Box>
    )

    const nowMs = now * 1000
    // The guide, once per draw: the one next step (ADR-2612040806 §2).
    const topGuide = guide(s, s.next?.command ? blockedReason(splitArgs(s.next.command), s, rn.refusals ?? [], nowMs) : null)

    // A Confirm, on the row whose button asked for it (ADR-2612041155 §5): only outward-facing and discarding commands.
    const ConfirmRow = ({ c }: { c: NonNullable<View['confirm']> }) => (
      <Box flexDirection="column">
        <Text color={c.risk.level === 'blocked' || c.risk.level === 'outward' ? 'error' : 'warning'} wrap="wrap">
          {c.risk.level === 'blocked' ? `⊘ ${joinArgs(c.argv)}: ${c.risk.why}` : `${joinArgs(c.argv)}: ${c.risk.why}`}
        </Text>
        <Box flexDirection="row" gap={1}>
          {c.risk.level !== 'blocked' && (
            <Button key="confirm-run" label={c.inClaude ? 'Confirm: send to Claude' : 'Confirm'} variant="primary" onPress={() => (c.inClaude ? askClaude($, c.argv) : startRun($, c.argv, c.at))} />
          )}
          <Button key="confirm-cancel" label="Cancel" onPress={() => setView($, { confirm: null })} />
        </Box>
      </Box>
    )

    /** Whether a row's press is still going: a run the runner holds, or an acceptance recording. */
    const rowRunning = (k: string) => {
      const o = outs[k]
      if (o?.state !== 'running') return false
      return rn.running ? rn.row === k : nowMs - o.at < 60_000
    }
    const RECENT_MS = 10 * 60_000

    // A button that runs one command at once. Its row shows ◌ running…, then ✓ what
    // happened, or ✗ hexa's refusal, which stays until the state changes (ADR-2612041155 §5).
    const RunAction = (p: { k: string; label: string; argv: string[]; hotkey?: string; variant?: 'primary' | 'secondary'; plain?: boolean; dimColor?: boolean; inClaude?: boolean }) => {
      if (hasPlaceholder(p.argv))
        return <Button key={p.k} label="Ask Claude to fill it in" hotkey={p.hotkey} variant={p.variant} plain={p.plain ? true : undefined} dimColor={p.dimColor} onPress={() => askClaudeText($, fillInText(p.argv))} />
      if (rowRunning(p.k)) return <Text color="suggestion" wrap="truncate-end">{`◌ running… ${p.label}`}</Text>
      const o = outs[p.k]
      const why = blockedReason(p.argv, s, rn.refusals ?? [], nowMs)
      if (o?.state === 'refused' && o.fingerprint === fp) return <Text color="error" wrap="wrap">{`✗ ${p.label}: ${why ?? o.text}`}</Text>
      if (v.confirm && v.confirm.at === p.k) return <ConfirmRow c={v.confirm} />
      if (why) return <Text dimColor wrap="wrap">{`⊘ ${p.label}: ${why}`}</Text>
      const button = <Button key={p.k} label={p.label} hotkey={p.hotkey} variant={p.variant} plain={p.plain ? true : undefined} dimColor={p.dimColor} onPress={() => requestRun($, p.argv, !!p.inClaude, p.k)} />
      return o?.state === 'ok' && nowMs - o.at < RECENT_MS ? (
        <Box flexDirection="row" gap={1}>
          {button}
          <Text color="success" wrap="truncate-end">{`✓ ${o.text}`}</Text>
        </Box>
      ) : (
        button
      )
    }

    // ── the tab bar, under the header (ADR-2612041155 §7): Road, Work, Run, Inbox
    const tabs: { id: Tab; label: string; key: string }[] = [
      { id: 'overview', label: 'Road', key: '1' },
      { id: 'work', label: 'Work', key: '2' },
      { id: 'run', label: rn.running ? 'Run ●' : 'Run', key: '3' },
      { id: 'inbox', label: `Inbox${unread ? ` (${unread} failed)` : ''}`, key: '4' },
    ]
    // The health header (ADR-2612041155 §1): first on every view.
    // The same state as a web page (ADR-2612051106 §6): the button runs `hexa panel open`.
    const opened = outs[OPEN_ROW]
    const head = (
      <Box flexDirection="column">
        {header(s, width).map((line, i) => (
          <Text key={`header-${i}`} bold wrap="truncate-end">{line}</Text>
        ))}
        <Box flexDirection="row" gap={1}>
          <Button key="open-browser" label="Open in browser" plain dimColor onPress={() => openInBrowser($)} />
          {opened && nowMs - opened.at < 10 * 60_000 ? (
            <Text key="open-browser-result" color={opened.state === 'refused' ? 'error' : undefined} dimColor={opened.state !== 'refused'} wrap="truncate-end">
              {opened.state === 'running' ? '◌ opening…' : `${opened.state === 'ok' ? '✓' : '✗'} ${opened.text}`}
            </Text>
          ) : null}
        </Box>
      </Box>
    )
    const tabBar = (
      <Box flexDirection="column">
        <Box flexDirection="row" gap={1} flexWrap="wrap">
          {tabs.map(t => (
            <Button
              key={`tab-${t.id}`}
              label={t.label}
              hotkey={t.key}
              variant={v.tab === t.id ? 'primary' : 'secondary'}
              dimColor={v.tab !== t.id}
              onPress={() => openTab($, t.id)}
            />
          ))}
        </Box>
        <Text dimColor>{rule}</Text>
      </Box>
    )

    // One line: the binary, how fresh the reading is, and the folder it reads.
    // The version is in the header: the footer says which build, how fresh, where, and holds refresh.
    const footer = (
      <Box flexDirection="row" gap={1} marginTop={1}>
        <Text dimColor wrap="truncate-end">
          {`${s.hexa?.commit ? `@ ${s.hexa.commit}${s.hexa.dirty ? ' (dirty)' : ''} · ` : ''}updated ${ago(fresh)} ago${s.project ? ` · ${homePath(s.project)}` : ''}`}
        </Text>
        <Button key="refresh" label="r refresh" hotkey="r" plain dimColor onPress={() => refresh($)} />
      </Box>
    )

    // ── the activity strip (ADR-2612041155 §6): the last three outcomes, each with its time
    // Only what came of the person's own acts and the work's results: accepts, answers, runs, commits, built.
    const done = notes.filter(n => n.outcome).slice(0, 3)
    // Its lines sit in the pane's own column, not a box of their own: history, never a lane.
    const strip = done.length
      ? [
          <Text key="act-rule" dimColor>{rule}</Text>,
          <Text key="act-head" dimColor>ACTIVITY</Text>,
          ...done.map(n => (
            <Text key={`act-${n.id}`} wrap="truncate-end">
              <Text color={n.kind === 'warn' ? 'error' : 'success'}>{n.kind === 'warn' ? '✗ ' : '✓ '}</Text>
              {n.text}
              <Text dimColor>{`  ${clockTime(n.at)}`}</Text>
            </Text>
          )),
        ]
      : null

    // ── a document opened from a lane, a need or the features
    if (v.detail) {
      const d = v.detail
      const lines = d.body.split('\n')
      const room = Math.max(6, rows - (d.canAccept ? 16 : 10))
      return (
        <Box flexDirection="column">
          {head}
          {tabBar}
          <Box flexDirection="row" gap={1}>
            <Button key="back" label="← Back" hotkey="b" onPress={() => setView($, { detail: null })} />
            <Text bold wrap="truncate-end">{`${d.kind === 'spec' ? 'Spec' : d.kind === 'amend' ? 'Sealed test of' : 'ADR'} ${d.id}`}</Text>
          </Box>
          <Text dimColor wrap="truncate-end">{d.title}</Text>
          {d.settled && <Text color="success" wrap="wrap">{`✓ ${d.settled}`}</Text>}
          {d.uncommitted && d.kind !== 'amend' && (
            <Box flexDirection="column" marginTop={1}>
              <Text color="warning" wrap="wrap">
                {d.canAccept
                  ? 'This file has changes no commit holds yet, and hexa accepts only what a commit holds. Commit it first; nothing else is committed.'
                  : 'This file has changes no commit holds yet.'}
              </Text>
              <Button
                key="commit-record"
                label="commit this file"
                variant={d.canAccept ? 'primary' : 'secondary'}
                onPress={async () => {
                  const path = await recordPath($, d)
                  const failed = path ? await commitRecord($, path, `${d.kind === 'spec' ? 'spec' : 'adr'}: ${d.id} ${d.canAccept ? 'draft' : 'record'}`) : 'no file'
                  $.ui.toast(failed ? `Not committed: ${failed}` : `Committed ${path}`)
                  await refresh($)
                }}
              />
            </Box>
          )}
          {d.canAccept && (
            <Box flexDirection="column" marginTop={1} borderStyle="round" borderColor="permission" paddingX={1}>
              <Text bold color="permission">{d.kind === 'spec' ? 'Accept this spec' : d.kind === 'amend' ? 'Record this edit to a sealed test' : 'Accept this decision'}</Text>
              {d.step === 'reason' && (
                <Box flexDirection="column">
                  <Text dimColor wrap="wrap">
                    {d.kind === 'spec'
                      ? 'Accepting says the scenarios above state the behaviour you want. Sealed tests are generated from them next.'
                      : d.kind === 'amend'
                        ? 'A sealed test changes only when a person has read the diff above and says why. hexa cannot tell whether an edit weakened an assertion: you are the review. Type a reason and press Enter, or press one below.'
                        : 'hexa records your name and a one-line reason under the ADR\'s status. Type one and press Enter, or press one below.'}
                  </Text>
                  {d.kind !== 'spec' && (
                    <Input
                      key="rationale"
                      label="Reason"
                      placeholder="why this decision is right"
                      submitLabel="accept"
                      autoFocus
                      onInput={(text: string) => setRationale($, text)}
                      onSubmit={(text: string) => askAccept($, d, text)}
                    />
                  )}
                  {d.kind !== 'spec' && (
                    // Buttons reach the pane on every surface; a field's text may not.
                    <Box flexDirection="column" marginTop={1}>
                      <Text dimColor>or press a reason:</Text>
                      {(d.kind === 'amend' ? AMEND_REASONS : REASONS).map((reason, i) => (
                        <Button key={`reason-${i}`} label={reason} hotkey={String(i + 7)} plain onPress={() => askAccept($, d, reason)} />
                      ))}
                    </Box>
                  )}
                  {/* The row below already says how to name a person: never twice. */}
                  {d.message && d.message !== NO_PERSON && <Text color="warning" wrap="wrap">{d.message}</Text>}
                  <Box flexDirection="row" gap={1} marginTop={1}>
                    {d.kind === 'spec' ? (
                      s.person
                        ? <Button key="accept" label={`Accept as ${s.person}`} variant="primary" onPress={() => askAccept($, d)} />
                        : <Text color="warning" wrap="wrap">{NO_PERSON}</Text>
                    ) : (
                      // The field's text reaches the pane on Enter; a button press cannot read it.
                      <Text color={s.person ? 'permission' : 'warning'} wrap="wrap">{s.person ? `Enter in the field accepts as ${s.person}` : NO_PERSON}</Text>
                    )}
                    <Button key="cancel" label="Not now" onPress={() => setView($, { detail: null })} />
                  </Box>
                </Box>
              )}
              {d.step === 'running' && <Text color="suggestion">◌ recording with hexa…</Text>}
            </Box>
          )}
          {/* The document after the box: its wrapped lines can outgrow the pane, and the box must stay on screen. */}
          <Box flexDirection="column" marginTop={1}>
            {d.kind !== 'adr' && !d.markdown ? (
              <Code source={lines.slice(0, room).join('\n')} wrap="truncate-end" />
            ) : (
              <Markdown text={lines.slice(0, room).join('\n')} />
            )}
            {lines.length > room && <Text dimColor>{`… ${lines.length - room} more lines in the file`}</Text>}
          </Box>
          {footer}
        </Box>
      )
    }

    const g = s.git
    const l = s.loop
    const b = s.board
    const asks = s.asks ?? []
    const sv = s.supervisor

    // ── the one next step (ADR-2612041155 §4): ▶ Now, once, in the lane it concerns or under the gauge
    const nowLine = () => {
      const n = topGuide.now
      const a = n.action
      const tone = n.who === 'you' ? 'permission' : 'suggestion'
      return (
        <Box key="now" flexDirection="column" marginTop={1}>
          <Text wrap="wrap">
            <Text color={tone}>{'▶ '}</Text>
            <Text bold color={tone}>{`Now (${n.who}):`}</Text>
            {` ${n.text}`}
          </Text>
          {a && (
            <Box flexDirection="row" gap={1} paddingLeft={2}>
              {a.kind === 'run' ? (
                <RunAction k="guide-act" label={n.who === 'you' ? a.label : `Ask Claude: ${a.label}`} variant="primary" argv={a.argv} inClaude={n.who !== 'you'} />
              ) : a.kind === 'open' ? (
                <Button key="guide-act" label={a.label} variant="primary" onPress={() => (a.doc === 'adr' ? openAdr($, a.id) : openSpec($, a.id))} />
              ) : a.kind === 'tab' ? (
                <Button key="guide-act" label={a.label} variant="primary" onPress={() => openTab($, a.tab)} />
              ) : a.kind === 'ask' ? (
                <Box flexDirection="row" gap={1}>
                  <Button key="guide-act" label={a.label} variant="primary" onPress={() => askClaudeText($, a.text)} />
                  {/* What Claude is asked to fill in: never a command to run or copy. */}
                  {a.cmd ? <Text dimColor wrap="truncate-end">{a.cmd}</Text> : null}
                </Box>
              ) : (
                <Box flexDirection="row" gap={1}>
                  <Button key="guide-ask" label="Ask Claude to run it" variant="primary" onPress={() => askClaude($, splitArgs(a.cmd))} />
                  <Button key="guide-act" label={a.label} plain dimColor onPress={(p: J) => copy($, a.cmd, p.surface)} />
                </Box>
              )}
            </Box>
          )}
        </Box>
      )
    }

    /** One need, set apart: a rounded border, a title line, at most one line of detail, a row of buttons. */
    const Card = ({ k, tone = 'permission', children }: { k: string; tone?: string; children?: J }) => (
      <Box key={k} flexDirection="column" borderStyle="round" borderColor={tone} borderDimColor paddingX={1}>
        {children}
      </Box>
    )

    /** The ADR's title, from whatever names it: the release, the board, the features, a pending acceptance. */
    const adrTitle = (id: string): string | null =>
      s.release?.open.find(x => x.adr === id)?.title ||
      s.release?.done.find(x => x.adr === id)?.title ||
      s.startable?.adrs.find(x => x.adr === id)?.title ||
      s.board?.titles?.[id] ||
      s.features.find(f => f.adr === id)?.feature ||
      s.pending.find(x => x.id === id && x.kind === 'adr')?.title ||
      null
    const asked = askedAcceptances(s.asks ?? [])
    /** A pending acceptance an ask already offers is that ask's card. */
    const ownCard = (p: Pending) => !asked.has(`${p.kind}:${p.id}`)

    // An acceptance waiting on the person: one press with the default reason, or read it first (ADR-2612041155 §5).
    const acceptRow = (p: Pending) => {
      const k = `acc-${p.kind}-${p.id}`
      const o = outs[k]
      const what = p.kind === 'amend' ? `a sealed test of ${p.id} was edited: ${p.file ?? ''}` : p.kind === 'spec' ? `the spec of ${p.id} waits for you${p.scenarios ? ` (${p.scenarios} scenarios)` : ''}` : `${p.id} is proposed: ${p.title}`
      return (
        <Card k={`need-${p.kind}-${p.id}`}>
          <Text color="permission" wrap="truncate-end">{`◆ ${what}`}</Text>
          {p.kind === 'amend' ? (
            <Button key={`review-amend-${p.id}`} label="Review the edit" variant="primary" onPress={() => openAmend($, p.id, p.file ?? '')} />
          ) : rowRunning(k) ? (
            <Text color="suggestion">◌ running… accepting</Text>
          ) : o?.state === 'refused' && o.fingerprint === fp ? (
            // The refusal stays on the row until the state changes; the document can still be read.
            <Box flexDirection="column">
              <Text color="error" wrap="wrap">{`✗ ${o.text}`}</Text>
              <Button key={`review-${p.kind}-${p.id}`} label="Read it first" plain dimColor onPress={() => (p.kind === 'spec' ? openSpec($, p.id) : openAdr($, p.id))} />
            </Box>
          ) : (
            <Box flexDirection="row" gap={1}>
              <Button key={k} label={p.kind === 'spec' ? 'Accept the spec' : `Accept ${p.id}`} variant="primary" onPress={() => acceptNow($, p, k)} />
              <Button key={`review-${p.kind}-${p.id}`} label="Read it first" plain dimColor onPress={() => (p.kind === 'spec' ? openSpec($, p.id) : openAdr($, p.id))} />
            </Box>
          )}
        </Card>
      )
    }

    // An ask, with a button per answer; a pressed answer's result shows on the ask (ADR-2612041155 §5).
    // An ask as a card: a one-line title (in its lane, the question's first clause; elsewhere the
    // ADR it is about and its title), one dim line of the rest, the answers on one row, and the
    // whole question behind "details".
    const askRow = (a: Ask, inLane = false) => {
      const keys = a.options.map((_, j) => `ask-${a.id}-${j}`)
      const busy = keys.find(k => rowRunning(k))
      const said = keys.map(k => outs[k]).find(oc => oc && oc.state === 'refused' && nowMs - oc.at < RECENT_MS)
      const id = askAdr(a)
      const q = a.question.replace(/^\s*ADR-[0-9A-Za-z-]*\d\s*:\s*/, '').trim()
      const clause = firstClause(q)
      const named = id && !inLane ? adrTitle(id) : null
      const title = named ? `${id}: ${named}` : clause
      const rest = named ? q : q.slice(q.toLowerCase().indexOf(clause.slice(1).toLowerCase()) + clause.length).replace(/^[\s.?!:;(—–-]+/, '')
      const open = !!v.details?.[a.id]
      return (
        <Card k={`ask-${a.id}`}>
          <Text color="permission" wrap="truncate-end">{`◆ ${title}`}</Text>
          {open ? <Text wrap="wrap">{a.question}</Text> : rest ? <Text dimColor wrap="truncate-end">{rest}</Text> : null}
          {busy ? (
            <Text color="suggestion">◌ running… accepting</Text>
          ) : (
            <Box flexDirection="row" gap={1} flexWrap="wrap">
              {a.options.map((o, j) => (
                <Button key={keys[j]} label={o.label} variant={j === 0 ? 'primary' : 'secondary'} onPress={() => answerAsk($, a, o, keys[j])} />
              ))}
              <Button key={`details-${a.id}`} label={open ? 'details ▾' : 'details ▸'} plain dimColor onPress={() => setView($, { details: { ...(v.details ?? {}), [a.id]: !open } })} />
            </Box>
          )}
          {said && !busy && <Text color="error" wrap="wrap">{`✗ ${said.text}`}</Text>}
        </Card>
      )
    }

    /** What to press for one supervisor item: the pane's Accept, a read run here, or a request to Claude named by its verb. */
    const svButtons = (k: string, x: { adr: string; why: string; next: string; kind?: string }) => {
      const act = svAction(x, l && !s.loopIsPrevious ? l.adr : null)
      const next = x.next.replace(/\s+#.*$/, '').trim()
      if (act.kind === 'accept') {
        const t = act.target
        if (t.kind === 'amend') return <Button key={`${k}-acc`} label="Review the edit" variant="primary" onPress={() => openAmend($, t.id, t.file ?? '')} />
        return (
          <Box flexDirection="row" gap={1}>
            {/* One press with the default reason; recording an acceptance is the person's, never Claude's. */}
            <Button key={`${k}-acc`} label={t.kind === 'spec' ? `Accept the spec of ${t.id}` : `Accept ${t.id}`} variant="primary" onPress={() => acceptNow($, { kind: t.kind, id: t.id, title: '', scenarios: null }, `acc-${t.kind}-${t.id}`)} />
            <Button key={`${k}-read`} label="Read it first" plain dimColor onPress={() => (t.kind === 'spec' ? openSpec($, t.id) : openAdr($, t.id))} />
          </Box>
        )
      }
      if (act.kind === 'run') {
        const here = risk(act.argv).level === 'read'
        return (
          <Box flexDirection="row" gap={1}>
            <RunAction k={k} label={here ? joinArgs(act.argv) : `Ask Claude: ${joinArgs(act.argv).replace(/^hexa /, '')}`} plain argv={act.argv} inClaude={!here} />
          </Box>
        )
      }
      return (
        <Box flexDirection="row" gap={1}>
          <Button key={`sv-ask-${k}`} label="Ask Claude to do it" plain onPress={() => askClaudeText($, act.text)} />
          {next ? <Text dimColor wrap="truncate-end">{`→ ${next}`}</Text> : null}
        </Box>
      )
    }

    /** A supervisor item: a report that only reads is information (·), anything else needs the person (◆). */
    const svIsInfo = (x: { next: string; kind?: string }) => {
      const a = svAction({ adr: '', why: '', next: x.next })
      return x.kind === 'report' && a.kind === 'run' && risk(a.argv).level === 'read'
    }
    const svRow = (k: string, x: { adr: string; why: string; next: string; kind?: string }) => (
      <Card k={k} tone={svIsInfo(x) ? 'subtle' : 'permission'}>
        <Text color={svIsInfo(x) ? undefined : 'permission'} wrap="truncate-end">{`${svIsInfo(x) ? '·' : '◆'} ${plainWhy(x.why)}`}</Text>
        {svButtons(k, x)}
      </Card>
    )
    /** A row key from what the row is about, so a press's result never lands on another row. */
    const svKey = (x: { adr: string; why: string }) => `sv-${x.adr || 'none'}-${x.why.replace(/[^\w]+/g, '-').slice(0, 60)}`

    // ── each ADR in the release on its own lane (ADR-2612041155 §3)
    const r = s.release ?? null
    const idRe = (id: string) => new RegExp(`(^|[^\\w-])${id.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}(?![\\w-])`)
    const ids = (r?.open ?? []).map(o => o.adr)
    const owner = (text: string) => ids.find(id => idRe(id).test(text)) ?? null
    const laneOfAsk = (a: Ask) => {
      const id = askAdr(a)
      return id && ids.includes(id) ? id : null
    }
    const svItems = sv?.forYou ?? []
    const lanes = (r?.open ?? []).map((o, at) => {
      const pend = s.pending.filter(p => p.id === o.adr && ownCard(p))
      const qs = asks.filter(a => laneOfAsk(a) === o.adr)
      const svs = svItems.filter(x => x.adr === o.adr)
      const procs = s.procs.filter(p => owner(p.args) === o.adr)
      const tasks = s.tasks.filter(t => owner(`${t.name} ${t.leases.join(' ')}`) === o.adr)
      const isLoop = !!l && l.adr === o.adr
      const waiting = pend.length > 0 || qs.length > 0 || svs.length > 0 || cell(o.missing, 3).you
      const rank = waiting ? 0 : isLoop ? 1 : procs.length || tasks.length ? 2 : 3
      return { o, at, pend, qs, svs, procs, tasks, isLoop, waiting, rank }
    })
    lanes.sort((x, y) => x.rank - y.rank || x.at - y.at)
    const treeError = s.tree?.findings.some(f => f.tone === 'error')
    const amend = s.pending.find(p => p.kind === 'amend')
    const nowAdr = (() => {
      if (treeError) return null
      if (amend) return amend.id
      if (s.work && (topGuide.steps.some(x => x.state === 'now') || topGuide.now.who === 'hexa')) return s.work.adr
      const a = topGuide.now.action
      const said = `${topGuide.now.text} ${a?.kind === 'run' ? a.argv.join(' ') : a?.kind === 'copy' ? a.cmd : a?.kind === 'ask' ? (a.cmd ?? '') : ''}`
      return /\b(ADR-[0-9A-Za-z-]*\d)\b/.exec(said)?.[1] ?? null
    })()
    const nowIn = nowAdr && ids.includes(nowAdr) ? nowAdr : null

    const STEP_MARK = { done: '●', you: '◆', part: '◐', todo: '○' } as const
    const pips = (o: ReleaseItem) => {
      const st = releaseSteps(o.missing)
      const pr = o.progress
      const you = (name: string) => (name === 'accepted' ? o.missing.some(m => /^not accepted|^status is/.test(m)) : name === 'spec accepted' ? o.missing.some(m => /^spec /.test(m)) : false)
      const names: Record<string, string> = {
        accepted: 'accepted',
        spec: 'spec',
        'spec accepted': 'spec ok',
        tests: pr && pr.scenarios ? `tests ${pr.tested}/${pr.scenarios}` : 'tests',
        built: pr && pr.builtTotal ? `built ${pr.builtDone}/${pr.builtTotal}` : 'built',
      }
      return st.map((x, i) => {
        const part = (x.step === 'tests' && pr && pr.tested > 0) || (x.step === 'built' && pr && pr.builtDone > 0)
        const mark = x.done ? 'done' : you(x.step) ? 'you' : part ? 'part' : 'todo'
        return { text: `${i ? '  ' : ''}${STEP_MARK[mark]} ${names[x.step] ?? x.step}`, mark }
      })
    }

    const checklist = (lp: Loop) => {
      const doneN = lp.checklist.filter(c => c.status === 'done').length
      const total = lp.checklist.length
      const cells = Math.min(10, total)
      const filled = total ? Math.round((doneN / total) * cells) : 0
      const doing = lp.checklist.find(c => c.status === 'doing')
      const open = lp.checklist.filter(c => c.status !== 'done')
      const doneSteps = lp.checklist.filter(c => c.status === 'done')
      const OPEN_MAX = 5
      return (
        <Box flexDirection="column">
          <Text dimColor wrap="truncate-end">{`${s.loopIsPrevious ? "last session's checklist" : 'checklist'} ${'▰'.repeat(filled)}${'▱'.repeat(cells - filled)} ${doneN}/${total}`}</Text>
          {open.slice(0, OPEN_MAX).map(c => (
            <Box key={`step-${c.n}`} flexDirection="row" gap={1}>
              <Text wrap="truncate-end" color={c.status === 'doing' ? 'suggestion' : c.status === 'waiting' ? 'warning' : undefined} dimColor={c.status === 'todo'} bold={c.status === 'doing'}>
                {`${c.status === 'doing' ? '◐' : c.status === 'waiting' ? '~' : '○'} ${c.title}${c.status === 'waiting' ? ` · waiting on ${c.waitingOn ?? 'something outside the session'}` : ''}`}
              </Text>
              {c.status === 'doing' && !s.loopIsPrevious && (
                <RunAction k={`task-done-${c.n}`} label={c.closeout === 'close' ? doneLabel(c, lp.adr) : '▸ mark done'} plain dimColor argv={doneArgv(c)} />
              )}
            </Box>
          ))}
          {open.length > OPEN_MAX && <Button key="steps-more" label={`+${open.length - OPEN_MAX} more ▸ Work`} plain dimColor onPress={() => openTab($, 'work')} />}
          {/* Every title stays in the line; the terminal cuts it at the edge. */}
          {doneSteps.length > 0 && <Text color="success" dimColor wrap="truncate-end">{`✓ ${doneSteps.length} done: ${doneSteps.map(c => c.title).join(' · ')}`}</Text>}
          {s.loopIsPrevious && <RunAction k="resume" label="Resume it in this session" argv={['hexa', 'loop', 'resume']} />}
        </Box>
      )
    }

    const procLine = (p: Proc) => {
      const [verb, ...rest] = p.args.replace(/^hexa /, '').split(' ')
      return (
        <Text key={`proc-${p.pid}`} wrap="truncate-end">
          <Text color="suggestion">● </Text>
          <Text bold>{verb}</Text>
          {` ${tidyArgs(rest.join(' '), s.project)}`}
          <Text dimColor>{`  for ${ago(p.secs)}${p.supervisor ? ' · the supervisor' : ''}`}</Text>
        </Text>
      )
    }

    const laneView = (x: (typeof lanes)[number]) => {
      const { o } = x
      const id = o.adr
      const holdsNow = nowIn === id
      const folded = v.folds?.[id] ?? (x.rank === 3 && lanes.length > 3)
      const c = cell(o.missing, 10)
      const badge = x.waiting ? '  ◆ you' : `  ${Math.round(c.frac * 100)}%`
      const runnableCmd = !!o.command && runnable(o.command) && /^(hexa|git)\s/.test(o.command) && !/`/.test(o.command)
      const laneAcc = acceptTarget(o.command)
      // hexa has no `adr show`: reading an ADR is the pane's own.
      const laneShow = /^hexa adr show (ADR-\S+)/.exec(o.command)?.[1] ?? null
      const recent = taken.filter(a => a.adr === id && nowMs - a.at < RECENT_MS)
      const accepted = (['adr', 'spec'] as const).map(k => outs[`acc-${k}-${id}`]).filter(oc => oc?.state === 'ok' && nowMs - oc.at < RECENT_MS && !x.pend.length)
      return (
        <Box key={`lane-${id}`} flexDirection="column" marginTop={1}>
          <Button key={`fold-${id}`} label={`${folded ? '▸' : '▾'} ${id}  ${o.title}${badge}`} plain onPress={() => setView($, { folds: { ...(v.folds ?? {}), [id]: !folded } })} />
          <Box flexDirection="column" paddingLeft={2}>
            {!folded && Raster && (
              <Raster key={`pips-${id}`} columns={pips(o).length * 2 - 1} rows={1} cells={rasterCells(pips(o).flatMap((p, i) => [...(i ? [[' ', CELL.none, CELL.none] as const] : []), ['█', CELL[p.mark as keyof typeof CELL], CELL.none] as const]))} />
            )}
            {!folded && (
              <Text wrap="wrap">
                {pips(o).map(p => (
                  <Text color={p.mark === 'done' ? 'success' : p.mark === 'you' ? 'permission' : p.mark === 'part' ? 'suggestion' : undefined} dimColor={p.mark === 'todo'}>
                    {p.text}
                  </Text>
                ))}
              </Text>
            )}
            {holdsNow && nowLine()}
            {!folded && x.pend.map(acceptRow)}
            {!folded && x.qs.map(a => askRow(a, true))}
            {!folded && recent.map(a => <Text key={`answered-${a.id}`} color="success" wrap="truncate-end">{`✓ answered "${a.choice}"`}</Text>)}
            {!folded && accepted.map(oc => <Text color="success" wrap="truncate-end">{`✓ ${oc!.text}`}</Text>)}
            {!folded && x.svs.map(it => svRow(svKey(it), it))}
            {!folded && o.command && (
              laneAcc?.kind === 'adr' ? (
                // hexa adr accept needs a reason: the pane's Accept gives it, one press (ADR-2612041155 §5).
                x.pend.some(p => p.kind === 'adr') ? null : (
                  <Button key={`rel-run-${id}`} label={`Accept ${id}`} variant="primary" onPress={() => acceptNow($, { kind: 'adr', id, title: o.title, scenarios: null }, `acc-adr-${id}`)} />
                )
              ) : laneShow ? (
                <Button key={`rel-run-${id}`} label={`Read ${laneShow}`} plain onPress={() => openAdr($, laneShow)} />
              ) : runnableCmd ? (
                <RunAction k={`rel-run-${id}`} label={o.command.replace(/^hexa /, '')} argv={splitArgs(o.command)} />
              ) : !runnable(o.command) ? (
                <Button key={`rel-run-${id}`} label="Ask Claude to fill it in" onPress={() => askClaudeText($, fillInCmd(o.command))} />
              ) : (
                <Text dimColor wrap="wrap">{`next: ${o.command}`}</Text>
              )
            )}
            {!folded && x.isLoop && l && l.checklist.length > 0 && checklist(l)}
            {!folded && x.procs.map(procLine)}
            {!folded &&
              x.tasks.map(t => (
                <Text key={`task-${t.id}`} wrap="truncate-end">
                  <Text color="suggestion">⚙ </Text>
                  {t.name}
                  <Text dimColor>{`  ${t.status}${t.owner ? ` by ${t.owner}` : ''}`}</Text>
                </Text>
              ))}
            {!folded && r &&
              (ru.deferring === id ? (
                <Box flexDirection="column">
                  <Input
                    key={`rel-defer-${id}`}
                    label={`Defer to ${r.nextVersion}, because`}
                    placeholder="why it waits"
                    submitLabel="defer"
                    autoFocus
                    onSubmit={(text: string) =>
                      text.trim()
                        ? releaseStep($, ['hexa', 'release', 'defer', id, r.nextVersion, '--reason', text.trim(), ...(s.person ? ['--by', s.person] : [])], `release: ${id} deferred from ${r.version} to ${r.nextVersion} (${s.person || 'the person'}, in the hexa panel): ${text.trim()}`)
                        : $.ui.toast('Type why it waits, then press Enter')
                    }
                  />
                  <Button key={`rel-defer-x-${id}`} label="Cancel" plain onPress={() => update($, releaseUi, u => ({ ...u, deferring: null }))} />
                </Box>
              ) : (
                <Button key={`rel-defer-${id}`} label={`Defer to ${r.nextVersion}`} plain dimColor onPress={() => update($, releaseUi, u => ({ ...u, deferring: id }))} />
              ))}
          </Box>
        </Box>
      )
    }

    // ── needs that belong to no lane, under the gauge (ADR-2612041155 §4): at most five, then "and N more"
    const needs: J[] = []
    if (s.ci?.state === 'failing') {
      const jobs = [...new Set(s.ci.runs.flatMap(x => x.failed))]
      needs.push(
        <Box key="need-ci" flexDirection="row" gap={1} flexWrap="wrap">
          <Text color="error" wrap="truncate-end">{`CI ✗ ${jobs.join(', ') || 'failing'} on main ${s.ci.sha}`}</Text>
          <Button
            key="ci-fix"
            label="Ask Claude to fix it"
            variant="primary"
            onPress={() => askClaudeText($, `CI fails on main at ${s.ci?.sha}${jobs.length ? ` in ${jobs.join(', ')}` : ''}. Read the failing job with gh run view, fix the cause, check it with the same tests here, and tell me when it is ready to push.`)}
          />
        </Box>,
      )
    }
    for (const a of asks) if (!laneOfAsk(a)) needs.push(askRow(a))
    for (const p of s.pending) if (!ids.includes(p.id) && ownCard(p)) needs.push(acceptRow(p))
    {
      // The supervisor's needs outside the lanes, one line per cause.
      const groups: { why: string; items: typeof svItems }[] = []
      for (const x of svItems) {
        if (ids.includes(x.adr)) continue
        const gr = groups.find(y => y.why === x.why)
        if (gr) gr.items.push(x)
        else groups.push({ why: x.why, items: [x] })
      }
      groups.forEach((gr, i) => {
        const adrs = gr.items.map(x => x.adr).filter(Boolean)
        if (gr.items.length === 1) needs.push(svRow(svKey(gr.items[0]!), { ...gr.items[0]!, why: `${gr.why}${adrs.length ? ` · ${adrs[0]}` : ''}` }))
        else
          needs.push(
            <Box key={`sv-need-${i}`} flexDirection="column">
              <Text color="permission" wrap="truncate-end">{`◆ ${gr.why} · ${adrs.length ? adrs.join(', ') : `${gr.items.length} items`}`}</Text>
              <Button
                key={`sv-need-${i}`}
                label="Ask Claude"
                plain
                onPress={() => askClaudeText($, `The hexa supervisor says ${adrs.length ? adrs.join(', ') : 'several items'} need me: ${gr.why}. Do what each needs, or tell me what you need from me.`)}
              />
            </Box>,
          )
      })
    }
    const NEEDS_MAX = 5
    const needsBlock = (
      <Box flexDirection="column">
        {!nowIn && nowLine()}
        {needs.length > 0 && (
          <Box flexDirection="column" marginTop={1}>
            {needs.slice(0, NEEDS_MAX)}
            {needs.length > NEEDS_MAX && <Button key="needs-more" label={`and ${needs.length - NEEDS_MAX} more on Work`} plain dimColor onPress={() => openTab($, 'work')} />}
          </Box>
        )}
        {s.finish.length > 0 && (() => {
          const bs = blockers(s)
          const n = (w: Blocker['who']) => bs.filter(b => b.who === w).length
          const parts = [`${n('agent')} housekeeping`, n('you') ? `${n('you')} yours` : '', n('other') ? `${n('other')} another session's` : ''].filter(Boolean)
          return (
            <Box flexDirection="row" gap={1}>
              <Text dimColor wrap="truncate-end">{`▢ ${s.finish.length} open in hexa finish: ${parts.join(' · ')}`}</Text>
              <Button key="hk-work" label="▸ Work" plain dimColor onPress={() => openTab($, 'work')} />
            </Box>
          )
        })()}
      </Box>
    )

    // With no release open, offer to start the next one with the furthest-along ADRs (ADR-2612041155 §2).
    const startable = s.startable
    const furthest = startable
      ? startable.adrs
          .map(a => {
            const bb = s.board?.building.find(x => x.id === a.adr)
            return { ...a, frac: bb && bb.total ? bb.done / bb.total : 0 }
          })
          .filter(a => a.frac > 0)
          .sort((x, y) => y.frac - x.frac)
          .slice(0, 3)
      : []
    const noRelease = (() => {
      const n = s.unscheduled ?? startable?.adrs.length ?? 0
      const shipped = startable?.latestTag ? ` (v${startable.latestTag} shipped)` : ''
      if (s.unscheduled == null && !startable) return <Text dimColor wrap="truncate-end">hexa release status gave nothing: no release is read.</Text>
      if (!n) return <Text dimColor wrap="truncate-end">{`No release is open${shipped}; no unbuilt ADR is waiting for one.`}</Text>
      return (
        <Box flexDirection="row" gap={1} flexWrap="wrap">
          <Text wrap="wrap">{`No release is open${shipped}. ${n} unbuilt ADR${n === 1 ? ' waits' : 's wait'} for one${startable && furthest.length ? `; start v${startable.nextVersion} with:` : '.'}`}</Text>
          {startable && furthest.map(a => (
            <Button
              key={`rel-start-${a.adr}`}
              label={`+ ${a.adr} (${Math.round(a.frac * 100)}%)`}
              plain
              onPress={() => releaseStep($, ['hexa', 'release', 'scope', a.adr, startable.nextVersion], `release: ${a.adr} scoped to ${startable.nextVersion}, starting it (${s.person || 'the person'}, in the hexa panel)`)}
            />
          ))}
        </Box>
      )
    })()

    // ── Road: the whole release on one screen (ADR-2612041155)
    const road = () => {
      const claimed = new Set(lanes.flatMap(x => x.procs.map(p => p.pid)))
      const loose = s.procs.filter(p => !claimed.has(p.pid))
      const looseAgents = s.subagents.length + s.tasks.filter(t => !owner(`${t.name} ${t.leases.join(' ')}`)).length
      const loopHasLane = !!l && ids.includes(l.adr)
      return (
        <Box flexDirection="column">
          {s.error && <Text color="error">{s.error}</Text>}
          {/* What needs the person comes first, under the header and above the gauge (ADR-2612041155 §4, as amended). */}
          {needsBlock}
          {r ? (
            (() => {
              const gg = gauge(r, width)
              return (
                <Box flexDirection="column" marginTop={1}>
                  {r.latestTag ? <Text color="success" wrap="truncate-end">{`✓ v${r.latestTag} shipped`}</Text> : null}
                  <Text bold color={r.open.length ? 'suggestion' : 'success'} wrap="truncate-end">{`◉ Release ${r.version} · ${gg.percent}% · ${gg.ready} of ${gg.total} ADRs ready`}</Text>
                  {Raster && (() => {
                    // The same cells as the line below, in colour: done, building, waiting on you, to do.
                    const colour: Record<string, number> = { '█': CELL.done, '▓': CELL.part, '◆': CELL.you, '░': CELL.todo }
                    const doneN = r.done.length
                    let adr = 0
                    const cs = [...gg.cells].map(ch => {
                      if (ch === ' ') {
                        adr++
                        return [' ', CELL.none, CELL.none] as const
                      }
                      const fg = ch === '█' && adr >= doneN ? CELL.part : colour[ch] ?? CELL.todo
                      return ['█', fg, CELL.none] as const
                    })
                    return <Raster key="gauge" columns={Math.max(1, cs.length)} rows={1} cells={rasterCells(cs.length ? cs : [[' ', CELL.none, CELL.none]])} />
                  })()}
                  <Text dimColor wrap="truncate-end">{gg.cells}</Text>
                  <Text dimColor wrap="truncate-end">{'█ done  ▓ building  ◆ needs you  ░ to do'}</Text>
                </Box>
              )
            })()
          ) : (
            <Box flexDirection="column" marginTop={1}>{noRelease}</Box>
          )}
          {lanes.map(laneView)}
          {l && !loopHasLane && (l.checklist.length > 0 || !s.loopIsPrevious) && (
            <Box flexDirection="column" marginTop={1}>
              <Text bold wrap="truncate-end">{`◉ Loop: ${l.adr === 'none' ? 'a small change' : `${l.adr}${r ? `, not in ${r.version}` : ''}`} · ${l.stage}`}</Text>
              <Box flexDirection="column" paddingLeft={2}>{l.checklist.length > 0 && checklist(l)}</Box>
            </Box>
          )}
          {(loose.length > 0 || looseAgents > 0) && (
            <Box flexDirection="column" marginTop={1}>
              {loose.map(procLine)}
              {looseAgents > 0 && <Button key="agents-work" label={`⚙ ${looseAgents} agent${looseAgents === 1 ? '' : 's'} working ▸ Work`} plain dimColor onPress={() => openTab($, 'work')} />}
            </Box>
          )}
          {r && (
            <Box flexDirection="column" marginTop={1}>
              {r.done.length > 0 && (
                <Button
                  key="fold-done"
                  label={`${v.folds?.['@done'] === false ? '▾' : '▸'} ✓ ${r.done.length} ready  ${r.done.map(o => o.adr).join(' ')}`}
                  plain
                  onPress={() => setView($, { folds: { ...(v.folds ?? {}), '@done': v.folds?.['@done'] === false } })}
                />
              )}
              {v.folds?.['@done'] === false && r.done.map(o => <Text key={`rel-d-${o.adr}`} dimColor wrap="truncate-end">{`   ${o.title}`}</Text>)}
              {r.deferred.length > 0 && <Text dimColor wrap="truncate-end">{`↷ ${r.deferred.length} deferred  ${r.deferred.map(o => `${o.adr} → ${o.to ?? 'no release'}`).join(' · ')}`}</Text>}
              {r.open.length === 0 ? (
                <Text color="success" wrap="wrap">{`Everything in ${r.version} is done: check it, then tag v${r.version}.`}</Text>
              ) : (
                <Text wrap="wrap">{`To ship: ${r.open.length} ADR${r.open.length === 1 ? '' : 's'} to finish, then check, then tag v${r.version}`}</Text>
              )}
              <RunAction k="rel-check" label={`check ${r.version}`} argv={['hexa', 'release', 'check', r.version]} plain dimColor />
              {r.later.length > 0 && <Text dimColor wrap="truncate-end">{`○ ${r.later.join(' · ')}`}</Text>}
              {r.unscheduled.length + r.unscheduledPlans.length > 0 && <Text dimColor wrap="truncate-end">{`┆ ${r.unscheduled.length} ADR${r.unscheduled.length === 1 ? '' : 's'} and ${r.unscheduledPlans.length} workplan${r.unscheduledPlans.length === 1 ? '' : 's'} in no release`}</Text>}
              {r.unscheduled.length > 0 && (
                <Button key="rel-choose" label={ru.choosing ? 'Hide' : `Add an ADR to ${r.version}`} plain dimColor onPress={() => update($, releaseUi, u => ({ ...u, choosing: !u.choosing }))} />
              )}
              {ru.choosing &&
                r.unscheduled.map(u => (
                  <Box key={`rel-u-${u.adr}`} flexDirection="row" gap={1}>
                    <Button
                      key={`rel-scope-${u.adr}`}
                      label={`+ ${u.adr}`}
                      plain
                      onPress={() => releaseStep($, ['hexa', 'release', 'scope', u.adr, r.version], `release: ${u.adr} scoped to ${r.version} (${s.person || 'the person'}, in the hexa panel)`)}
                    />
                    <Text dimColor wrap="truncate-end">{u.title}</Text>
                  </Box>
                ))}
            </Box>
          )}
        </Box>
      )
    }

    // ── work: depth (ADR-2612041155 §7): agents and leases, the worktrees, the working tree,
    // the full supervisor list, the ADR board, the features and what hexa finish lists
    const workTab = () => {
      const done = l ? l.checklist.filter(c => c.status === 'done') : []
      const open = l ? l.checklist.filter(c => c.status !== 'done') : []
      const stageAt = l ? STAGES.indexOf(l.stage as (typeof STAGES)[number]) : -1
      const agentCount = s.subagents.length + s.tasks.length
      return (
        <Box flexDirection="column">
          {g && (
            <Text wrap="truncate-end">
              <Text bold>{g.branch}</Text>
              <Text dimColor>{` @ ${g.head}`}</Text>
              {(() => {
                const n = s.worktrees.find(w => w.isMain)?.dirty ?? g.dirty
                return n ? <Text color="warning">{` · ${n} uncommitted`}</Text> : <Text color="success"> · clean</Text>
              })()}
              {g.upstream && (g.ahead || g.behind) ? (
                <Text dimColor>
                  {` · ${[g.ahead ? `${g.ahead} to push` : '', g.behind ? `${g.behind} to pull` : ''].filter(Boolean).join(', ')}`}
                </Text>
              ) : null}
            </Text>
          )}
          {s.pending.length + asks.length > 0 && (
            <Box flexDirection="row" gap={1} marginTop={1}>
              <Text color="permission" bold>{`◆ ${s.pending.length + asks.length} waiting for you`}</Text>
              <Button key="go-road" label="On Road" onPress={() => openTab($, 'overview')} />
            </Box>
          )}
          <Section title="Loop" note={!l ? 'none recorded' : s.loopIsPrevious ? `from the last session, ${l.age} ago` : 'this session'}>
            {!l && <Text dimColor>Record one with hexa loop gate '&lt;cmd&gt;'.</Text>}
            {l && (
              <Box flexDirection="column">
                <Text wrap="truncate-end">
                  {STAGES.map((st, i) => (
                    <Text
                      bold={i === stageAt}
                      color={i === stageAt ? 'suggestion' : undefined}
                      dimColor={i !== stageAt && (stageAt < 0 || i > stageAt)}
                    >
                      {`${i === stageAt ? `[${st}]` : st}${i < STAGES.length - 1 ? ' › ' : ''}`}
                    </Text>
                  ))}
                </Text>
                <Text wrap="truncate-end">
                  <Text dimColor>{'decision  '}</Text>
                  {l.adr === 'none' ? <Text dimColor>none (a small change)</Text> : <Text bold>{l.adr}</Text>}
                </Text>
                <Text wrap="truncate-end">
                  <Text dimColor>{'must pass '}</Text>
                  {l.gate === 'none' ? <Text color="warning">no gate recorded</Text> : <Text>{l.gate}</Text>}
                </Text>
                {l.checklist.length > 0 && (
                  <Box flexDirection="column" marginTop={1}>
                    <Progress
                      label="Checklist"
                      value={done.length}
                      max={l.checklist.length}
                      valueText={`${done.length} of ${l.checklist.length} steps`}
                      color="success"
                    />
                    {v.showDone && done.map(c => <Text dimColor wrap="truncate-end">{`✓ ${c.title}`}</Text>)}
                    {!v.showDone && done.length > 0 && (
                      <Box flexDirection="row" gap={1}>
                        <Text dimColor>{`✓ ${done.length} done`}</Text>
                        <Button key="done" label="show done steps" hotkey="d" plain dimColor onPress={() => setView($, { showDone: true })} />
                      </Box>
                    )}
                    {v.showDone && done.length > 0 && (
                      <Button key="done" label="hide done steps" hotkey="d" plain dimColor onPress={() => setView($, { showDone: false })} />
                    )}
                    {open.map(c => (
                      <Box flexDirection="row" gap={1}>
                        <Text wrap="truncate-end" color={c.status === 'doing' ? 'suggestion' : c.status === 'waiting' ? 'warning' : undefined} bold={c.status === 'doing'}>
                          {c.status === 'doing'
                            ? `▸ ${c.title}  ← now`
                            : c.status === 'waiting'
                              ? `~ ${c.title}  · waiting on ${c.waitingOn ?? 'something outside the session'}`
                              : `  ${c.title}`}
                        </Text>
                        {c.status === 'doing' && !s.loopIsPrevious && (
                          <RunAction k={`task-done-${c.n}`} label={c.closeout === 'close' ? doneLabel(c, l.adr) : 'mark done'} plain dimColor argv={doneArgv(c)} />
                        )}
                      </Box>
                    ))}
                  </Box>
                )}
                {s.loopIsPrevious && (
                  <Box flexDirection="row" gap={1}>
                    <Text color="warning">Not yet carried into this session.</Text>
                    <RunAction k="resume" label="Resume it" argv={['hexa', 'loop', 'resume']} />
                  </Box>
                )}
              </Box>
            )}
            {s.otherLoops.map(o => (
              <Text wrap="truncate-middle" dimColor>
                {o.adr && o.adr !== 'none'
                  ? `another session (${o.session.slice(0, 8)}) is working on ${o.adr} (${o.stage}) in ${short(o.worktree, s.project)}`
                  : `another session (${o.session.slice(0, 8)}) left a small change open here, at ${o.stage}`}
              </Text>
            ))}
          </Section>

          <Section title="Agents" note={agentCount ? `${agentCount}` : 'none'}>
            {agentCount === 0 && <Text dimColor>No agents working, no paths leased.</Text>}
            {s.subagents.map(a => (
              <Text wrap="truncate-end">
                <Text color="permission">◆ </Text>
                <Text bold>{a.type || 'agent'}</Text>
                <Text dimColor>{`  ${a.id.slice(0, 8)} · for ${ago(a.ageSecs)}${a.inWorktree ? ' · own worktree' : ''}`}</Text>
              </Text>
            ))}
            {s.tasks.map(t => (
              <Box flexDirection="column">
                <Text wrap="truncate-end">
                  <Text color="permission">◆ </Text>
                  <Text bold>{t.name}</Text>
                  <Text dimColor>{`  ${t.status}${t.owner ? ` by ${t.owner}` : ''}`}</Text>
                </Text>
                {t.leases.length > 0 && <Text dimColor wrap="truncate-end">{`   holds ${t.leases.join(', ')}`}</Text>}
              </Box>
            ))}
          </Section>

          <Section
            title="Supervisor"
           
            note={!s.supervisor ? 'unavailable' : s.supervisor.running ? `running · pass ${s.supervisor.pass}` : 'off'}
          >
            {(() => {
              const sv = s.supervisor
              if (!sv) return <Text dimColor wrap="wrap">hexa supervise status gave nothing.</Text>
              const shown = v.svAll ? sv.forYou : sv.forYou.slice(0, 6)
              return (
                <Box flexDirection="column">
                  {!sv.running && (
                    <Text dimColor wrap="wrap">Off: nothing drives the ADRs between your sessions. Starting it installs a systemd service in your account.</Text>
                  )}
                  {sv.at && (
                    <Text dimColor wrap="truncate-end">
                      {`last pass ${ago(Math.max(0, now - Date.parse(sv.at) / 1000))} ago${sv.trigger ? ` (${sv.trigger})` : ''} · acted on ${sv.acted}${sv.spent != null ? ` · $${sv.spent.toFixed(2)} spent today` : ''}`}
                    </Text>
                  )}
                  {sv.budgetAlert && <Text color="warning">It is near its daily budget: it stops spending at the cap.</Text>}
                  {sv.errors.map(e => <Text color="error" wrap="wrap">{`error: ${e}`}</Text>)}
                  {sv.forYou.length > 0 && (
                    <Box flexDirection="column" marginTop={1}>
                      <Text bold color="permission">{`${sv.forYou.length} need${sv.forYou.length === 1 ? 's' : ''} you`}</Text>
                      {shown.map(x => (
                        <Box flexDirection="column">
                          {x.adr ? (
                            <Button key={`sv-open-${svKey(x)}`} plain onPress={() => openAdr($, x.adr)}>
                              {x.adr}
                              <Text dimColor>{`  ${plainWhy(x.why)}`}</Text>
                            </Button>
                          ) : (
                            <Text wrap="truncate-end">{`${svIsInfo(x) ? '·' : '◆'} ${plainWhy(x.why)}`}</Text>
                          )}
                          <Box flexDirection="column" marginLeft={4}>{svButtons(`${svKey(x)}-w`, x)}</Box>
                        </Box>
                      ))}
                      {sv.forYou.length > 6 && (
                        <Button key="sv-all" label={v.svAll ? 'show fewer' : `show all ${sv.forYou.length}`} plain dimColor onPress={() => setView($, { svAll: !v.svAll })} />
                      )}
                    </Box>
                  )}
                  {sv.waiting > 0 && <Text dimColor>{`${sv.waiting} waiting on something else (a gate not run this pass, another step first)`}</Text>}
                  <Box flexDirection="row" gap={1} marginTop={1}>
                    {sv.running ? (
                      <Box flexDirection="row" gap={1}>
                        <RunAction k="sv-wake" label="run a pass now" plain argv={['hexa', 'supervise', 'wake']} />
                        <RunAction k="sv-stop" label="stop it" plain dimColor argv={['hexa', 'supervise', 'uninstall']} />
                      </Box>
                    ) : (
                      <RunAction k="sv-start" label="start it" variant="primary" argv={['hexa', 'supervise', 'install', '--enable']} />
                    )}
                  </Box>
                </Box>
              )
            })()}
          </Section>

          <Section
            title="CI"
           
            note={!s.ci ? 'unavailable' : s.ci.state === 'none' ? `nothing ran on ${s.ci.sha}` : `${s.ci.state} on ${s.ci.sha}`}
          >
            {!s.ci && <Text dimColor wrap="wrap">gh gave nothing: install it and run gh auth login, or there is no upstream to push to.</Text>}
            {s.ci?.runs.map(r => (
              <Box flexDirection="column">
                <Text wrap="truncate-end">
                  <Text color={r.conclusion === 'success' ? 'success' : r.failed.length || r.conclusion === 'failure' ? 'error' : 'suggestion'}>
                    {r.conclusion === 'success' ? '✓ ' : r.failed.length || r.conclusion === 'failure' ? '✗ ' : '● '}
                  </Text>
                  <Text bold>{r.name}</Text>
                  <Text dimColor>{`  ${r.status === 'completed' ? r.conclusion : 'running'}`}</Text>
                </Text>
                {r.failed.map(f => <Text color="error" wrap="truncate-end">{`   failed: ${f}`}</Text>)}
                {r.running.length > 0 && <Text dimColor wrap="truncate-end">{`   still running: ${r.running.join(', ')}`}</Text>}
              </Box>
            ))}
          </Section>

          {s.tree && (
            <Section
              title="Working tree"
             
              note={s.tree.findings.some(f => f.tone === 'error') ? 'needs you' : s.tree.findings.some(f => f.tone === 'warn') ? 'to commit' : 'ok'}
            >
              {s.tree.findings.map((f, i) => (
                <Box flexDirection="column" marginBottom={i < s.tree!.findings.length - 1 ? 1 : 0}>
                  <Text
                    wrap="wrap"
                    bold={f.tone === 'error'}
                    color={f.tone === 'error' ? 'error' : f.tone === 'warn' ? 'warning' : f.tone === 'ok' ? 'success' : undefined}
                  >
                    {`${f.tone === 'ok' ? '✓' : f.tone === 'info' ? '·' : '!'} ${f.text}`}
                  </Text>
                  {f.detail.map(d => (
                    <Text dimColor wrap="wrap">{`   ${d}`}</Text>
                  ))}
                  {f.fixes.map((x, j) => (
                    <Box flexDirection="row" gap={1}>
                      <Button key={`tree-${i}-${j}`} label="copy" plain onPress={(p: J) => copy($, x.cmd, p.surface)} />
                      <Text wrap="truncate-end">{`${x.does}: `}<Text dimColor>{x.cmd}</Text></Text>
                    </Box>
                  ))}
                </Box>
              ))}
            </Section>
          )}

          <Section title="Worktrees" note={`${s.worktrees.length}`}>
            {s.worktrees.map(w => {
              const n = worktreeNote(w, base)
              // With cleanup's class known, only a Remove worktree gets the button (ADR-2612031730 §5).
              const removable = w.class ? w.class === 'Remove' : w.ahead === 0 && !w.dirty
              return (
                <Box flexDirection="column">
                  <Text wrap="truncate-end">
                    <Text color={w.isMain ? 'success' : 'subtle'}>{w.isMain ? '● ' : '○ '}</Text>
                    <Text bold={w.isMain}>{w.branch === '(detached)' ? `${worktreeName(w)} (detached)` : w.branch || '(no branch)'}</Text>
                    {w.isMain && w.dirty ? <Text color="warning">{`  ${w.dirty} uncommitted`}</Text> : null}
                  </Text>
                  {!w.isMain && (
                    <Text wrap="truncate-end" color={n.tone === 'warn' ? 'warning' : undefined} dimColor={n.tone === 'dim'}>
                      {`   ${n.text}`}
                    </Text>
                  )}
                  {!w.isMain && w.class && (
                    // The class cleanup gives it, and why: what the supervisor's next pass will do with it.
                    <Text wrap="wrap" color={w.class === 'Ask' ? 'warning' : undefined} dimColor={w.class === 'Keep'}>
                      {`   ${w.class}: ${w.why || 'no reason given'}`}
                    </Text>
                  )}
                  {!w.isMain && w.branch && w.branch !== '(detached)' && removable && (
                    // One worktree, by its branch: hexa refuses it if anything of its own would be lost.
                    <Box flexDirection="row" gap={1} marginLeft={3}>
                      <RunAction k={`rm-${w.branch}`} label="remove this worktree" variant="secondary" argv={['hexa', 'dev', 'worktree', 'remove', w.branch]} />
                    </Box>
                  )}
                  {v.showPaths && <Text wrap="truncate-middle" dimColor>{`   ${short(w.path, s.project)}`}</Text>}
                </Box>
              )
            })}
            {(s.removed ?? []).map(r => (
              // Removed by cleanup: shown as removed, never as present (ADR-2612031730 §5).
              <Text wrap="wrap" dimColor>{`✓ ${worktreeName(r)} removed${r.class === 'Prune' ? ' (pruned)' : ''}: ${r.why || r.class}`}</Text>
            ))}
            {!s.cleanupKnown && s.worktrees.length > 1 && (
              <Text dimColor wrap="wrap">No class for these worktrees: hexa dev worktree cleanup --json gave nothing.</Text>
            )}
            <Button
              key="paths"
              label={v.showPaths ? 'hide paths' : 'show paths'}
              hotkey="p"
              plain
              dimColor
              onPress={() => setView($, { showPaths: !v.showPaths })}
            />
          </Section>

          <Section title="Decisions (ADRs)" note={b ? `${b.adrs} ADRs` : 'unavailable'}>
            {!b && <Text dimColor>hexa adr board gave nothing.</Text>}
            {b && (
              <Box flexDirection="column">
                <Progress label="ADRs built" value={b.built} max={b.units} valueText={`${b.built} of ${b.units} parts built`} color="success" />
                <Text wrap="truncate-end">
                  <Text dimColor>{'ADRs: '}</Text>
                  {['built', 'building', 'accepted', 'proposed']
                    .filter(k => b.byState[k])
                    .map((k, i) => (
                      <Text color={k === 'built' ? 'success' : k === 'building' ? 'suggestion' : undefined} dimColor={k === 'proposed'}>
                        {`${i ? ' · ' : ''}${b.byState[k]} ${k}`}
                      </Text>
                    ))}
                  {b.drift ? <Text color="warning">{` · ${b.drift} drifted`}</Text> : null}
                </Text>
                {(b.drifted ?? []).map(x => (
                  <Box flexDirection="column">
                    <Button key={`d-${x.id}`} plain onPress={() => openAdr($, x.id)}>
                      <Text color="warning">{'≠ '}</Text>
                      {x.id}
                      <Text dimColor>{'  drifted: open it'}</Text>
                    </Button>
                    <Text dimColor wrap="wrap">{`    ${x.why}`}</Text>
                  </Box>
                ))}
                {b.building.map(x => (
                  <Button key={`b-${x.id}`} plain onPress={() => openAdr($, x.id)}>
                    <Text color="suggestion">{'◐ '}</Text>
                    {x.id}
                    <Text dimColor>{`  ${x.done} of ${x.total} phases`}</Text>
                  </Button>
                ))}
              </Box>
            )}
          </Section>

          <Section title="Features" note={`${s.features.length}`}>
            {featuresSection()}
          </Section>

          <Section title="To finish" note={s.finish.length ? `${s.finish.length} housekeeping` : 'nothing'}>
            {finishSection()}
          </Section>
        </Box>
      )
    }

    // ── inbox: history only (ADR-2612041155 §7); what waits on the person is on Road
    const inboxTab = () => (
      <Box flexDirection="column">
        <Section title="Recent activity" note={notes.length ? `${notes.length}` : 'none yet'}>
          {notes.length === 0 && <Text dimColor>Changes appear here as they happen: runs finishing, ADRs built, steps done, commits, answers.</Text>}
          {notes.slice(0, Math.max(5, rows - 12)).map(n => (
            <Text wrap="truncate-end" bold={n.at > v.inboxSeenAt}>
              <Text color={n.kind === 'approval' ? 'permission' : n.kind === 'done' ? 'success' : n.kind === 'warn' ? 'warning' : 'subtle'}>
                {n.kind === 'approval' ? '◆ ' : n.kind === 'done' ? '✓ ' : n.kind === 'warn' ? '! ' : '· '}
              </Text>
              {n.text}
              <Text dimColor>{`  ${ago(Math.max(0, now - Math.floor(n.at / 1000)))} ago`}</Text>
            </Text>
          ))}
          {notes.length > 0 && <Button key="clear" label="clear activity" plain dimColor onPress={() => clearInbox($)} />}
        </Section>
      </Box>
    )

    // ── run: drive hexa from the pane
    const runTab = () => {
      const cat = verbs
      const rv = rn
      const picked = cat.find(x => x.verb === v.cmdVerb)
      const c = v.confirm
      const elapsed = rv.running ? Math.max(0, now - Math.floor(rv.startedAt / 1000)) : rv.endedAt ? Math.round((rv.endedAt - rv.startedAt) / 1000) : 0
      const room = Math.max(6, rows - 24 - (c && !c.at ? 6 : 0))
      const tone = (l: Risk['level']) => (l === 'outward' ? 'error' : l === 'git' ? 'warning' : l === 'blocked' ? 'error' : 'suggestion')
      const verbPage = pageOf(cat, 0, SELECT_MAX)
      return (
        <Box flexDirection="column">
          {s.next && !rv.running && !(c && !c.at) && (
            <Box flexDirection="row" gap={1}>
              <Text dimColor>Next step:</Text>
              <Text bold wrap="truncate-end">{s.next.command}</Text>
              <RunAction k="run-next" label="Run it" hotkey="g" variant="primary" argv={splitArgs(s.next!.command)} />
            </Box>
          )}

          {c && !c.at && (
            <Box flexDirection="column" borderStyle="round" borderColor={tone(c.risk.level)} paddingX={1} marginTop={1}>
              <Text bold color={tone(c.risk.level)}>
                {c.risk.level === 'blocked' ? 'Not from here' : c.risk.level === 'outward' ? 'This sends something out' : c.risk.level === 'git' ? 'This changes the repository' : 'This writes files'}
              </Text>
              <Text bold wrap="wrap">{joinArgs(c.argv)}</Text>
              <Text dimColor wrap="wrap">{c.risk.why}</Text>
              <Box flexDirection="row" gap={1} marginTop={1}>
                {c.risk.level !== 'blocked' && (
                  <Button key="confirm-run" label={c.inClaude ? 'Confirm: send to Claude' : 'Confirm'} variant="primary" onPress={() => (c.inClaude ? askClaude($, c.argv) : startRun($, c.argv))} />
                )}
                {c.dryRun && !c.inClaude && (
                  <Button key="confirm-dry" label="Dry run first" onPress={() => startRun($, [...c.argv, '--dry-run'])} />
                )}
                <Button key="confirm-cancel" label="Cancel" onPress={() => setView($, { confirm: null })} />
              </Box>
            </Box>
          )}

          <Box flexDirection="column" marginTop={1}>
            <Input
              key={`cmd-${v.cmdVerb || 'free'}`}
              label={`hexa${v.cmdVerb ? ` ${v.cmdVerb}` : ''}`}
              placeholder={v.cmdVerb ? (picked?.usage.replace(/^hexa\s+\S+(\s+\S+)?\s*/, '') || 'arguments, or Enter to run') : 'status · adr board · do run "task" --file f -e "cmd"'}
              submitLabel="run"
              autoFocus
              onSubmit={(text: string) => requestRun($, [...splitArgs(v.cmdVerb), ...splitArgs(text)], false, undefined, true)}
            />
            {picked && (
              <Box flexDirection="column" paddingLeft={2}>
                <Text dimColor wrap="wrap">{picked.does}</Text>
                <Text dimColor wrap="truncate-end">{picked.usage}</Text>
                <Box flexDirection="row" gap={1}>
                  <Button key="verb-help" label="help" plain dimColor onPress={() => requestRun($, [...splitArgs(v.cmdVerb), '--help'], false, undefined, true)} />
                  <Button key="verb-clear" label="other verb" plain dimColor onPress={() => pickVerb($, '')} />
                </Box>
              </Box>
            )}
          </Box>

          {!v.cmdVerb && cat.length > 0 && (
            <Box flexDirection="column" marginTop={1}>
              <Select
                key="verbs"
                label={`Pick a verb (${cat.length}) · Enter puts it in the field`}
                options={verbPage.items.map(x => ({ value: x.verb, label: `${x.verb.padEnd(16)} ${x.does}` }))}
                onSelect={(verb: string) => pickVerb($, verb)}
              />
            </Box>
          )}

          {(rv.running || rv.cmd) && (
            <Box flexDirection="column" marginTop={1}>
              <Box flexDirection="row" gap={1}>
                <Text bold color={rv.running ? 'suggestion' : rv.code === 0 ? 'success' : rv.code == null ? 'warning' : 'error'} wrap="truncate-end">
                  {rv.running ? `● running ${ago(elapsed)}` : rv.code === 0 ? `✓ done in ${ago(elapsed)}` : rv.code == null ? '■ stopped' : `✗ exit ${rv.code} after ${ago(elapsed)}`}
                </Text>
                <Text wrap="truncate-end">{rv.cmd}</Text>
              </Box>
              <Box flexDirection="row" gap={1}>
                {rv.running && <Button key="stop" label="Stop" hotkey="s" onPress={() => stopRun($)} />}
                {!rv.running && <RunAction k="again" label="Run again" hotkey="a" plain dimColor argv={splitArgs(rv.cmd)} />}
                {!rv.running && <Button key="clear-out" label="Clear" plain dimColor onPress={() => clearOutput($)} />}
                {rv.lines.length > room && <Text dimColor>{`last ${room} of ${rv.lines.length} lines`}</Text>}
              </Box>
              <Code source={(rv.lines.slice(-room).join('\n') || (rv.running ? '…' : '(no output)'))} wrap="wrap" />
              {!rv.running && rv.code !== 0 && suggestedCommands(rv.lines, rv.cmd).length > 0 && (
                <Box flexDirection="column" marginTop={1} borderStyle="round" borderColor="suggestion" paddingX={1}>
                  <Text bold color="suggestion">hexa suggests</Text>
                  {suggestedCommands(rv.lines, rv.cmd).map((cmd, i) => (
                    <RunAction k={`suggest-${cmd}`} label={cmd} variant={i === 0 ? 'primary' : 'secondary'} argv={splitArgs(cmd)} />
                  ))}
                </Box>
              )}
            </Box>
          )}

          {rv.history.length > 0 && (
            <Section title="Recent runs" note={`${rv.history.length}`}>
              {rv.history.slice(0, 5).map((rec, i) => (
                <Box flexDirection="row" gap={1}>
                  <Text color={rec.code === 0 ? 'success' : rec.code == null ? 'warning' : 'error'}>{rec.code === 0 ? '✓' : rec.code == null ? '■' : '✗'}</Text>
                  <Text wrap="truncate-end">{rec.cmd}</Text>
                  <Text dimColor>{`${ago(Math.max(0, now - Math.floor(rec.at / 1000)))} ago`}</Text>
                  {!rv.running && !blockedReason(splitArgs(rec.cmd), s, rn.refusals ?? [], nowMs) && (
                    <Button key={`hist-${i}`} label="again" plain dimColor onPress={() => requestRun($, splitArgs(rec.cmd))} />
                  )}
                </Box>
              ))}
            </Section>
          )}
        </Box>
      )
    }

    // ── the features, on Work (ADR-2612041155 §7)
    const featuresSection = () => {
      const list = filterFeatures(s.features, v.featureFilter)
      const pg = pageOf(list, v.featurePage ?? 0, Math.max(3, Math.floor((rows - 14) / 2)))
      const counts: Record<string, number> = {}
      for (const f of s.features) counts[f.state] = (counts[f.state] ?? 0) + 1
      const done = counts.completed ?? 0
      return (
        <Box flexDirection="column">
          <Progress
            label="Features completed"
            value={done}
            max={s.features.length || 1}
            valueText={`${done} of ${s.features.length} completed`}
            color="success"
          />
          <Text dimColor wrap="truncate-end">
            {['proposed', 'accepted', 'completed', 'retired']
              .filter(k => counts[k])
              .map(k => `${FEATURE_MARK[k]} ${counts[k]} ${k}`)
              .join('   ')}
          </Text>
          <Box flexDirection="row" gap={1} flexWrap="wrap" marginTop={1}>
            <Text dimColor>Show:</Text>
            {FILTERS.map(f => (
              <Button
                key={`filter-${f}`}
                label={FILTER_LABEL[f]}
                variant={v.featureFilter === f ? 'primary' : 'secondary'}
                dimColor={v.featureFilter !== f}
                onPress={() => setView($, { featureFilter: f, featurePage: 0 })}
              />
            ))}
          </Box>
          <Box flexDirection="column" marginTop={1}>
            {list.length === 0 && <Text dimColor>No features in this view.</Text>}
            {list.length > 0 && (
              <Box flexDirection="column">
                <Text dimColor>{`${pg.from + 1}–${pg.from + pg.items.length} of ${list.length} · press one to read its ADR`}</Text>
                {/* Buttons, not a Select: a press reaches the pane on every surface. */}
                {pg.items.map((f, i) => (
                  <Box flexDirection="column">
                    <Button
                      key={`feat-${pg.from + i}`}
                      label={`${FEATURE_MARK[f.state] ?? '?'} ${f.feature}`}
                      plain
                      onPress={() => openAdr($, f.adr, f)}
                    />
                    <Text dimColor wrap="truncate-end">
                      {`    ${f.adr} · ${f.state}${f.total ? ` · built ${f.done} of ${f.total}` : ''}${f.released ? ` · in ${f.released}` : ''}`}
                    </Text>
                  </Box>
                ))}
                {pg.pages > 1 && (
                  <Box flexDirection="row" gap={1} marginTop={1}>
                    {pg.page > 0 && (
                      <Button key="feat-prev" label="← previous (k)" hotkey="k" onPress={() => setView($, { featurePage: pg.page - 1 })} />
                    )}
                    <Text dimColor>{`page ${pg.page + 1} of ${pg.pages}`}</Text>
                    {pg.page < pg.pages - 1 && (
                      <Button key="feat-next" label="next (j) →" hotkey="j" onPress={() => setView($, { featurePage: pg.page + 1 })} />
                    )}
                  </Box>
                )}
              </Box>
            )}
          </Box>
          <Text dimColor>◇ proposed  ◐ accepted, being built  ● completed</Text>
        </Box>
      )
    }

    // ── what hexa finish lists, on Work; Road shows its count (ADR-2612041155 §7)
    // Each item with whose it is and what deals with it (blockers()): a discard is copied, never run;
    // a step that waits on another is said, not offered.
    const WHOSE: Record<Blocker['who'], string> = { you: 'yours', agent: 'housekeeping', other: "another session's", hexa: "hexa's" }
    const finishSection = () => (
      <Box flexDirection="column">
        {s.finish.length === 0 && <Text color="success">Nothing left open.</Text>}
        {blockers(s).map((b, i) => {
          const f = s.finish[i]!
          const { what, path } = splitPath(f.what, s.project)
          const a = safeAction(b.action)
          const cmd = a?.kind === 'run' ? joinArgs(a.argv) : a?.kind === 'copy' ? a.cmd : null
          return (
            <Box flexDirection="column" marginTop={1}>
              <Text wrap="wrap">
                <Text color="warning">{'□ '}</Text>
                {what}
                <Text dimColor>{`  · ${WHOSE[b.who]}${b.optional ? ', optional' : ''}`}</Text>
              </Text>
              {path && <Text dimColor wrap="truncate-middle">{`  in ${path}`}</Text>}
              <Text dimColor wrap="wrap">{`  ${tidyText(b.why, s.project)}`}</Text>
              {cmd && (
                <Box flexDirection="row" gap={1} paddingLeft={2}>
                  <Text color="suggestion" wrap="truncate-end">{cmd}</Text>
                  {a?.kind === 'run' && <RunAction k={`fin-run-${cmd}`} label={a.label} plain argv={a.argv} />}
                  <Button key={`fin-${i}`} label="copy" plain dimColor onPress={(p: J) => copy($, cmd, p.surface)} />
                </Box>
              )}
              {(b.more ?? []).map(m => (m.kind === 'run' ? <Box paddingLeft={2}><RunAction k={`fin-more-${joinArgs(m.argv)}`} label={m.label} plain dimColor argv={m.argv} /></Box> : null))}
            </Box>
          )
        })}
      </Box>
    )

    return (
      <Box flexDirection="column">
        {head}
        {tabBar}
        {v.tab === 'overview' && road()}
        {v.tab === 'work' && workTab()}
        {v.tab === 'run' && runTab()}
        {v.tab === 'inbox' && inboxTab()}
        {strip}
        {footer}
      </Box>
    )
  })
}
