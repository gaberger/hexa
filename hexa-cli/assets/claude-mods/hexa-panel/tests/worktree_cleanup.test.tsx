import { expect, test } from 'claude-code/testing'

// ADR-2612031730 §5: the panel's Worktrees section marks each worktree with the
// class `hexa dev worktree cleanup --json` gives it, and shows a worktree the
// cleanup removed as removed, never as present. One test per accepted
// scenario, S11, S12 and S15, written by hand from the scenarios'
// given/when/then and the decision text (docs/specs/ADR-2612031730.json,
// docs/adrs/ADR-2612031730-*.md), not from the code. The harness (the stubbed
// hexa, git, gh and filesystem) is the one road_to_release.test.tsx uses.
//
// The cleanup's list, as the stub gives it: `[{ path, branch, class, why }]`,
// class one of Remove, Prune, Ask, Keep (the Rust spec test for S06 reads the
// same shape from the verb).
import * as panel from '../hooks/register'

const P: any = panel
void P

const PANE = {
  plugin: 'hexa-panel',
  component: 'Pane',
  requestId: 'hexa',
  props: {
    title: 'hexa',
    isFocused: false,
    bodyColumns: 120,
    placement: 'dock',
    scroll: { offset: 0, bodyRows: 800 },
    view: {},
  },
} as const

// ── the worktrees, and what cleanup says of each

type Wt = { path: string; branch: string | null; head: string; class: 'Remove' | 'Prune' | 'Ask' | 'Keep'; why: string }

const MAIN: Wt = { path: '/p/hexa', branch: 'main', head: 'abc1234ffff', class: 'Keep', why: 'the main checkout' }
const DONE: Wt = { path: '/p/.agents/done', branch: 'agent/done', head: 'd0d0d0dffff', class: 'Remove', why: 'branch merged and worktree clean' }
const VIEW: Wt = { path: '/home/u/.local/state/hexa/supervise/view-ADR-7', branch: null, head: 'e1e1e1effff', class: 'Remove', why: 'supervisor checkout of a deleted branch' }
const GONE: Wt = { path: '/p/.agents/gone', branch: 'agent/gone', head: 'f2f2f2fffff', class: 'Prune', why: 'its directory is gone' }
const OLD: Wt = { path: '/p/.agents/old', branch: 'agent/old', head: 'a3a3a3affff', class: 'Ask', why: '3 commits not on main, the last 60 days ago' }
const YOUNG: Wt = { path: '/p/.agents/young', branch: 'agent/young', head: 'b4b4b4bffff', class: 'Keep', why: '2 commits not on main, the last today' }
const WIP: Wt = { path: '/p/.agents/wip', branch: 'agent/wip', head: 'c5c5c5cffff', class: 'Keep', why: 'uncommitted changes' }

const EVERY = [MAIN, DONE, VIEW, GONE, OLD, YOUNG, WIP]

/** `git worktree list --porcelain` for a set of worktrees. */
function porcelain(wts: Wt[]): string {
  return wts
    .map(w => {
      const lines = [`worktree ${w.path}`, `HEAD ${w.head}`, w.branch ? `branch refs/heads/${w.branch}` : 'detached']
      if (w.class === 'Prune') lines.push('prunable gitdir file points to non-existent location')
      return lines.join('\n') + '\n'
    })
    .join('\n')
}

const listOf = (wts: Wt[]) => wts.map(w => ({ path: w.path, branch: w.branch, class: w.class, why: w.why }))

/** A word that names a worktree on screen: its branch, else its folder. */
const nameOf = (w: Wt) => w.branch ?? w.path.slice(w.path.lastIndexOf('/') + 1)

// ── the world the stubbed hexa, git, gh and filesystem describe; each test sets its own

type World = {
  status: any
  board: any
  supervise: any
  release: any
  wts: Wt[]
  asks: any[]
}

function world(wts: Wt[]): World {
  return {
    status: {
      ok: true,
      project: '/p/hexa',
      git: { repo: true, branch: 'main', head: 'abc1234', upstream: 'github/main', ahead: 0, behind: 0, dirty: 0 },
      loop: { session: 'me', loops: [] },
      runs: [],
      agents: [],
      tasks: [],
      next: null,
    },
    board: { summary: { percent: 50, built: 1, units: 2, drift: 0, by_state: { building: 1 } }, adrs: [] },
    supervise: {
      service: { running: true, pid: '7', state: 'running' },
      pass: 3,
      last: { at: '1970-01-12T13:45:00Z', trigger: 'timer', spent_today_usd: 0.5, actions: [], errors: [], budget_alert: false, items: [] },
    },
    release: {
      version: '26.12.3', is_open: true, latest_tag: '26.12.2', next_version: '26.12.4',
      done_items: [], open: [], deferred_items: [], later: [], unscheduled_adrs: [], unscheduled_workplans: [],
    },
    wts,
    asks: [],
  }
}

/** The supervisor's pass ran cleanup and removed `gone`: the next refresh sees it so. */
function passRemoved(gone: Wt[]) {
  W.wts = W.wts.filter(w => !gone.includes(w))
  W.supervise = {
    ...W.supervise,
    pass: W.supervise.pass + 1,
    last: {
      ...W.supervise.last,
      at: '1970-01-12T13:49:00Z',
      actions: [{
        key: 'prune-worktrees',
        action: 'hexa dev worktree cleanup --force',
        ok: true,
        removed: gone.map(w => ({ path: w.path, branch: w.branch, class: w.class, why: w.why })),
        out: gone.map(w => `removed ${w.branch ?? '(detached)'} (${w.path}): ${w.why}`).join('\n'),
      }],
    },
  }
}

let W: World = world(EVERY)
/** The clock the engine reads, in ms. */
const NOW = Date.parse('1970-01-12T13:50:00Z')

const ok = (stdout: string) => ({ exitCode: 0, stdout, stderr: '', isStdoutTruncated: false, isStderrTruncated: false })
const fail = () => ({ exitCode: 1, stdout: '', stderr: 'unknown', isStdoutTruncated: false, isStderrTruncated: false })

function answer(argv: readonly string[]) {
  const cmd = argv.join(' ')
  if (cmd.startsWith('hexa dev worktree cleanup') && cmd.includes('--json') && !cmd.includes('--force')) return ok(JSON.stringify(listOf(W.wts)))
  if (cmd === 'hexa ask list --json') return ok(JSON.stringify(W.asks))
  if (cmd === 'hexa status --json') return ok(JSON.stringify(W.status))
  if (cmd === 'hexa adr board') return ok(JSON.stringify(W.board))
  if (cmd === 'hexa adr features') return ok(JSON.stringify({ features: [] }))
  if (cmd === 'hexa finish --json') return ok(JSON.stringify({ open: [] }))
  if (cmd === 'hexa spec list --json') return ok('[]')
  if (cmd === 'hexa --version') return ok('hexa 26.12.2 (1a99fa6)\n')
  if (cmd === 'hexa supervise status --json') return ok(JSON.stringify(W.supervise))
  if (cmd === 'hexa release status --json') return ok(JSON.stringify(W.release))
  if (cmd === 'git --no-optional-locks worktree list --porcelain') return ok(porcelain(W.wts))
  if (cmd === 'git config hexa.person') return ok('Gary\n')
  if (cmd === 'git --no-optional-locks status --porcelain') return ok('')
  if (cmd.includes('rev-parse @{u}')) return ok('aaa1111\n')
  if (cmd.startsWith('gh run list')) return ok(JSON.stringify([{ name: 'CI', status: 'completed', conclusion: 'success', url: 'u1', databaseId: 1 }]))
  if (cmd.startsWith('gh run view')) return ok(JSON.stringify({ jobs: [] }))
  if (cmd.startsWith('ps ')) return ok('')
  if (cmd.includes('rev-list')) return ok('0\t0\n')
  if (cmd.includes('status --porcelain')) return ok(argv.some(a => a === WIP.path) ? ' M a.rs\n' : '')
  if (cmd.includes(' diff ')) return ok('')
  if (cmd === 'hexa --help') return ok('Usage: hexa\n\nCommands:\n  status       Where am I\n  dev          Dev tools\n  help         Print this\n\nOptions:\n')
  if (cmd === 'hexa describe') return ok(JSON.stringify({ verbs: [] }))
  return fail()
}

function engine(on: any): { spawned: string[]; ran: string[] } {
  const seen = { spawned: [] as string[], ran: [] as string[] }
  on('process.spawn', async function* (_: any, e: any) {
    seen.spawned.push(e.argv.join(' '))
    yield { stream: 'stdout', text: 'ok\n' }
    return { value: { code: 0, signal: null } }
  })
  on('command.register', () => ({ value: { command: 'hexa-panel' } }))
  on('ui.open', () => ({ value: { isPlaced: true } }))
  on('clock.every', () => ({ value: undefined }))
  on('clock.now', () => ({ value: NOW }))
  on('fs.exists', (_: any, e: any) => ({ value: !String(e?.path ?? e).startsWith(GONE.path) }))
  on('session.cwd', () => ({ value: '/p/hexa' }))
  on('process.run', (_: any, e: any) => {
    seen.ran.push(e.argv.join(' '))
    return { value: answer(e.argv) }
  })
  on('fs.list', () => ({ value: [] }))
  on('fs.read', (_: any, e: any) => {
    throw new Error(`no such file: ${String(e?.path ?? e)}`)
  })
  on('ui.toast', () => ({ value: undefined }))
  on('ui.notify', () => ({ value: { isSent: true, channel: 'test' } }))
  on('ui.copy', () => ({ value: { isCopied: true } }))
  on('prompt.submit', async () => ({ drop: 'test' }) as any)
  on('tool.call', () => ({ result: {} }))
  return seen
}

const settle = async () => {
  for (let i = 0; i < 50; i++) await Promise.resolve()
}

// ── reading the drawn tree

const kids = (n: any): any[] => (Array.isArray(n?.children) ? n.children : [])
const keyOf = (n: any): string => String(n?.props?.key ?? n?.key ?? '')
const labelOf = (n: any): string => String(n?.props?.label ?? n?.label ?? '')

function walk(n: any, f: (n: any) => void) {
  if (!n || typeof n !== 'object') return
  f(n)
  for (const c of kids(n)) walk(c, f)
}

function textOf(n: any): string {
  if (n == null) return ''
  if (typeof n === 'string' || typeof n === 'number') return String(n)
  if (typeof n.text === 'string') return n.text
  if (n.type === 'Button') return labelOf(n) + kids(n).map(textOf).join('')
  if (n.type === 'Progress') return labelOf(n)
  return kids(n).map(textOf).join('')
}

async function rootOf(ui: any): Promise<any> {
  return ((await ui.findAll({ type: 'Box' } as any)) as any[])[0]
}

/** What the screen shows: each outermost Text, Button and Progress, with its text. */
function shown(root: any): { type: string; text: string; key: string }[] {
  const out: { type: string; text: string; key: string }[] = []
  const visit = (n: any) => {
    if (!n || typeof n !== 'object') return
    if (n.type === 'Text' || n.type === 'Button' || n.type === 'Progress') {
      out.push({ type: n.type, text: textOf(n), key: keyOf(n) })
      return
    }
    for (const c of kids(n)) visit(c)
  }
  visit(root)
  return out
}

/** A worktree's row: of the boxes that name `w` and no other worktree, the one holding the most. */
function rowOf(root: any, w: Wt, others: Wt[]): any | null {
  let best: any = null
  walk(root, x => {
    if (x.type !== 'Box') return
    const t = textOf(x)
    if (!t.includes(nameOf(w)) || others.some(o => o !== w && t.includes(nameOf(o)))) return
    if (!best || t.length > textOf(best).length) best = x
  })
  return best
}

/** Whether `t` names a class as a word, in any case. */
const hasClass = (t: string, cls: string) => new RegExp(`\\b${cls}\\b`, 'i').test(t)

const REMOVED = /\bremoved\b/i

/** Opens the pane, refreshed, on the Work tab, where the worktrees are. */
async function mountWork($: any): Promise<any> {
  const ui = await $.ui.mount({ ...PANE, surface: 'terminal' })
  await ui.press({ key: 'refresh' })
  await settle()
  await ui.press({ key: 'tab-work' })
  await settle()
  return ui
}

async function refreshWork(ui: any) {
  await ui.press({ key: 'refresh' })
  await settle()
  await ui.press({ key: 'tab-work' })
  await settle()
}

/** Every shown line that names `w` and does not say it was removed: the worktree listed as present. */
const presentAs = (root: any, w: Wt) => shown(root).filter(s => s.text.includes(nameOf(w)) && !REMOVED.test(s.text))

/** Buttons that act on `w`: removing, merging or opening a worktree that is no longer there. */
const buttonsFor = (root: any, w: Wt) => shown(root).filter(s => s.type === 'Button' && (s.key.includes(nameOf(w)) || s.text.includes(nameOf(w))))

// ── §5

test('S11 a Remove worktree the cleanup removed is marked removed in the Worktrees section', async ($, on) => {
  W = world([MAIN, DONE, OLD])
  engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await mountWork($)
  try {
    // The pass removes it.
    passRemoved([DONE])
    await refreshWork(ui)
    const root = await rootOf(ui)
    const marks = shown(root).filter(s => s.text.includes(nameOf(DONE)) && REMOVED.test(s.text))
    expect(marks.length).toBeGreaterThan(0)
    // Marked where the worktrees are: beside the worktree still there.
    expect(shown(root).some(s => s.text.includes(nameOf(OLD)))).toBe(true)
  } finally {
    await ui.unmount()
  }
})

test('S12 a removed worktree is not listed as present', async ($, on) => {
  W = world([MAIN, DONE, OLD])
  engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await mountWork($)
  try {
    // Before the pass it was there, classified Remove: what is checked below is its going.
    const before = rowOf(await rootOf(ui), DONE, [OLD])
    expect(before).not.toBeNull()
    expect(hasClass(textOf(before), 'Remove')).toBe(true)
    passRemoved([DONE])
    await refreshWork(ui)
    const root = await rootOf(ui)
    expect(presentAs(root, DONE).map(s => s.text)).toEqual([])
    expect(buttonsFor(root, DONE).map(s => s.key || s.text)).toEqual([])
  } finally {
    await ui.unmount()
  }
})

test('S15 each worktree shows the class and why cleanup gives it, and a removed one is not listed', async ($, on) => {
  W = world(EVERY)
  engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await mountWork($)
  try {
    let root = await rootOf(ui)
    const others = EVERY.filter(w => w !== MAIN)
    for (const w of others) {
      const row = rowOf(root, w, others)
      expect({ worktree: nameOf(w), shown: row !== null }).toEqual({ worktree: nameOf(w), shown: true })
      const t = textOf(row)
      expect({ worktree: nameOf(w), class: hasClass(t, w.class), why: t.includes(w.why) }).toEqual({ worktree: nameOf(w), class: true, why: true })
    }
    // The cleanup removes the Remove and Prune worktrees; the rest keep their class and why.
    const gone = EVERY.filter(w => w.class === 'Remove' || w.class === 'Prune')
    passRemoved(gone)
    await refreshWork(ui)
    root = await rootOf(ui)
    for (const w of gone) expect({ worktree: nameOf(w), present: presentAs(root, w).map(s => s.text) }).toEqual({ worktree: nameOf(w), present: [] })
    const left = W.wts.filter(w => w !== MAIN)
    for (const w of left) {
      const t = textOf(rowOf(root, w, left))
      expect({ worktree: nameOf(w), class: hasClass(t, w.class), why: t.includes(w.why) }).toEqual({ worktree: nameOf(w), class: true, why: true })
    }
  } finally {
    await ui.unmount()
  }
})
