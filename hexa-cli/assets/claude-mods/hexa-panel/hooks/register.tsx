import { atom, read, update } from 'claude-code'
import type { Register } from 'claude-code'

import type {
  Ask,
  AskOption,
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
} from '../types'

const PANE = 'hexa'
const TITLE = 'hexa'
const EVERY_MS = 10_000

// Change a tag when that value's fields change: a reload keeps the old value.
const snapshot = atom({ plugin: 'hexa-panel', key: 'snapshot' } as const, null, { shape: 'snapshot-4' })
const VIEW0: View = {
  tab: 'overview',
  showDone: false,
  showPaths: false,
  showHelp: false,
  featureFilter: 'open',
  featurePage: 0,
  detail: null,
  inboxSeenAt: 0,
  cmdVerb: '',
  confirm: null,
}
const view = atom({ plugin: 'hexa-panel', key: 'view' } as const, VIEW0, { shape: 'view-5' })
const inbox = atom({ plugin: 'hexa-panel', key: 'inbox' } as const, [] as Note[], { shape: 'inbox-1' })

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
  const next = s?.next?.text ? { text: str(s.next.text), command: str(s.next.command) } : null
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

// Our own polling commands are not "what hexa is doing".
const OWN = new Set(['hexa status --json', 'hexa adr board', 'hexa adr features', 'hexa finish --json'])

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
    if (OWN.has(shown) || /^hexa (hook|spec show|spec accept|adr accept)\b/.test(shown)) continue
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
    return options.length ? [{ id: a.id, question: a.question, options }] : []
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
  const failedJobs = ci?.runs.flatMap(r => r.failed.map(f => f.split(':')[0]!.trim())).filter(Boolean) ?? []
  const ciPart = !ci || ci.state === 'none'
    ? 'CI —'
    : ci.state === 'passing'
      ? 'CI ✓'
      : ci.state === 'running'
        ? 'CI ◌'
        : `CI ✗${failedJobs.length ? ` ${[...new Set(failedJobs)].join(',')}` : ''}`
  const sv = s.supervisor
  const supPart = sv == null ? 'sup —' : sv.running ? 'sup ●' : 'sup ✗'
  const ahead = s.git?.ahead ?? 0
  const dirty = s.git?.dirty ?? 0
  const mainPart = ahead || dirty ? `main${ahead ? ` ↑${ahead}` : ''}${dirty ? ` ±${dirty}` : ''}` : 'main ✓'
  const running = s.procs.length + s.subagents.length
  const needs = (s.asks?.length ?? 0) + (sv?.forYou.length ?? 0) + s.pending.length
  const a = [`hexa ${s.hexa?.version ?? '?'}`, ciPart, supPart]
  const b = [mainPart, `⚙${running}`, `◆${needs}`]
  return columns >= 60 ? [[...a, ...b].join(' │ ')] : [a.join(' │ '), b.join(' │ ')]
}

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
      .map(i => ({ adr: str(i.adr), why: str(i.why), next: str(i.action?.command ?? '') })),
    waiting: items.filter(i => i.class === 'waiting').length,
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

export function diff(prev: Snapshot | null, s: Snapshot): Omit<Note, 'id' | 'at'>[] {
  if (!prev) return s.pending.map(p => ({ kind: 'approval' as const, text: waitText(p) }))
  const notes: Omit<Note, 'id' | 'at'>[] = []
  const key = (p: Pending) => `${p.kind}:${p.id}`
  const before = new Set(prev.pending.map(key))
  const after = new Set(s.pending.map(key))
  for (const p of s.pending) if (!before.has(key(p))) notes.push({ kind: 'approval', text: waitText(p) })
  for (const p of prev.pending)
    if (!after.has(key(p)))
      notes.push({ kind: 'done', text: p.kind === 'amend' ? `Sealed test edit of ${p.id} recorded` : `${p.kind === 'spec' ? 'Spec for ' : ''}${p.id} accepted` })

  const live = new Set(s.procs.map(p => p.pid))
  for (const p of prev.procs)
    if (!live.has(p.pid)) notes.push({ kind: 'done', text: `Finished: ${p.args.replace(/^hexa /, '')} (ran ${ago(p.secs)}+)` })
  const was = new Set(prev.procs.map(p => p.pid))
  for (const p of s.procs) if (!was.has(p.pid)) notes.push({ kind: 'info', text: `Started: ${p.args.replace(/^hexa /, '')}` })

  const built = new Set(prev.board?.builtIds ?? [])
  if (prev.board) for (const id of s.board?.builtIds ?? []) if (!built.has(id)) notes.push({ kind: 'done', text: `${id} is now built` })

  if (prev.loop && s.loop && prev.loop.session === s.loop.session) {
    if (prev.loop.stage !== s.loop.stage) notes.push({ kind: 'info', text: `Loop moved to ${s.loop.stage}` })
    if (prev.loop.gate !== s.loop.gate) notes.push({ kind: 'info', text: `Gate is now: ${s.loop.gate}` })
    const doneBefore = new Set(prev.loop.checklist.filter(c => c.status === 'done').map(c => c.n))
    for (const c of s.loop.checklist)
      if (c.status === 'done' && !doneBefore.has(c.n)) notes.push({ kind: 'done', text: `Step done: ${c.title}` })
  }

  const trees = new Set(prev.worktrees.map(w => w.path))
  for (const w of s.worktrees) if (!trees.has(w.path)) notes.push({ kind: 'info', text: `New worktree: ${w.branch}` })
  const nowTrees = new Set(s.worktrees.map(w => w.path))
  for (const w of prev.worktrees) if (!nowTrees.has(w.path)) notes.push({ kind: 'info', text: `Worktree removed: ${w.branch}` })

  if (s.git && prev.git && s.git.head !== prev.git.head)
    notes.push({ kind: 'info', text: `New commit on ${s.git.branch}: ${s.git.head}` })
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
let here: { cwd: string; isHexa: boolean } | null = null

/** A hexa project is a folder holding `.hexa/`. */
async function isHexaProject($: J, cwd: string): Promise<boolean> {
  try {
    return !!(await $.fs.exists(`${cwd.replace(/\/+$/, '')}/.hexa`))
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
  const [statusR, boardR, wtR, psR, featR, finR] = await Promise.all([
    run($, ['hexa', 'status', '--json']),
    run($, ['hexa', 'adr', 'board']),
    run($, ['git', '--no-optional-locks', 'worktree', 'list', '--porcelain']),
    run($, ['ps', '-eo', 'pid=,ppid=,etimes=,args=']),
    run($, ['hexa', 'adr', 'features']),
    run($, ['hexa', 'finish', '--json']),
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
  const worktrees = wtR?.exitCode === 0 ? parseWorktrees(wtR.stdout) : []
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
    procs: psR?.exitCode === 0 ? parsePs(psR.stdout) : [],
    worktrees: detailed,
    board,
    pending: [...amends, ...specs, ...proposed],
    features: parseFeatures(json(featR)),
    finish: parseFinish(json(finR)),
    ...st,
  }
}

let busy = false

async function refresh($: J) {
  if (busy) return
  busy = true
  try {
    const reading = gather($)
    const prev = await read($, snapshot)
    const snap = await reading
    await update($, snapshot, () => snap)
    await syncDetail($, snap)
    const notes = diff(prev, snap)
    if (notes.length) {
      const at = snap.at
      await update($, inbox, list => [...notes.map((n, i) => ({ ...n, at, id: `${at}-${i}` })).reverse(), ...list].slice(0, 50))
      // Only a change seen while watching is news; what waited at start is listed, not announced.
      if (prev) {
        for (const a of notes.filter(n => n.kind === 'approval'))
          void $.ui.notify(a.text, { title: 'hexa: waiting for you' }).catch(() => {})
        const first = notes[0]
        if (first) $.ui.toast(notes.length === 1 ? first.text : `${first.text} (+${notes.length - 1} more)`)
      }
    }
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
  const roots = [s.project, ...s.worktrees.map(w => w.path), ...s.otherLoops.map(o => o.worktree)]
    .filter((r, i, a): r is string => !!r && a.indexOf(r) === i)
  for (const root of roots) {
    const path = await adrFile($, root, id)
    if (path) return { root, path }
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
async function recordPath($: J, d: Detail): Promise<string | null> {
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

/** First press: check what hexa needs, then ask to confirm inside the box. */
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
  await patchDetail($, { rationale, step: 'confirm', message: null })
}

/** Second press: record it with hexa and say what happened. */
async function confirmAccept($: J, drawn: Detail) {
  const d = await currentDetail($, drawn)
  const s = await read($, snapshot)
  const who = s?.person || ''
  if (!who || (d.kind !== 'spec' && !d.rationale.trim())) return askAccept($, d)
  await patchDetail($, { step: 'running', message: null })
  const argv =
    d.kind === 'spec'
      ? ['hexa', 'spec', 'accept', d.id, '--by', who]
      : d.kind === 'amend'
        ? ['hexa', 'spec', 'amend', d.id, '--file', d.file ?? '', '--reason', d.rationale.trim(), '--confirm', d.sha ?? '', '--by', who]
        : ['hexa', 'adr', 'accept', d.id, '--rationale', d.rationale.trim(), '--by', who]
  const r = await run($, argv, d.root || s?.project || undefined, 60_000)
  if (r?.exitCode === 0) {
    // An acceptance counts once a commit holds it: commit the record alone, as hexa asks.
    const path = d.kind === 'amend' ? null : await recordPath($, d)
    const failed = path ? await commitRecord($, path, `${d.kind === 'spec' ? 'spec' : 'adr'}: ${d.id} accepted by ${who}`, d.root) : null
    $.ui.toast(
      d.kind === 'amend'
        ? `Sealed test edit of ${d.id} recorded by ${who}`
        : `${d.kind === 'spec' ? 'Spec for ' : ''}${d.id} accepted by ${who}${failed ? `; not committed: ${failed}` : ', and committed'}`,
    )
    await setView($, { detail: null })
  } else {
    const why = (r?.stderr || r?.stdout || '').replace(/\u001b\[[0-9;]*m/g, '').trim().split('\n').filter(Boolean).pop()
    await patchDetail($, { step: 'reason', message: `hexa refused: ${why || 'the command failed to run'}` })
  }
  await refresh($)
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
  const full = argv[0] === 'hexa' ? [...argv] : ['hexa', ...argv]
  const cmd = joinArgs(full)
  if (s?.loop && !s.loopIsPrevious && cmd === 'hexa loop stage done') {
    // The close-out steps are what `stage done` itself carries out: they never block it.
    const open = s.loop.checklist.filter(c => c.status !== 'done' && !c.closeout)
    if (open.length)
      return `${open.length} checklist step${open.length === 1 ? ' is' : 's are'} not done (first: ${open[0]?.title})`
  }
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

/** How much a command changes, and whether the person confirms it first. */
export function risk(argvIn: readonly string[], verbs: readonly Verb[] = []): Risk {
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
  if (v2 === 'supervise uninstall') return { level: 'local', why: 'stops the supervisor and takes its systemd service out; its record of past passes is kept', confirm: true }
  if (argv.slice(0, 3).join(' ') === 'dev worktree remove' && argv.includes('--discard'))
    return { level: 'outward', why: `drops ${argv[3] ?? 'that branch'} and its commits that are not on main, here and on the remote main tracks; it prints the commit, so it can be restored. Use it on a superseded branch`, confirm: true }
  if (argv.slice(0, 3).join(' ') === 'dev worktree remove')
    return { level: 'git', why: `removes the worktree on ${argv[3] ?? 'that branch'} and its branch; hexa refuses, removing nothing, if it holds uncommitted files or commits not on main`, confirm: true }
  const git = GIT[v2] ?? GIT[v1]
  if (git) return { level: 'git', why: git, confirm: true }
  // The two-word verb decides before the one-word one: `loop` reads, `loop resume` writes.
  if (READ_ONLY.has(v2)) return { level: 'read', why: 'reads only', confirm: false }
  if (RECORDS.has(v2)) return { level: 'local', why: "writes hexa's own records (.hexa/)", confirm: false }
  if ((argv.length === 1 && READ_ONLY.has(v1)) || (!RECORDS.has(v2) && READ_ONLY.has(v1) && !argv[1]?.match(/^[a-z]/)) || described?.writes === false)
    return { level: 'read', why: 'reads only', confirm: false }
  if (['pr', 'issue', 'gap'].includes(v1)) return { level: 'read', why: 'prints only: nothing is sent without --send', confirm: false }
  return { level: 'local', why: described?.writes ? 'writes files in the project' : 'may write files in the project', confirm: true }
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
export function svAction(x: { adr: string; why: string; next: string }): { kind: 'run'; argv: string[] } | { kind: 'ask'; text: string } {
  const next = x.next.trim()
  if (/^hexa\s/.test(next) && !/[<>]/.test(next)) return { kind: 'run', argv: splitArgs(next) }
  return {
    kind: 'ask',
    text: `The hexa supervisor says ${x.adr} needs me: ${x.why}.${next ? ` Its next step: ${next}.` : ''} Do that step for me, or tell me what you need from me.`,
  }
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

/** The person answers an ask: hexa records it, and Claude is told, to carry it out. */
async function answerAsk($: J, a: Ask, o: AskOption) {
  // An acceptance is the person's alone and never goes through Claude: the
  // answer opens the spec or ADR where the panel's own Accept is, to read
  // and confirm. The ask stays open until the acceptance is recorded.
  const acc = acceptTarget(o.command)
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
    }
    return
  }
  const r = await run($, ['hexa', 'ask', 'answer', a.id, o.label], undefined, 8_000)
  if (r?.exitCode !== 0) {
    $.ui.toast(`hexa did not take the answer${r?.stderr ? `: ${r.stderr.trim().split('\n')[0]}` : ''}`)
    return
  }
  await update($, snapshot, sn => (sn ? { ...sn, asks: (sn.asks ?? []).filter(x => x.id !== a.id) } : sn))
  await askClaudeText($, answerText(a, o))
}

/** Hand Claude a request in words, as the person's own message. */
async function askClaudeText($: J, text: string) {
  await setView($, { confirm: null, tab: 'overview' })
  void Promise.resolve()
    .then(() => $.prompt.submit({ text, asUser: true }))
    .catch(() => $.ui.toast('Claude could not take it'))
  $.ui.toast('Sent to Claude')
}

/** Hand a hexa command to Claude in the chat: it runs there, in the terminal, and Claude reads what it prints. */
async function askClaude($: J, argv: string[]) {
  if (hasPlaceholder(argv)) return askClaudeText($, fillInText(argv))
  const cmd = joinArgs(argv)
  await setView($, { confirm: null, tab: 'overview' })
  // Not awaited: while Claude is mid-turn the prompt waits for the turn to end,
  // and a press may not hold the pane past its 10s budget.
  void Promise.resolve()
    .then(() => $.prompt.submit({ text: `Run \`${cmd}\` and tell me what it did.`, asUser: true }))
    .catch(() => $.ui.toast(`Claude could not take it: ${cmd}`))
  $.ui.toast(`Sent to Claude: ${cmd}`)
}

async function requestRun($: J, argv: string[], inClaude = false) {
  const cat = await read($, catalog)
  const full = argv[0] === 'hexa' ? argv : ['hexa', ...argv]
  const blocked = blockedReason(full, await read($, snapshot), (await read($, runner)).refusals ?? [], await $.clock.now())
  const r = blocked ? { level: 'blocked' as const, why: blocked, confirm: false } : risk(argv, cat)
  if (r.level === 'blocked' || r.confirm) {
    const desc = cat.find(x => x.verb === full.slice(1, 3).join(' ')) ?? cat.find(x => x.verb === full[1])
    await setView($, { confirm: { argv: full, risk: r, dryRun: !!desc?.dryRun && !full.includes('--dry-run'), inClaude }, tab: 'run' })
    return
  }
  if (inClaude) return askClaude($, full)
  await setView($, { tab: 'run', confirm: null })
  await startRun($, full)
}

async function startRun($: J, argv: string[]) {
  const was = await read($, runner)
  if (was.running) {
    $.ui.toast(`Still running: ${was.cmd}. Stop it first.`)
    return
  }
  const s = await read($, snapshot)
  const cmd = joinArgs(argv)
  const startedAt = await $.clock.now()
  stopped = false
  await setView($, { confirm: null, tab: 'run' })
  await update($, runner, r => ({ ...r, cmd, lines: [], running: true, code: null, startedAt, endedAt: null }))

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
    await update($, runner, r => {
      const others = (r.refusals ?? []).filter(x => x.cmd !== cmd)
      const refusals =
        code != null && code !== 0 ? [{ cmd, fingerprint: fp, why: refusalReason(said), at: endedAt }, ...others].slice(0, 20) : others
      return {
        ...r,
        running: false,
        code,
        endedAt,
        refusals,
        history: [{ cmd, code, at: endedAt, secs }, ...r.history].slice(0, 20),
      }
    })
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
                  text: `${w.adr} has ${w.pending} scenarios with no test. Write them by hand in a new test file from the accepted scenarios only, commit them red with \`hexa do gate --expect-red\`, bind them with \`hexa spec red\`, and seal with \`hexa spec seal\`. Do not regenerate the sealed file.`,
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
          why: 'Work counts when it is on main and the ADR records it as built.',
          who: 'agent',
          action: { kind: 'tab', label: 'See what is open', tab: 'finish' },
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
    } else if (s.next?.command && !sealedNext)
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
  'status-behind-evidence': 'work is built from it, but its status has not caught up: if it is still Proposed, it needs your acceptance; if every part is built, hexa adr complete closes it',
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

const FEATURE_MARK: Record<string, string> = { proposed: '◇', accepted: '◐', completed: '●', retired: '×' }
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
    f === 'all' ? true : f === 'open' ? x.state === 'proposed' || x.state === 'accepted' : x.state === f,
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
    const started = await next(e)
    await $.command.register({ name: 'hexa-panel', description: 'Open the hexa pane: state, approvals, features' })
    here = { cwd: e.cwd, isHexa: await isHexaProject($, e.cwd) }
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
    if (!here) {
      const cwd = await $.session.cwd().catch(() => '')
      here = { cwd, isHexa: !!cwd && (await isHexaProject($, cwd)) }
    }
    await $.ui.open({ id: PANE, title: TITLE, focus: true } as J)
    if (!here.isHexa) return { text: `${here.cwd || 'This folder'} is not a hexa project; the pane says how to start one.` }
    await Promise.all([refresh($), loadCatalog($)])
    return { text: 'hexa pane opened with the keyboard: 1–6 switch tabs, Esc returns to the prompt.' }
  })

  // A shell command can change everything the pane shows: refresh after it.
  on('tool.call', { tool: 'Bash' }, async ($, e, next) => {
    const ran = await next(e)
    if (here?.isHexa) void refresh($)
    return ran
  })

  on('ui.render', { component: 'Pane', requestId: PANE }, async ($, e) => {
    const { Box, Text, Button, Progress, Select, Code, Markdown, Input } = $.ui.resolve(e) as J
    if (here && !here.isHexa)
      return <Text wrap="wrap">{`${here.cwd || 'This folder'} is not a hexa project: there is no .hexa/ here. Run hexa init in it to start one, then /hexa-panel again.`}</Text>
    const s = await read($, snapshot)
    const v = await read($, view)
    const notes = await read($, inbox)
    const rn = await read($, runner)
    const ru = (await read($, releaseUi)) ?? { deferring: null, choosing: false }
    const verbs = await read($, catalog)
    if (!s) return <Text dimColor>Reading hexa state…</Text>

    const width = Math.max(24, (e as J).props?.bodyColumns ?? 48)
    const rows = Math.max(10, (e as J).props?.scroll?.bodyRows ?? (e as J).viewport?.rows ?? 30)
    const now = Math.floor((await $.clock.now()) / 1000)
    const fresh = Math.max(0, now - Math.floor(s.at / 1000))
    const base = s.worktrees[0]?.branch || 'main'
    const running = s.procs.length + s.runs.length
    const rule = '─'.repeat(Math.min(width, 60))
    const unread = notes.filter(n => n.at > v.inboxSeenAt).length
    const waiting = s.pending.length

    const Section = ({ title, note, about, children }: { title: string; note?: string; about?: string; children?: J }) => (
      <Box flexDirection="column" marginTop={1}>
        <Text>
          <Text bold>{title.toUpperCase()}</Text>
          {note ? <Text dimColor>{`  ${note}`}</Text> : null}
        </Text>
        {about && v.showHelp ? <Text dimColor italic wrap="wrap">{` ${about}`}</Text> : null}
        <Box flexDirection="column" paddingLeft={1}>{children}</Box>
      </Box>
    )

    // A button that runs one command, or, when hexa would refuse it now, the reason in its place.
    const nowMs = now * 1000
    // The guide, once per draw: the one next step (ADR-2612040806 §2).
    const topGuide = guide(s, s.next?.command ? blockedReason(splitArgs(s.next.command), s, rn.refusals ?? [], nowMs) : null)
    const RunAction = (p: { k: string; label: string; argv: string[]; hotkey?: string; variant?: 'primary' | 'secondary'; plain?: boolean; dimColor?: boolean; inClaude?: boolean }) => {
      if (hasPlaceholder(p.argv)) {
        return (
          <Box flexDirection="row" gap={1}>
            <Button key={p.k} label="Ask Claude to fill it in" hotkey={p.hotkey} variant={p.variant} plain={p.plain ? true : undefined} dimColor={p.dimColor} onPress={() => askClaudeText($, fillInText(p.argv))} />
            <Text dimColor wrap="truncate-end">{p.argv.join(' ')}</Text>
          </Box>
        )
      }
      const why = blockedReason(p.argv, s, rn.refusals ?? [], nowMs)
      return why ? (
        <Text dimColor wrap="wrap">{`⊘ ${p.label}: ${why}`}</Text>
      ) : (
        <Button key={p.k} label={p.label} hotkey={p.hotkey} variant={p.variant} plain={p.plain ? true : undefined} dimColor={p.dimColor} onPress={() => requestRun($, p.argv, !!p.inClaude)} />
      )
    }

    // ── the tab bar, always on top
    const tabs: { id: Tab; label: string; key: string }[] = [
      { id: 'overview', label: 'Overview', key: '1' },
      { id: 'work', label: 'Work', key: '2' },
      { id: 'run', label: rn.running ? 'Run ●' : 'Run', key: '3' },
      { id: 'inbox', label: `Inbox${waiting ? ` (${waiting} for you)` : unread ? ' · updates' : ''}`, key: '4' },
      { id: 'features', label: 'Features', key: '5' },
      { id: 'finish', label: `To finish${s.finish.length ? ` (${s.finish.length})` : ''}`, key: '6' },
    ]
    // The health header (ADR-2612041155 §1): first on every view.
    const head = (
      <Box flexDirection="column">
        {header(s, width).map((line, i) => (
          <Text key={`header-${i}`} bold wrap="truncate-end">{line}</Text>
        ))}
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

    const footer = (
      <Box flexDirection="column" marginTop={1}>
        <Text dimColor>{rule}</Text>
        {s.project ? <Text dimColor wrap="truncate-start">{`in ${homePath(s.project)}`}</Text> : null}
        <Text dimColor wrap="truncate-end">
          {`${s.hexa ? `hexa ${s.hexa.version}${s.hexa.commit ? ` @ ${s.hexa.commit}${s.hexa.dirty ? ' (dirty)' : ''}` : ''} · ` : ''}updated ${ago(fresh)} ago · ctrl+x tab: use the pane · 1–6: tabs · Esc: prompt`}
        </Text>
      </Box>
    )

    // ── a document opened from the inbox or features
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
                        ? <Button key="accept" label={`Accept as ${s.person}…`} variant="primary" onPress={() => askAccept($, d)} />
                        : <Text color="warning" wrap="wrap">{NO_PERSON}</Text>
                    ) : (
                      // The field's text reaches the pane on Enter; a button press cannot read it.
                      <Text color={s.person ? 'permission' : 'warning'} wrap="wrap">{s.person ? `Enter in the field accepts as ${s.person}` : NO_PERSON}</Text>
                    )}
                    <Button key="cancel" label="Not now" onPress={() => setView($, { detail: null })} />
                  </Box>
                </Box>
              )}
              {d.step === 'confirm' && (
                <Box flexDirection="column">
                  <Text wrap="wrap">
                    {d.kind === 'spec'
                      ? `Record that ${s.person} read the scenarios of ${d.id} and accepts them?`
                      : d.kind === 'amend'
                        ? `Record ${s.person}'s review of the edit to ${d.file}, because: "${d.rationale}"?`
                        : `Record ${d.id} as accepted by ${s.person}, because: "${d.rationale}"?`}
                  </Text>
                  <Box flexDirection="row" gap={1} marginTop={1}>
                    <Button key="confirm" label="Confirm" variant="primary" autoFocus onPress={() => confirmAccept($, d)} />
                    <Button key="back-to-reason" label="Cancel" onPress={() => patchDetail($, { step: 'reason' })} />
                  </Box>
                </Box>
              )}
              {d.step === 'running' && <Text color="suggestion">Recording with hexa…</Text>}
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

    // ── overview: what ships next, what needs you, what is running, and nothing else (ADR-2612040806 §1)
    const g = s.git
    const l = s.loop
    const b = s.board
    const asks = s.asks ?? []
    const guideCard = (
      <Box flexDirection="column">
        {(() => {
          const gd = topGuide
          const n = gd.now
          const WHO = { you: 'your step', agent: 'an agent\'s step: ask Claude', hexa: 'hexa is on it' } as const
          const a = n.action
          return (
            <Box flexDirection="column" marginTop={1} borderStyle="round" borderColor={n.who === 'you' ? 'permission' : 'suggestion'} paddingX={1}>
              <Text bold wrap="truncate-end">{gd.title}</Text>
              {gd.steps.length > 0 && (
                <Text wrap="wrap">
                  {gd.steps.map((st, i) => (
                    <Text
                      color={st.state === 'done' ? 'success' : st.state === 'now' ? (st.who === 'you' ? 'permission' : 'suggestion') : undefined}
                      dimColor={st.state === 'todo'}
                      bold={st.state === 'now'}
                    >
                      {`${i ? ' → ' : ''}${st.state === 'done' ? '✓' : st.state === 'now' ? '▶' : '○'} ${st.label}`}
                    </Text>
                  ))}
                </Text>
              )}
              <Box flexDirection="row" gap={1} marginTop={gd.steps.length ? 1 : 0}>
                <Text bold color={n.who === 'you' ? 'permission' : 'suggestion'}>{`Now (${WHO[n.who]}):`}</Text>
                <Text bold wrap="wrap">{n.text}</Text>
              </Box>
              <Text dimColor wrap="wrap">{n.why}</Text>
              {gd.blockers.length > 0 && (
                <Box flexDirection="column" marginTop={1}>
                  {gd.blockers.map((b, i) => {
                    const group = b.who === 'you' ? (b.optional ? 'Yours, optional' : 'Yours') : b.who === 'agent' ? 'Housekeeping (safe; press, or ask Claude)' : 'Another session\'s'
                    const prev = gd.blockers[i - 1]
                    const prevGroup = prev && (prev.who === 'you' ? (prev.optional ? 'Yours, optional' : 'Yours') : prev.who === 'agent' ? 'Housekeeping (safe; press, or ask Claude)' : 'Another session\'s')
                    return (
                      <Box flexDirection="column">
                        {group !== prevGroup && (
                          <Box marginTop={i ? 1 : 0}>
                            <Text bold color={b.who === 'you' ? 'permission' : b.who === 'other' ? 'subtle' : 'suggestion'}>{group}</Text>
                          </Box>
                        )}
                        <Text wrap="wrap" dimColor={b.who === 'other'}>{`• ${b.text}`}</Text>
                        <Text dimColor wrap="wrap">{`  ${b.why}`}</Text>
                        {b.action && b.action !== a && (
                          <Box flexDirection="row" gap={1} marginLeft={2}>
                            {b.action.kind === 'run' ? (
                              <RunAction k={`blk-${i}`} label={b.action.label} plain argv={b.action.argv} />
                            ) : b.action.kind === 'copy' ? (
                              <Box flexDirection="row" gap={1}>
                                <Button key={`blk-ask-${i}`} label="ask Claude" plain onPress={() => askClaude($, splitArgs((b.action as { cmd: string }).cmd))} />
                                <Button key={`blk-${i}`} label={b.action.label} plain dimColor onPress={(p: J) => copy($, (b.action as { cmd: string }).cmd, p.surface)} />
                              </Box>
                            ) : null}
                            <Text dimColor wrap="truncate-end">{b.action.kind === 'run' ? joinArgs(b.action.argv) : b.action.kind === 'copy' ? b.action.cmd : ''}</Text>
                          </Box>
                        )}
                        {(b.more ?? []).map((m, j) =>
                          m.kind === 'run' ? (
                            <Box flexDirection="row" gap={1} marginLeft={2}>
                              <RunAction k={`blk-${i}-more-${j}`} label={m.label} plain argv={m.argv} />
                              <Text dimColor wrap="truncate-end">{joinArgs(m.argv)}</Text>
                            </Box>
                          ) : null,
                        )}
                      </Box>
                    )
                  })}
                </Box>
              )}
              {a && (
                <Box flexDirection="row" gap={1} marginTop={1}>
                  {a.kind === 'run' ? (
                    <RunAction k="guide-act" label={n.who === 'you' ? a.label : `Ask Claude: ${a.label}`} variant="primary" argv={a.argv} inClaude />
                  ) : a.kind === 'open' ? (
                    <Button key="guide-act" label={a.label} variant="primary" onPress={() => (a.doc === 'adr' ? openAdr($, a.id) : openSpec($, a.id))} />
                  ) : a.kind === 'tab' ? (
                    <Button key="guide-act" label={a.label} variant="primary" onPress={() => openTab($, a.tab)} />
                  ) : a.kind === 'ask' ? (
                    <Box flexDirection="row" gap={1}>
                      <Button key="guide-act" label={a.label} variant="primary" onPress={() => askClaudeText($, a.text)} />
                      {a.cmd ? <Text dimColor wrap="truncate-end">{a.cmd}</Text> : null}
                    </Box>
                  ) : (
                    <Box flexDirection="row" gap={1}>
                      <Button key="guide-ask" label="Ask Claude to run it" variant="primary" onPress={() => askClaude($, splitArgs(a.cmd))} />
                      <Button key="guide-act" label={a.label} plain dimColor onPress={(p: J) => copy($, a.cmd, p.surface)} />
                      <Text dimColor wrap="truncate-end">{a.cmd}</Text>
                    </Box>
                  )}
                  {a.kind === 'run' && <Text dimColor wrap="truncate-end">{joinArgs(a.argv)}</Text>}
                </Box>
              )}
            </Box>
          )
        })()}
      </Box>
    )
    // One next step, guide()'s (§2): the person's sits under Needs you, anyone else's under Running.
    const cardIsYours = topGuide.now.who === 'you'
    const sv = s.supervisor
    // With no release open, offer to start the next one with the furthest-along ADRs (ADR-2612041155 §2).
    const startable = s.startable
    const furthest = startable
      ? startable.adrs
          .map(a => {
            const b = s.board?.building.find(x => x.id === a.adr)
            return { ...a, frac: b && b.total ? b.done / b.total : 0 }
          })
          .filter(a => a.frac > 0)
          .sort((x, y) => y.frac - x.frac)
          .slice(0, 3)
      : []
    const noRelease = (
      <Box flexDirection="column">
        {startable && (
          <Box flexDirection="column" marginBottom={1}>
            <Text wrap="wrap">{`No release is open${startable.latestTag ? ` (v${startable.latestTag} shipped)` : ''}: the supervisor has nothing to work on.`}</Text>
            {furthest.length > 0 && <Text dimColor wrap="wrap">{`Start ${startable.nextVersion} with the furthest-along ADRs:`}</Text>}
            <Box flexDirection="row" gap={1} flexWrap="wrap">
              {furthest.map(a => (
                <Button
                  key={`rel-start-${a.adr}`}
                  label={`+ ${a.adr} (${Math.round(a.frac * 100)}%)`}
                  plain
                  onPress={() => releaseStep($, ['hexa', 'release', 'scope', a.adr, startable.nextVersion], `release: ${a.adr} scoped to ${startable.nextVersion}, starting it (${s.person || 'the person'}, in the hexa panel)`)}
                />
              ))}
            </Box>
          </Box>
        )}
        <Text wrap="wrap">{s.unscheduled == null ? 'hexa release status gave nothing: no release is read.' : `No ADR names a release: ${s.unscheduled} unbuilt ADR${s.unscheduled === 1 ? ' is' : 's are'} in no release.`}</Text>
        <Button key="rel-none-scope" label="See the ADRs in Features" plain dimColor onPress={() => openTab($, 'features')} />
      </Box>
    )
    const overview = () => (
      <Box flexDirection="column">
        {s.error && <Text color="error">{s.error}</Text>}
        <Section title="Ships next" about="the open release: what it holds, what each open ADR still misses, and its scope and defer buttons.">
          {s.release ? (() => {
            const r = s.release
            const total = r.done.length + r.open.length
            const who = s.person || ''
            return (
              <Box flexDirection="column" borderStyle="round" borderColor={r.open.length ? 'suggestion' : 'success'} paddingX={1} marginBottom={1}>
                {r.latestTag ? <Text color="success" wrap="truncate-end">{`✓ v${r.latestTag} shipped`}</Text> : null}
                {(() => {
                  // One bar: the release's share, then one cell per ADR and what the cells mean.
                  const g = gauge(r, width)
                  return (
                    <Box flexDirection="column">
                      <Text bold color={r.open.length ? 'suggestion' : 'success'} wrap="truncate-end">{`Release ${r.version} · ${g.percent}% · ${g.ready} of ${g.total} ADRs ready`}</Text>
                      <Text wrap="truncate-end">{g.cells}</Text>
                      <Text dimColor wrap="truncate-end">{'█ done  ▓ building  ◆ needs you  ░ to do'}</Text>
                    </Box>
                  )
                })()}
                {r.open.map(o => {
                  // A command hexa can run is a button; anything else is what to do, said in words.
                  const runnable = /^hexa\s/.test(o.command) && !/[`<>]/.test(o.command)
                  const room = Math.max(16, width - 10)
                  const short = (t: string) => (t.length > room ? `${t.slice(0, room - 1)}…` : t)
                  return (
                    <Box key={`rel-o-${o.adr}`} flexDirection="column" marginTop={1}>
                      <Text wrap="truncate-end">
                        <Text color="suggestion">{'○ '}</Text>
                        <Text bold>{o.adr}</Text>
                      </Text>
                      <Box flexDirection="column" paddingLeft={2}>
                        <Text dimColor wrap="truncate-end">{o.title}</Text>
                        <Text wrap="truncate-end">{releaseSummary(o.missing, o.progress)}</Text>
                        {o.command && !runnable ? <Text dimColor wrap="wrap">{`next: ${o.command}`}</Text> : null}
                        {ru.deferring === o.adr ? (
                          <Box flexDirection="column">
                            <Input
                              key={`rel-defer-${o.adr}`}
                              label={`Defer to ${r.nextVersion}, because`}
                              placeholder="why it waits"
                              submitLabel="defer"
                              autoFocus
                              onSubmit={(text: string) =>
                                text.trim()
                                  ? releaseStep($, ['hexa', 'release', 'defer', o.adr, r.nextVersion, '--reason', text.trim(), ...(who ? ['--by', who] : [])], `release: ${o.adr} deferred from ${r.version} to ${r.nextVersion} (${who || 'the person'}, in the hexa panel): ${text.trim()}`)
                                  : $.ui.toast('Type why it waits, then press Enter')
                              }
                            />
                            <Button key={`rel-defer-x-${o.adr}`} label="Cancel" plain onPress={() => update($, releaseUi, u => ({ ...u, deferring: null }))} />
                          </Box>
                        ) : (
                          <Box flexDirection="column">
                            {runnable ? <RunAction k={`rel-run-${o.adr}`} label={`▸ ${short(o.command.replace(/^hexa /, ''))}`} argv={splitArgs(o.command)} plain /> : null}
                            <Button key={`rel-defer-${o.adr}`} label={`Defer to ${r.nextVersion}`} plain dimColor onPress={() => update($, releaseUi, u => ({ ...u, deferring: o.adr }))} />
                          </Box>
                        )}
                      </Box>
                    </Box>
                  )
                })}
                {r.done.length + r.deferred.length > 0 && (
                  <Box flexDirection="column" marginTop={1}>
                    {r.done.map(o => (
                      <Text key={`rel-d-${o.adr}`} wrap="truncate-end">
                        <Text color="success">{'✓ '}</Text>
                        <Text>{`${o.adr} ${o.title}`}</Text>
                      </Text>
                    ))}
                    {r.deferred.map(o => (
                      <Text key={`rel-f-${o.adr}`} dimColor wrap="truncate-end">{`↷ ${o.adr} ${o.title} (deferred to ${o.to ?? 'no release'})`}</Text>
                    ))}
                  </Box>
                )}
                <Box flexDirection="column" marginTop={1}>
                  {r.open.length === 0 ? (
                    <Text color="success" wrap="wrap">{`Everything in ${r.version} is done. Tag it: scripts/release.sh ${r.version}`}</Text>
                  ) : (
                    <Text wrap="wrap">{`To ship: ${r.open.length} ADR${r.open.length === 1 ? '' : 's'} to finish, then check, then tag v${r.version}`}</Text>
                  )}
                  {r.open.length > 0 && <RunAction k="rel-check" label={`check ${r.version}`} argv={['hexa', 'release', 'check', r.version]} plain dimColor />}
                </Box>
                <Text dimColor wrap="wrap">
                  {[
                    r.later.length ? `after it: ${r.later.join(', ')}` : '',
                    `not in any release: ${r.unscheduled.length} ADR${r.unscheduled.length === 1 ? '' : 's'}, ${r.unscheduledPlans.length} workplan${r.unscheduledPlans.length === 1 ? '' : 's'}`,
                  ]
                    .filter(Boolean)
                    .join(' · ')}
                </Text>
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
                        onPress={() => releaseStep($, ['hexa', 'release', 'scope', u.adr, r.version], `release: ${u.adr} scoped to ${r.version} (${who || 'the person'}, in the hexa panel)`)}
                      />
                      <Text dimColor wrap="truncate-end">{u.title}</Text>
                    </Box>
                  ))}
              </Box>
            )
          })() : noRelease}
        </Section>
        <Section title="Needs you" about="what only you can do: questions put to you, your next step, and what the supervisor hands you.">
          {!asks.length && !cardIsYours && !sv?.forYou.length && <Text dimColor>Nothing needs you.</Text>}
          {asks.length > 0 && (
            <Box flexDirection="column" borderStyle="round" borderColor="permission" paddingX={1} marginBottom={1}>
              <Text bold color="permission">{`Waiting on you (${asks.length})`}</Text>
              {asks.map((a, i) => (
                <Box key={`ask-${a.id}`} flexDirection="column" marginTop={i ? 1 : 0}>
                  <Text wrap="wrap">{a.question}</Text>
                  <Box flexDirection="row" gap={1} flexWrap="wrap">
                    {a.options.map((o, j) => (
                      <Button key={`ask-${a.id}-${j}`} label={o.label} variant={j === 0 ? 'primary' : 'secondary'} onPress={() => answerAsk($, a, o)} />
                    ))}
                  </Box>
                </Box>
              ))}
            </Box>
          )}
          {cardIsYours && guideCard}
          {sv && sv.forYou.length > 0 && (
            <Box flexDirection="row" gap={1} marginTop={1}>
              <Text color="permission">{`◆ the supervisor has ${sv.forYou.length} item${sv.forYou.length === 1 ? '' : 's'} for you`}</Text>
              <Button key="ov-sv-work" label="See them on the Work tab" plain dimColor onPress={() => openTab($, 'work')} />
            </Box>
          )}
        </Section>
        <Section title="Running" about={"hexa commands executing on this machine this moment; empty between commands. The supervisor and CI, a line each."} note={running ? `${running}` : 'nothing'}>
          {running === 0 && <Text dimColor>No hexa command is running.</Text>}
          {s.procs.map(p => {
            const [verb, ...rest] = p.args.replace(/^hexa /, '').split(' ')
            return (
              <Text wrap="truncate-end">
                <Text color="suggestion">● </Text>
                <Text bold>{verb}</Text>
                {` ${rest.join(' ')}`}
                <Text dimColor>{`  for ${ago(p.secs)}${p.supervisor ? ' · the supervisor, in its own worktree' : ''}`}</Text>
              </Text>
            )
          })}
          {s.runs.map(r => (
            <Text wrap="truncate-end">
              <Text color="suggestion">● </Text>
              <Text bold>{r.verb}</Text>
              {` ${r.target}`}
              <Text dimColor>{`  for ${ago(r.ageSecs)}`}</Text>
            </Text>
          ))}
          {!cardIsYours && guideCard}
          <Text wrap="truncate-end" dimColor={!sv?.running}>
            {!sv
              ? 'supervisor: hexa supervise status gave nothing'
              : sv.running
                ? `supervisor: running · pass ${sv.pass}${sv.at ? ` · last pass ${ago(Math.max(0, now - Date.parse(sv.at) / 1000))} ago` : ''} · acted on ${sv.acted}${sv.spent != null ? ` · $${sv.spent.toFixed(2)} today` : ''}`
                : 'supervisor: off'}
          </Text>
          <Text wrap="truncate-end" color={s.ci?.state === 'failing' ? 'error' : undefined} dimColor={!s.ci || s.ci.state !== 'failing'}>
            {!s.ci
              ? 'CI: gh gave nothing'
              : s.ci.state === 'none'
                ? `CI: nothing ran on ${s.ci.sha}`
                : `CI: ${s.ci.state} on ${s.ci.sha}${s.ci.runs.flatMap(r => r.failed).length ? ` · failed: ${s.ci.runs.flatMap(r => r.failed).join(', ')}` : ''}`}
          </Text>
        </Section>
      </Box>
    )

    // ── work: what moved off the Overview (ADR-2612040806 §5)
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
          {waiting > 0 && (
            <Box flexDirection="row" gap={1} marginTop={1}>
              <Text color="permission" bold>{`◆ ${waiting} waiting for you`}</Text>
              <Button key="go-inbox" label="Review" onPress={() => openTab($, 'inbox')} />
            </Box>
          )}

          <Section title="Loop" about={"where this session's work stands, kept between commands: the ADR, the gate that must pass, the stage and its checklist."} note={!l ? 'none recorded' : s.loopIsPrevious ? `from the last session, ${l.age} ago` : 'this session'}>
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
                          <RunAction k={`task-done-${c.n}`} label="mark done" plain dimColor argv={['hexa', 'loop', 'task', 'done', String(c.n)]} />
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

          <Section title="Agents" about={"agents registered with hexa agent register, and the paths each has leased."} note={agentCount ? `${agentCount}` : 'none'}>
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
            about="hexa's own agent (hexa supervise): it reads every ADR on each pass, does what its guards allow, and lists what needs a person."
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
                      {shown.map((x, i) => {
                        const act = svAction(x)
                        return (
                          <Box flexDirection="column">
                            <Box flexDirection="row" gap={1}>
                              <Button key={`sv-${x.adr}-${x.why}`} plain onPress={() => openAdr($, x.adr)}>
                                {x.adr}
                                <Text dimColor>{`  ${x.why}`}</Text>
                              </Button>
                            </Box>
                            <Box flexDirection="row" gap={1} marginLeft={4}>
                              {act.kind === 'run' ? (
                                <RunAction k={`sv-do-${i}`} label="do it" plain argv={act.argv} inClaude />
                              ) : (
                                <Button key={`sv-ask-${i}`} label="ask Claude" plain onPress={() => askClaudeText($, act.text)} />
                              )}
                              {x.next && <Text dimColor wrap="truncate-end">{`→ ${x.next}`}</Text>}
                            </Box>
                          </Box>
                        )
                      })}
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
            about="GitHub's checks on the commit last pushed; the pane reads them with gh."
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
            {s.ci?.state === 'failing' && (
              <Text dimColor wrap="wrap">Ask Claude to fix it from the failing job, then push again.</Text>
            )}
          </Section>

          {s.tree && (
            <Section
              title="Working tree"
              about="uncommitted and staged files in this checkout, and what each needs before it can be committed."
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

          <Section title="Worktrees" about={"this checkout and its other git worktrees, each against main."} note={`${s.worktrees.length}`}>
            {s.worktrees.map(w => {
              const n = worktreeNote(w, base)
              return (
                <Box flexDirection="column">
                  <Text wrap="truncate-end">
                    <Text color={w.isMain ? 'success' : 'subtle'}>{w.isMain ? '● ' : '○ '}</Text>
                    <Text bold={w.isMain}>{w.branch || '(no branch)'}</Text>
                    {w.isMain && w.dirty ? <Text color="warning">{`  ${w.dirty} uncommitted`}</Text> : null}
                  </Text>
                  {!w.isMain && (
                    <Text wrap="truncate-end" color={n.tone === 'warn' ? 'warning' : undefined} dimColor={n.tone === 'dim'}>
                      {`   ${n.text}`}
                    </Text>
                  )}
                  {!w.isMain && w.branch && w.ahead === 0 && !w.dirty && (
                    // One worktree, by its branch: hexa refuses it if anything of its own would be lost.
                    <Box flexDirection="row" gap={1} marginLeft={3}>
                      <RunAction k={`rm-${w.branch}`} label="remove this worktree" variant="secondary" argv={['hexa', 'dev', 'worktree', 'remove', w.branch]} />
                      <Text dimColor wrap="truncate-end">{`hexa dev worktree remove ${w.branch}`}</Text>
                    </Box>
                  )}
                  {v.showPaths && <Text wrap="truncate-middle" dimColor>{`   ${short(w.path, s.project)}`}</Text>}
                </Box>
              )
            })}
            <Button
              key="paths"
              label={v.showPaths ? 'hide paths' : 'show paths'}
              hotkey="p"
              plain
              dimColor
              onPress={() => setView($, { showPaths: !v.showPaths })}
            />
          </Section>

          <Section title="Decisions (ADRs)" about={"how much of what the ADRs decided is built, from evidence."} note={b ? `${b.adrs} ADRs` : 'unavailable'}>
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
        </Box>
      )
    }

    // ── inbox
    const inboxTab = () => (
      <Box flexDirection="column">
        <Section title="Waiting for you" note={waiting ? `${waiting}` : 'nothing'}>
          {waiting === 0 && <Text dimColor>Nothing needs your approval. New ADRs and specs to accept appear here.</Text>}
          {s.pending.map(p => (
            <Box flexDirection="column" marginBottom={1}>
              <Text wrap="truncate-end">
                <Text color="permission">{'◆ '}</Text>
                <Text bold>{p.kind === 'spec' ? `Spec ${p.id}` : p.id}</Text>
                <Text dimColor>
                  {p.kind === 'spec' ? `  ${p.scenarios ?? '?'} scenarios to check` : p.kind === 'amend' ? '  sealed test edit to review' : '  decision to accept'}
                </Text>
              </Text>
              <Text wrap="truncate-end">{`  ${p.title}`}</Text>
              <Box flexDirection="row" gap={1} paddingLeft={2}>
                <Button
                  key={`review-${p.kind}-${p.id}`}
                  label={p.kind === 'spec' ? 'Read scenarios & accept' : p.kind === 'amend' ? 'Review the diff & record' : 'Read & accept'}
                  variant="primary"
                  onPress={() => (p.kind === 'amend' ? openAmend($, p.id, p.file ?? '') : p.kind === 'spec' ? openSpec($, p.id) : openAdr($, p.id))}
                />
              </Box>
            </Box>
          ))}
        </Section>
        <Section title="Recent activity" note={notes.length ? `${notes.length}` : 'none yet'}>
          {notes.length === 0 && <Text dimColor>Changes appear here as they happen: runs finishing, ADRs built, steps done, commits.</Text>}
          {notes.slice(0, Math.max(5, rows - 12 - waiting * 4)).map(n => (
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
      const room = Math.max(6, rows - 24 - (c ? 6 : 0))
      const tone = (l: Risk['level']) => (l === 'outward' ? 'error' : l === 'git' ? 'warning' : l === 'blocked' ? 'error' : 'suggestion')
      const verbPage = pageOf(cat, 0, SELECT_MAX)
      return (
        <Box flexDirection="column">
          {s.next && !rv.running && !c && (
            <Box flexDirection="row" gap={1}>
              <Text dimColor>Next step:</Text>
              <Text bold wrap="truncate-end">{s.next.command}</Text>
              <RunAction k="run-next" label="Run it" hotkey="g" variant="primary" argv={splitArgs(s.next!.command)} />
            </Box>
          )}

          {c && (
            <Box flexDirection="column" borderStyle="round" borderColor={tone(c.risk.level)} paddingX={1} marginTop={1}>
              <Text bold color={tone(c.risk.level)}>
                {c.risk.level === 'blocked' ? 'Not from here' : c.risk.level === 'outward' ? 'This sends something out' : c.risk.level === 'git' ? 'This changes the repository' : 'This writes files'}
              </Text>
              <Text bold wrap="wrap">{joinArgs(c.argv)}</Text>
              <Text dimColor wrap="wrap">{c.risk.why}</Text>
              <Box flexDirection="row" gap={1} marginTop={1}>
                {c.risk.level !== 'blocked' && (
                  <Button key="confirm-run" label={c.inClaude ? 'Send to Claude' : 'Run'} variant="primary" onPress={() => (c.inClaude ? askClaude($, c.argv) : startRun($, c.argv))} />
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
              onSubmit={(text: string) => requestRun($, [...splitArgs(v.cmdVerb), ...splitArgs(text)])}
            />
            {picked && (
              <Box flexDirection="column" paddingLeft={2}>
                <Text dimColor wrap="wrap">{picked.does}</Text>
                <Text dimColor wrap="truncate-end">{picked.usage}</Text>
                <Box flexDirection="row" gap={1}>
                  <Button key="verb-help" label="help" plain dimColor onPress={() => requestRun($, [...splitArgs(v.cmdVerb), '--help'])} />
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
                    <Box flexDirection="row" gap={1}>
                      <RunAction k={`suggest-${i}`} label="run" variant={i === 0 ? 'primary' : 'secondary'} argv={splitArgs(cmd)} />
                      <Text wrap="wrap">{cmd}</Text>
                    </Box>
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

    // ── features
    const featuresTab = () => {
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

    // ── to finish
    const finishTab = () => (
      <Box flexDirection="column">
        <Text dimColor wrap="wrap">Open work hexa finish found, each with the command that closes it.</Text>
        {s.finish.length === 0 && <Text color="success">Nothing left open.</Text>}
        {s.finish.map((f, i) => {
          const cmd = f.fix.replace(/^[^:]*:\s*/, '')
          const { what, path } = splitPath(f.what, s.project)
          return (
            <Box flexDirection="column" marginTop={1}>
              <Text wrap="wrap">
                <Text color="warning">{'□ '}</Text>
                {what}
              </Text>
              {path && <Text dimColor wrap="truncate-middle">{`  in ${path}`}</Text>}
              <Box flexDirection="row" gap={1} paddingLeft={2}>
                <Text color="suggestion" wrap="truncate-end">{cmd}</Text>
                {/^hexa\s/.test(cmd) && (
                  <RunAction k={`fin-run-${i}`} label="run" plain argv={splitArgs(cmd)} />
                )}
                <Button key={`fin-${i}`} label="copy" plain dimColor onPress={(p: J) => copy($, cmd, p.surface)} />
              </Box>
            </Box>
          )
        })}
      </Box>
    )

    return (
      <Box flexDirection="column">
        {head}
        {tabBar}
        {v.tab === 'overview' && overview()}
        {v.tab === 'work' && workTab()}
        {v.tab === 'run' && runTab()}
        {v.tab === 'inbox' && inboxTab()}
        {v.tab === 'features' && featuresTab()}
        {v.tab === 'finish' && finishTab()}
        <Box flexDirection="row" gap={1} marginTop={1}>
          <Button key="refresh" label="refresh" hotkey="r" plain dimColor onPress={() => refresh($)} />
          <Button key="help" label={v.showHelp ? 'hide what each section is' : 'what is each section?'} hotkey="?" plain dimColor onPress={() => setView($, { showHelp: !v.showHelp })} />
        </Box>
        {footer}
      </Box>
    )
  })
}
