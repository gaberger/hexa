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

// ── §3 lanes

test('S06 an ADR lane holds its steps, checklist, running work and button', async ($, on) => {
  W = world({
    release: {
      ...world().release,
      open: [
        ITEM('ADR-X', 'Lane of X', 'hexa spec tests ADR-X --crate hexa-cli', PROGRESS(15, 5, 0, 1), ['10 of 15 scenarios have no test', 'built 0 of 1']),
        ITEM('ADR-Y', 'Lane of Y', 'hexa spec verify ADR-Y --built'),
      ],
    },
    files: filesFor([['ADR-X', 'Lane of X'], ['ADR-Y', 'Lane of Y']]),
    ps: '  42  75 /x/bin/hexa do run "build ADR-X lanes" --file hexa-cli/src/x.rs --evidence cargo test\n',
  })
  W.status.loop = loopOn('ADR-X', [
    { title: 'Seal the tests', status: 'done' },
    { title: 'Draw the lanes', status: 'done' },
    { title: 'Harden the lanes', status: 'doing' },
    { title: 'Ship the lanes', status: 'todo' },
  ])
  engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await mount($)
  try {
    const lane = laneOf(await rootOf(ui), 'ADR-X', ['ADR-Y'])
    expect(lane).not.toBeNull()
    const t = textOf(lane)
    expect(t).toContain('tests 5/15')
    expect(t).toContain('2/4')
    for (const step of ['Seal the tests', 'Draw the lanes', 'Harden the lanes', 'Ship the lanes']) expect(t).toContain(step)
    expect(t).toContain('do run')
    // The lane is ADR-X's alone: Y's lane holds none of it.
    const other = textOf(laneOf(await rootOf(ui), 'ADR-Y', ['ADR-X']))
    expect(other).not.toContain('2/4')
    expect(other).not.toContain('do run')
  } finally {
    await ui.unmount()
  }
})

test('S07 a done ADR is folded into one line', async ($, on) => {
  W = world({
    release: {
      ...world().release,
      done_items: [{ adr: 'ADR-2', title: 'Two done' }, { adr: 'ADR-3', title: 'Three done' }],
      open: [ITEM('ADR-1', 'One open', 'hexa spec verify ADR-1 --built')],
    },
    files: filesFor([['ADR-1', 'One open'], ['ADR-2', 'Two done'], ['ADR-3', 'Three done']]),
  })
  engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await mount($)
  try {
    const shown = items(await rootOf(ui)).map(i => i.text)
    const folded = shown.filter(t => t.includes('✓ 2 ready'))
    expect(folded.length).toBe(1)
    expect(folded[0]).toContain('ADR-2')
    expect(folded[0]).toContain('ADR-3')
    // Not two open lanes: neither id is on a line of its own.
    expect(shown.filter(t => t.includes('ADR-2') && !t.includes('ADR-3'))).toEqual([])
    expect(shown.filter(t => t.includes('ADR-3') && !t.includes('ADR-2'))).toEqual([])
  } finally {
    await ui.unmount()
  }
})

/** A seeded generator, so a property run is the same on every machine. */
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

const LANES: [string, string][] = [
  ['ADR-11', 'Lane Alpha'], ['ADR-12', 'Lane Bravo'], ['ADR-13', 'Lane Charlie'], ['ADR-14', 'Lane Delta'], ['ADR-15', 'Lane Echo'],
]

/** An open release of five ADRs, with asks and supervisor items naming some of them; the set waiting on the person. */
function laneWorld(seed: number): { w: World; waiting: Set<string> } {
  const r = rng(seed)
  const w = world({ files: filesFor(LANES) })
  w.release.open = LANES.map(([id, title]) => ITEM(id, title, `hexa spec verify ${id} --built`, PROGRESS(4, 4, 0, 2), ['built 0 of 2']))
  const waiting = new Set<string>()
  w.asks = []
  const items: any[] = []
  for (const [id] of LANES) {
    const roll = r()
    if (roll < 0.25) {
      w.asks.push({ id: `q-${id}`, adr: id, question: `${id}: go ahead?`, options: [{ label: 'Yes', command: '' }, { label: 'No', command: '' }] })
      waiting.add(id)
    } else if (roll < 0.45) {
      items.push({ adr: id, class: 'person', why: `${id} waits on a decision`, action: { kind: 'report', command: '' } })
      waiting.add(id)
    }
  }
  w.supervise.last.items = items
  const loop = pick(r, [null, ...LANES.map(l => l[0])])
  if (loop) w.status.loop = loopOn(loop, [{ title: 'Build', status: 'doing' }])
  w.ps = pick(r, ['', `  42  75 /x/bin/hexa do run "x" --file a.rs --evidence t ${LANES[2]![0]}\n`])
  return { w, waiting }
}

test('S08 each ADR appears once, and lanes waiting on the person come first', async ($, on) => {
  engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  let checked = 0
  for (let seed = 1; seed <= 16; seed++) {
    const { w, waiting } = laneWorld(seed)
    W = w
    const ui = await mount($)
    try {
      const shown = items(await rootOf(ui)).map(i => i.text)
      // A lane's title line names its id and its title; one per ADR.
      const at = new Map<string, number>()
      for (const [id, title] of LANES) {
        const lines = shown.map((t, i) => [t, i] as const).filter(([t]) => t.includes(id) && t.includes(title))
        expect(lines.length).toBe(1)
        at.set(id, lines[0]![1])
      }
      const wait = LANES.map(l => l[0]).filter(id => waiting.has(id))
      const rest = LANES.map(l => l[0]).filter(id => !waiting.has(id))
      if (wait.length && rest.length) {
        expect(Math.max(...wait.map(id => at.get(id)!))).toBeLessThan(Math.min(...rest.map(id => at.get(id)!)))
        checked++
      }
    } finally {
      await ui.unmount()
    }
  }
  // The seeds must exercise the ordering, or the property was never tested.
  expect(checked).toBeGreaterThan(3)
})

// ── §4 needs under the gauge

/** Where the gauge is: the release's Progress, or the line of cells under it. */
function gaugeAt(shown: Item[]): number {
  return shown.findIndex((i, n) => n > 0 && (i.type === 'Progress' || /^[\s█▓◆░]+$/.test(i.text)) && /[█▓◆░%]|Release/.test(i.text))
}

test('S09 CI failing on main sits under the gauge, not in a lane', async ($, on) => {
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
    expect(fix).toBeGreaterThan(gauge)
    // The CI ✗ line under the gauge, beside its button: the header's own CI is above the gauge.
    const ci = shown.findIndex((i, n) => n > gauge && i.text.includes('CI ✗'))
    expect(ci).toBeGreaterThan(gauge)
    for (const [id, other] of [['ADR-1', 'ADR-2'], ['ADR-2', 'ADR-1']]) {
      const lane = textOf(laneOf(root, id, [other]))
      expect(lane).not.toContain('CI ✗')
      expect(lane).not.toContain('fix it')
    }
  } finally {
    await ui.unmount()
  }
})

const PLACEHOLDER = /<[^>]+>/

test('S10 a command with a placeholder is never offered to run', async ($, on) => {
  const cmd = 'hexa spec tests ADR-X --crate <crate>'
  W = world({
    release: { ...world().release, open: [ITEM('ADR-X', 'Lane of X', cmd, PROGRESS(6, 0, 0, 1), ['6 of 6 scenarios have no test'])] },
    files: {
      '/p/hexa/docs/adrs/ADR-X-x.md': ADR('ADR-X', 'Lane of X', 'Accepted'),
      // Accepted, no test sealed: the next step is to seal them.
      '/p/hexa/docs/specs/ADR-X.json': JSON.stringify({ adr: 'ADR-X', accepted: { by: 'G' }, specs: [{ id: 'S01' }] }),
    },
  })
  W.status.loop = loopOn('ADR-X', [])
  W.status.next = { text: 'seal the tests', command: cmd }
  const seen = engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await mount($)
  try {
    const shown = items(await rootOf(ui))
    expect(shown.filter(i => /▶\s*Now/.test(i.text)).length).toBe(1)
    expect(shown.some(i => i.type === 'Button' && /Ask Claude to fill it in/.test(i.text))).toBe(true)
    expect(shown.filter(i => i.type === 'Button' && PLACEHOLDER.test(i.text))).toEqual([])
    const keys = buttons(await rootOf(ui)).filter(b => !NOT_ACTION(b)).map(keyOf).filter(Boolean)
    expect(keys.length).toBeGreaterThan(0)
    for (const key of keys) {
      await road(ui)
      if (!(await ui.find({ type: 'Button', key } as any))) continue
      await ui.press({ key })
      for (let i = 0; i < 4; i++) await settle()
      // A Confirm the press opened is pressed too: no route may reach the command.
      const confirm = buttons(await rootOf(ui)).find(CONFIRM)
      if (confirm) {
        await ui.press({ key: keyOf(confirm) })
        for (let i = 0; i < 4; i++) await settle()
      }
    }
    expect([...seen.spawned, ...seen.ran].filter(c => PLACEHOLDER.test(c))).toEqual([])
    expect(seen.copied.filter(c => PLACEHOLDER.test(c))).toEqual([])
    expect(seen.prompts.filter(p => /^Run `[^`]*<[^>]+>[^`]*`/.test(p))).toEqual([])
  } finally {
    await ui.unmount()
  }
})

test('S11 there is exactly one ▶ Now, and at most 5 needs under the gauge', async ($, on) => {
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
      if (causes > 5) expect(shown.some(t => /and \d+ more/.test(t))).toBe(true)
    } finally {
      await ui.unmount()
    }
  }
})

// ── §5 one-press buttons

/** Mounts a release whose one open ADR offers `command`, and finds the lane button that runs it. */
async function laneButtons(ui: any, id: string): Promise<string[]> {
  const lane = laneOf(await rootOf(ui), id, ['ADR-Z'])
  return buttons(lane).filter(b => !NOT_ACTION(b) && !CONFIRM(b)).map(keyOf).filter(Boolean)
}

test('S12 a press runs at once and its row shows the result', async ($, on) => {
  W = world({
    release: {
      ...world().release,
      open: [ITEM('ADR-X', 'Lane of X', 'hexa spec verify ADR-X --built', PROGRESS(12, 12, 0, 1), ['built 0 of 1']), ITEM('ADR-Z', 'Lane of Z', 'hexa spec verify ADR-Z --built')],
    },
    files: filesFor([['ADR-X', 'Lane of X'], ['ADR-Z', 'Lane of Z']]),
  })
  SCRIPT = [{ match: /^hexa spec verify ADR-X --built$/, outcome: { out: 'ADR-X: 12 of 12 scenarios pass; built 1 of 1\n', err: '', code: 0, hold: true } }]
  held = []
  const seen = engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await mount($)
  try {
    const before = await selectedTab(ui)
    const button = buttons(laneOf(await rootOf(ui), 'ADR-X', ['ADR-Z'])).find(b => textOf(b).includes('spec verify ADR-X --built'))
    expect(button).toBeDefined()
    await ui.press({ key: keyOf(button) })
    for (let i = 0; i < 4; i++) await settle()
    // No Confirm: it is running already.
    expect(buttons(await rootOf(ui)).filter(CONFIRM)).toEqual([])
    expect([...seen.spawned, ...seen.ran]).toContain('hexa spec verify ADR-X --built')
    const lane = () => rootOf(ui).then(r => textOf(laneOf(r, 'ADR-X', ['ADR-Z'])))
    expect(await lane()).toMatch(/◌ running…/)
    release()
    for (let i = 0; i < 6; i++) await settle()
    const done = await lane()
    expect(done).toMatch(/✓[^\n]*12 of 12/)
    expect(done).not.toMatch(/◌ running…/)
    expect(await selectedTab(ui)).toBe(before)
  } finally {
    release()
    SCRIPT = []
    await ui.unmount()
  }
})

test('S13 a refusal stays on the row that was pressed', async ($, on) => {
  const refusal = 'ADR-X has 3 scenarios with no test'
  W = world({
    release: {
      ...world().release,
      open: [ITEM('ADR-X', 'Lane of X', 'hexa spec verify ADR-X --built', PROGRESS(12, 9, 0, 1), ['3 of 12 scenarios have no test']), ITEM('ADR-Z', 'Lane of Z', 'hexa spec verify ADR-Z --built')],
    },
    files: filesFor([['ADR-X', 'Lane of X'], ['ADR-Z', 'Lane of Z']]),
  })
  SCRIPT = [{ match: /^hexa spec verify ADR-X --built$/, outcome: { out: '', err: `error: ${refusal}\n`, code: 1, hold: false } }]
  const seen = engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await mount($)
  try {
    const before = await selectedTab(ui)
    const keys = await laneButtons(ui, 'ADR-X')
    expect(keys.length).toBeGreaterThan(0)
    for (const key of keys) {
      if ([...seen.spawned, ...seen.ran].some(c => c.includes('spec verify ADR-X'))) break
      await ui.press({ key })
      for (let i = 0; i < 6; i++) await settle()
    }
    expect([...seen.spawned, ...seen.ran].some(c => c.includes('spec verify ADR-X'))).toBe(true)
    const row = async () => {
      let hit: any = null
      walk(laneOf(await rootOf(ui), 'ADR-X', ['ADR-Z']), x => {
        if (x.type === 'Text' && textOf(x).includes(refusal)) hit = hit ?? x
      })
      return hit
    }
    const shown = await row()
    expect(shown).not.toBeNull()
    expect(textOf(shown)).toContain('✗')
    // In red: the line, or a part of it holding the reason.
    let red = false
    walk(shown, x => {
      if (x.type === 'Text' && /red|error/i.test(String(x.props?.color ?? '')) && textOf(x).length > 0) red = true
    })
    expect(red).toBe(true)
    expect(await selectedTab(ui)).toBe(before)
    // The same state: it stays.
    await ui.press({ key: 'refresh' })
    for (let i = 0; i < 6; i++) await settle()
    expect(await row()).not.toBeNull()
    // The state changes: the refusal goes.
    W.release.open[0] = ITEM('ADR-X', 'Lane of X', 'hexa spec verify ADR-X --built', PROGRESS(12, 12, 0, 1), ['built 0 of 1'])
    W.status.git.head = 'def5678'
    await ui.press({ key: 'refresh' })
    for (let i = 0; i < 6; i++) await settle()
    expect(await row()).toBeNull()
  } finally {
    SCRIPT = []
    await ui.unmount()
  }
})

test('S14 only outward-facing and discarding verbs ask to confirm', async ($, on) => {
  const confirmed = ['git push github main', 'hexa pr open --send', 'hexa supervise install', 'hexa self-update', 'hexa dev worktree remove agent/x --discard']
  const atOnce = ['hexa spec verify ADR-X --built', 'hexa release check 26.12.3', 'hexa dev worktree remove agent/x', 'hexa analyze .', 'hexa spec accept ADR-X']
  const seen = engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  for (const cmd of [...confirmed, ...atOnce]) {
    W = world({
      release: { ...world().release, open: [ITEM('ADR-X', 'Lane of X', cmd), ITEM('ADR-Z', 'Lane of Z', 'hexa adr board')] },
      files: filesFor([['ADR-X', 'Lane of X'], ['ADR-Z', 'Lane of Z']]),
    })
    let ui = await mount($)
    const keys = await laneButtons(ui, 'ADR-X')
    await ui.unmount()
    expect(keys.length).toBeGreaterThan(0)
    let ranAtOnce = false
    let ranAfterConfirm = false
    for (const key of keys) {
      seen.spawned.length = 0
      seen.ran.length = 0
      seen.prompts.length = 0
      ui = await mount($)
      try {
        if (!(await ui.find({ type: 'Button', key } as any))) continue
        await ui.press({ key })
        for (let i = 0; i < 4; i++) await settle()
        const ran = () => seen.spawned.includes(cmd) || seen.ran.includes(cmd) || seen.prompts.some(p => p.includes(cmd))
        if (ran()) {
          ranAtOnce = true
          continue
        }
        const confirm = buttons(await rootOf(ui)).find(b => /^confirm-run$/.test(keyOf(b)) || /^\s*Confirm\b/.test(labelOf(b)))
        if (!confirm) continue
        await ui.press({ key: keyOf(confirm) })
        for (let i = 0; i < 4; i++) await settle()
        if (ran()) ranAfterConfirm = true
      } finally {
        await ui.unmount()
      }
    }
    if (confirmed.includes(cmd)) {
      expect([cmd, ranAtOnce]).toEqual([cmd, false])
      expect([cmd, ranAfterConfirm]).toEqual([cmd, true])
    } else {
      expect([cmd, ranAfterConfirm]).toEqual([cmd, false])
      expect([cmd, ranAtOnce]).toEqual([cmd, true])
    }
  }
})

// ── §6 the activity strip

test('S15 an answered ask stays where it was answered', async ($, on) => {
  W = world({
    release: { ...world().release, open: [ITEM('ADR-X', 'Lane of X', 'hexa spec verify ADR-X --built'), ITEM('ADR-Z', 'Lane of Z', 'hexa spec verify ADR-Z --built')] },
    files: filesFor([['ADR-X', 'Lane of X'], ['ADR-Z', 'Lane of Z']]),
    asks: [{ id: 'q-x', adr: 'ADR-X', question: 'ADR-X: defer it to the next release?', options: [{ label: 'Yes', command: '' }, { label: 'No', command: '' }] }],
  })
  engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await mount($)
  try {
    const yes = buttons(laneOf(await rootOf(ui), 'ADR-X', ['ADR-Z'])).find(b => /\bYes\b/.test(textOf(b)))
    expect(yes).toBeDefined()
    await ui.press({ key: keyOf(yes) })
    for (let i = 0; i < 6; i++) await settle()
    await ui.press({ key: 'refresh' })
    for (let i = 0; i < 6; i++) await settle()
    const root = await rootOf(ui)
    const lane = laneOf(root, 'ADR-X', ['ADR-Z'])
    expect(textOf(lane)).toContain('✓ answered "Yes"')
    // The strip: a line outside the lane with the answer and its time.
    const inLane = new Set(items(lane).map(i => i.node))
    const strip = items(root).filter(i => !inLane.has(i.node) && /\bYes\b/.test(i.text) && TIME.test(i.text))
    expect(strip.length).toBeGreaterThan(0)
  } finally {
    await ui.unmount()
  }
})

test('S16 the activity strip keeps only the last three', async ($, on) => {
  const answers = ['Alpha', 'Bravo', 'Charlie', 'Delta', 'Echo']
  W = world({
    asks: answers.map((a, i) => ({ id: `q${i + 1}`, question: `Question ${i + 1}?`, options: [{ label: a, command: '' }, { label: 'Skip', command: '' }] })),
  })
  engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  // Five outcomes in the last hour, ten minutes apart: five answered asks.
  const start = Date.parse('1970-01-12T13:00:00Z')
  let ui = await mount($)
  try {
    for (const [i, a] of answers.entries()) {
      NOW = start + (i + 1) * 10 * 60_000 - 5 * 60_000
      const b = buttons(await rootOf(ui)).find(x => new RegExp(`\\b${a}\\b`).test(textOf(x)))
      expect([a, b !== undefined]).toEqual([a, true])
      await ui.press({ key: keyOf(b) })
      for (let k = 0; k < 6; k++) await settle()
    }
  } finally {
    await ui.unmount()
  }
  NOW = Date.parse('1970-01-12T13:50:00Z')
  ui = await mount($)
  try {
    const shown = items(await rootOf(ui)).map(i => i.text)
    for (const a of ['Charlie', 'Delta', 'Echo']) {
      const line = shown.find(t => t.includes(a))
      expect([a, line !== undefined]).toEqual([a, true])
      expect(line).toMatch(TIME)
    }
    for (const a of ['Alpha', 'Bravo']) expect(shown.filter(t => t.includes(a))).toEqual([])
  } finally {
    NOW = Date.parse('1970-01-12T13:50:00Z')
    await ui.unmount()
  }
})

// ── §7 four tabs

test('S17 four tabs, for depth', async ($, on) => {
  W = world()
  engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await mount($)
  try {
    const tabs = tabButtons(await rootOf(ui))
    const names = tabs.map(b => labelOf(b).replace(/^\s*\d\s*[:.]?\s*/, '').trim().split(/\s+/)[0])
    expect(names).toEqual(['Road', 'Work', 'Run', 'Inbox'])
    expect(tabs.map(hotkeyOf)).toEqual(['1', '2', '3', '4'])
  } finally {
    await ui.unmount()
  }
})

test('S18 features and To finish are no longer tabs', async ($, on) => {
  W = world({
    features: { features: [{ feature: 'Release gauge', adr: 'ADR-1', state: 'building', phase: 'P1', release: '26.12.3' }] },
    finish: {
      open: [
        { kind: 'uncommitted', what: '2 files are uncommitted', fix: 'hexa do gate --files a.rs -e t -m m' },
        { kind: 'worktree', what: 'worktree agent/x can be removed', fix: 'hexa dev worktree remove agent/x' },
        { kind: 'unpushed', what: '3 commits are not pushed', fix: 'git push' },
      ],
    },
  })
  engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await mount($)
  try {
    const tabs = tabButtons(await rootOf(ui))
    // Keys 5 and 6 open nothing: no tab answers them.
    expect(tabs.filter(b => ['5', '6'].includes(hotkeyOf(b)))).toEqual([])
    expect(tabs.filter(b => /Features|To finish/i.test(labelOf(b)))).toEqual([])
    // Housekeeping is a count among the needs on Road.
    const shown = items(await rootOf(ui)).map(i => i.text)
    expect(shown.some(t => /housekeeping/i.test(t) && /\b3\b/.test(t))).toBe(true)
    // Feature rows are on Work.
    const work = tabs.find(b => /\bWork\b/.test(labelOf(b)))
    expect(work).toBeDefined()
    await ui.press({ key: keyOf(work) })
    await settle()
    expect(items(await rootOf(ui)).some(i => i.text.includes('Release gauge'))).toBe(true)
  } finally {
    await ui.unmount()
  }
})
