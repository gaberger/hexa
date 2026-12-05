import { expect, test } from 'claude-code/testing'

// ADR-2612041155 P2 and P3: the lanes (§3), the needs under the gauge (§4),
// one-press buttons (§5), the activity strip (§6) and the four tabs (§7). One
// test per accepted scenario, S06-S18, written by hand from the scenarios'
// given/when/then and the decision text (docs/specs/ADR-2612041155.json,
// docs/adrs/ADR-2612041155-*.md), not from the code. The harness (the stubbed
// hexa, git, gh and filesystem) is the one adr_2612041155.test.tsx uses.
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
    bodyColumns: 100,
    placement: 'dock',
    scroll: { offset: 0, bodyRows: 600 },
    view: {},
  },
} as const

// ── the world the stubbed hexa, git, gh and filesystem describe; each test sets its own

type World = {
  status: any
  board: any
  features: any
  finish: any
  ps: string
  asks: any[]
  supervise: any
  release: any
  worktrees: string
  porcelain: string
  upstream: string | null
  ghRuns: any[]
  ghJobs: any
  files: Record<string, string>
}

const ADR = (id: string, title: string, status: string) => `# ${id}: ${title}\n\n**Status:** ${status}\n`
const SEALED = (id: string) => JSON.stringify({ adr: id, accepted: { by: 'G' }, sealed: ['t.rs'], specs: [{ id: 'S01', test: 'a::b', red: 'abc' }] })
const PROGRESS = (scenarios: number, tested: number, builtDone: number, builtTotal: number) =>
  ({ scenarios, tested, built_done: builtDone, built_total: builtTotal })

/** A release item, open, with its counts. */
const ITEM = (adr: string, title: string, command: string, progress = PROGRESS(4, 4, 0, 1), missing = ['built 0 of 1']) =>
  ({ adr, title, missing, command, progress })

function filesFor(ids: [string, string][]): Record<string, string> {
  const out: Record<string, string> = {}
  for (const [id, title] of ids) {
    out[`/p/hexa/docs/adrs/${id}-x.md`] = ADR(id, title, 'Accepted')
    out[`/p/hexa/docs/specs/${id}.json`] = SEALED(id)
  }
  return out
}

function world(over: Partial<World> = {}): World {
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
    features: { features: [] },
    finish: { open: [] },
    ps: '',
    asks: [],
    supervise: {
      service: { running: true, pid: '7', state: 'running' },
      pass: 3,
      last: { at: '1970-01-12T13:45:00Z', trigger: 'timer', spent_today_usd: 0.5, actions: [], errors: [], budget_alert: false, items: [] },
    },
    release: {
      version: '26.12.3', is_open: true, latest_tag: '26.12.2', next_version: '26.12.4',
      done_items: [], open: [], deferred_items: [], later: [], unscheduled_adrs: [], unscheduled_workplans: [],
    },
    worktrees: 'worktree /p/hexa\nHEAD abc1234ffff\nbranch refs/heads/main\n',
    porcelain: '',
    upstream: 'aaa1111',
    ghRuns: [{ name: 'CI', status: 'completed', conclusion: 'success', url: 'u1', databaseId: 1 }],
    ghJobs: { jobs: [] },
    files: {},
    ...over,
  }
}

/** A loop on `adr`, with its checklist. */
function loopOn(adr: string, checklist: { title: string; status: string }[]) {
  return {
    session: 'me',
    loops: [{
      session: 'me', this_session: true, alive: true, adr, stage: 'build', gate: 'cargo test -p hexa-cli', age: '1m', worktree: '/p/hexa',
      checklist: checklist.map((c, i) => ({ n: i + 1, ...c })),
    }],
  }
}

let W: World = world()
/** The clock the engine reads, in ms. */
let NOW = Date.parse('1970-01-12T13:50:00Z')

const ok = (stdout: string) => ({ exitCode: 0, stdout, stderr: '', isStdoutTruncated: false, isStderrTruncated: false })
const fail = () => ({ exitCode: 1, stdout: '', stderr: 'unknown', isStdoutTruncated: false, isStderrTruncated: false })

/** An answered ask leaves the list, as hexa ask answer does. */
function answered(argv: readonly string[]) {
  W.asks = W.asks.filter(a => !argv.includes(a.id))
}

function answer(argv: readonly string[]) {
  const cmd = argv.join(' ')
  if (cmd === 'hexa ask list --json') return ok(JSON.stringify(W.asks))
  if (cmd.startsWith('hexa ask answer ')) {
    answered(argv)
    return ok('answered\n')
  }
  if (cmd === 'hexa status --json') return ok(JSON.stringify(W.status))
  if (cmd === 'hexa adr board') return ok(JSON.stringify(W.board))
  if (cmd === 'hexa adr features') return ok(JSON.stringify(W.features))
  if (cmd === 'hexa finish --json') return ok(JSON.stringify(W.finish))
  if (cmd === 'hexa spec list --json') return ok('[]')
  if (cmd === 'hexa --version') return ok('hexa 26.12.2 (1a99fa6)\n')
  if (cmd === 'hexa supervise status --json') return ok(JSON.stringify(W.supervise))
  if (cmd === 'hexa release status --json') return ok(JSON.stringify(W.release))
  if (cmd === 'git --no-optional-locks worktree list --porcelain') return ok(W.worktrees)
  if (cmd === 'git config hexa.person') return ok('Gary\n')
  if (cmd === 'git --no-optional-locks status --porcelain') return ok(W.porcelain)
  if (cmd.includes('rev-parse @{u}')) return W.upstream ? ok(`${W.upstream}\n`) : fail()
  if (cmd.startsWith('gh run list')) return ok(JSON.stringify(W.ghRuns))
  if (cmd.startsWith('gh run view')) return ok(JSON.stringify(W.ghJobs))
  if (cmd.startsWith('ps ')) return ok(W.ps)
  if (cmd.includes('rev-list')) return ok('0\t0\n')
  if (cmd.includes('status --porcelain')) return ok('')
  if (cmd.includes(' diff ')) return ok('')
  if (cmd === 'hexa --help') return ok('Usage: hexa\n\nCommands:\n  status       Where am I\n  spec         Specs\n  help         Print this\n\nOptions:\n')
  if (cmd === 'hexa describe') return ok(JSON.stringify({ verbs: [] }))
  return fail()
}

/** How a spawned command ends: its output, its exit code, and whether it waits for `release()`. */
type Outcome = { out: string; err: string; code: number; hold: boolean }

type Seen = { spawned: string[]; ran: string[]; copied: string[]; prompts: string[] }

/** What the next spawned command matching a pattern does; anything else prints ok and exits 0. */
let SCRIPT: { match: RegExp; outcome: Outcome }[] = []
let held: (() => void)[] = []
const release = () => {
  for (const r of held.splice(0)) r()
}

function engine(on: any): Seen {
  const seen: Seen = { spawned: [], ran: [], copied: [], prompts: [] }
  on('process.spawn', async function* (_: any, e: any) {
    const cmd = e.argv.join(' ')
    seen.spawned.push(cmd)
    if (cmd.startsWith('hexa ask answer ')) answered(e.argv)
    const o = SCRIPT.find(s => s.match.test(cmd))?.outcome
    if (o?.hold) await new Promise<void>(r => held.push(r))
    if (o?.out) yield { stream: 'stdout', text: o.out }
    if (o?.err) yield { stream: 'stderr', text: o.err }
    if (!o) yield { stream: 'stdout', text: 'ok\n' }
    return { value: { code: o?.code ?? 0, signal: null } }
  })
  on('command.register', () => ({ value: { command: 'hexa-panel' } }))
  on('ui.open', () => ({ value: { isPlaced: true } }))
  on('clock.every', () => ({ value: undefined }))
  on('clock.now', () => ({ value: NOW }))
  on('fs.exists', () => ({ value: true }))
  on('session.cwd', () => ({ value: '/p/hexa' }))
  on('process.run', (_: any, e: any) => {
    const cmd = e.argv.join(' ')
    seen.ran.push(cmd)
    const o = SCRIPT.find(s => s.match.test(cmd))?.outcome
    if (o) return { value: { exitCode: o.code, stdout: o.out, stderr: o.err, isStdoutTruncated: false, isStderrTruncated: false } }
    return { value: answer(e.argv) }
  })
  on('fs.list', (_: any, e: any) => {
    const dir = String(e.path ?? e).replace(/\/+$/, '')
    const names = Object.keys(W.files).filter(f => f.slice(0, f.lastIndexOf('/')) === dir).map(f => f.slice(f.lastIndexOf('/') + 1))
    return { value: names.map(name => ({ name, kind: 'file', size: 1 })) }
  })
  on('fs.read', (_: any, e: any) => {
    const path = String(e.path ?? e)
    if (path in W.files) return { value: W.files[path] }
    throw new Error(`no such file: ${path}`)
  })
  on('ui.toast', () => ({ value: undefined }))
  on('ui.notify', () => ({ value: { isSent: true, channel: 'test' } }))
  on('ui.copy', (_: any, e: any) => {
    seen.copied.push(String(e.text ?? e.init?.text ?? ''))
    return { value: { isCopied: true } }
  })
  on('prompt.submit', async (_$: any, e: any) => {
    seen.prompts.push(String(e.text))
    return { drop: 'test' } as any
  })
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
const hotkeyOf = (n: any): string => String(n?.props?.hotkey ?? n?.hotkey ?? '')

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

/** What the screen shows, top to bottom: each outermost Text, Button and Progress, with its text. */
type Item = { type: string; text: string; node: any }
function items(root: any): Item[] {
  const out: Item[] = []
  const visit = (n: any) => {
    if (!n || typeof n !== 'object') return
    if (n.type === 'Text' || n.type === 'Button' || n.type === 'Progress') {
      out.push({ type: n.type, text: textOf(n), node: n })
      return
    }
    for (const c of kids(n)) visit(c)
  }
  visit(root)
  return out
}

function buttons(n: any): any[] {
  const out: any[] = []
  walk(n, x => {
    if (x.type === 'Button') out.push(x)
  })
  return out
}

/** An ADR's lane: of the boxes that name `id` and none of `others`, the one holding the most. */
function laneOf(root: any, id: string, others: string[]): any | null {
  let best: any = null
  walk(root, x => {
    if (x.type !== 'Box') return
    const t = textOf(x)
    if (!t.includes(id) || others.some(o => o !== id && t.includes(o))) return
    if (!best || t.length > textOf(best).length) best = x
  })
  return best
}

const tabButtons = (root: any) => buttons(root).filter(b => /^tab-/.test(keyOf(b)))
const NOT_ACTION = (b: any) => /^tab-/.test(keyOf(b)) || ['refresh', 'help'].includes(keyOf(b)) || /^[▾▸]/.test(labelOf(b).trim())
const CONFIRM = (b: any) => /^confirm/.test(keyOf(b)) || /^\s*Confirm\b/.test(labelOf(b))

/** Opens the pane on Road, the first tab: by its label, else the key the Overview had. */
async function mount($: any): Promise<any> {
  const ui = await $.ui.mount({ ...PANE, surface: 'terminal' })
  await ui.press({ key: 'refresh' })
  await settle()
  await road(ui)
  return ui
}

async function road(ui: any) {
  const tab = tabButtons(await rootOf(ui)).find(b => /\bRoad\b/.test(labelOf(b)))
  await ui.press({ key: tab ? keyOf(tab) : 'tab-overview' })
  await settle()
}

/** Which tab is selected: the tab button drawn as primary. */
async function selectedTab(ui: any): Promise<string | null> {
  const t = tabButtons(await rootOf(ui)).find(b => b.props?.variant === 'primary')
  return t ? keyOf(t) : null
}

const TIME = /\b\d{1,2}:\d{2}\b|\b\d+\s*(s|m|min|h)\b|\bago\b|\bjust now\b/

function rng(seed: number) {
  let a = seed >>> 0
  return () => {
    a = (a + 0x6d2b79f5) >>> 0
    let t = a
    t = Math.imul(t ^ (t >>> 15), t | 1)
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61)
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296
  }
}
const pick = <T,>(r: () => number, xs: readonly T[]): T => xs[Math.floor(r() * xs.length)]!


// ── §4 needs above the gauge (ADR-2612041155, re-accepted at f45904b: S09 and S11 say above, not under)


/** Where the gauge is: the release's Progress, or the line of cells under it. */
function gaugeAt(shown: Item[]): number {
  return shown.findIndex((i, n) => n > 0 && (i.type === 'Progress' || /^[\s█▓◆░]+$/.test(i.text)) && /[█▓◆░%]|Release/.test(i.text))
}


test('S09 CI failing on main sits above the gauge, not in a lane', async ($, on) => {
  W = world({
    upstream: 'bbb2222',
    ghRuns: [{ name: 'CI', status: 'completed', conclusion: 'failure', url: 'u2', databaseId: 2 }],
    ghJobs: { jobs: [{ name: 'gates', status: 'completed', conclusion: 'failure', steps: [] }] },
    release: {
      ...world().release,
      open: [ITEM('ADR-1', 'One open', 'hexa spec verify ADR-1 --built'), ITEM('ADR-2', 'Two open', 'hexa spec verify ADR-2 --built')],
    },
    files: filesFor([['ADR-1', 'One open'], ['ADR-2', 'Two open']]),
  })
  engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await mount($)
  try {
    const root = await rootOf(ui)
    const shown = items(root)
    const gauge = gaugeAt(shown)
    expect(gauge).toBeGreaterThan(0)
    const fix = shown.findIndex(i => i.type === 'Button' && /Ask Claude to fix it/.test(i.text))
    expect(fix).toBeGreaterThan(0)
    expect(fix).toBeLessThan(gauge)
    // The CI ✗ line above the gauge, under the header (the header, at 0, has its own CI).
    const ci = shown.findIndex((i, n) => n > 0 && i.text.includes('CI ✗'))
    expect(ci).toBeGreaterThan(0)
    expect(ci).toBeLessThan(gauge)
    for (const [id, other] of [['ADR-1', 'ADR-2'], ['ADR-2', 'ADR-1']]) {
      const lane = textOf(laneOf(root, id, [other]))
      expect(lane).not.toContain('CI ✗')
      expect(lane).not.toContain('fix it')
    }
  } finally {
    await ui.unmount()
  }
})


test('S11 there is exactly one ▶ Now, and at most 5 needs above the gauge', async ($, on) => {
  engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  for (let seed = 1; seed <= 12; seed++) {
    const r = rng(seed)
    const causes = pick(r, [0, 1, 4, 5, 6, 9, 14])
    W = world({ files: filesFor([['ADR-1', 'One open']]) })
    W.release = pick(r, [
      { ...world().release, open: [ITEM('ADR-1', 'One open', 'hexa spec verify ADR-1 --built')] },
      { ...world().release, version: null, is_open: false, open: [], unscheduled_adrs: [{ adr: 'ADR-1', title: 'One open' }] },
    ])
    W.supervise.last.items = Array.from({ length: causes }, (_, i) =>
      ({ adr: null, class: 'person', why: `cause-${i + 1} needs a look`, action: { kind: 'report', command: '' } }))
    W.status.next = pick(r, [null, { text: 'check the tests', command: 'hexa spec verify ADR-1' }])
    if (pick(r, [true, false])) W.status.loop = loopOn('ADR-1', [{ title: 'Build', status: 'doing' }])
    const ui = await mount($)
    try {
      const shown = items(await rootOf(ui)).map(i => i.text)
      expect(shown.filter(t => /▶\s*Now/.test(t)).length).toBe(1)
      const listed = new Set<number>()
      for (const t of shown) for (const m of t.matchAll(/cause-(\d+)/g)) listed.add(Number(m[1]))
      expect(listed.size).toBeLessThanOrEqual(5)
      const all = items(await rootOf(ui))
      const g = gaugeAt(all)
      if (g >= 0) for (const [n, i] of all.entries()) if (/cause-\d+/.test(i.text)) expect(n).toBeLessThan(g)
      if (causes > 5) expect(shown.some(t => /and \d+ more/.test(t))).toBe(true)
    } finally {
      await ui.unmount()
    }
  }
})

