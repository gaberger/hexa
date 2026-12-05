import { expect, test } from 'claude-code/testing'

// The panel UX fixes (2026-12-05 audit: "buggy and confusing, and the
// suggestions don't always work"). Each test names the finding it guards:
// A noise, B suggestions hexa refuses, C state bugs, D clarity.
import * as panel from '../hooks/register'

const P: any = panel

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
  /** Commands whose read fails (exit 1), by exact text. */
  failing: Set<string>
  /** What `stat -c %N /proc/<pid>/cwd …` prints. */
  cwds: string | null
}

const ADR = (id: string, title: string, status: string) => `# ${id}: ${title}\n\n**Status:** ${status}\n`
const SEALED = (id: string) => JSON.stringify({ adr: id, accepted: { by: 'G' }, sealed: ['t.rs'], specs: [{ id: 'S01', test: 'a::b', red: 'abc' }] })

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
    failing: new Set(),
    cwds: null,
    ...over,
  }
}

function loopOn(adr: string, checklist: { title: string; status: string; closeout?: string }[], stage = 'build') {
  return {
    session: 'me',
    loops: [{
      session: 'me', this_session: true, alive: true, adr, stage, gate: 'cargo test -p hexa-cli', age: '1m', worktree: '/p/hexa',
      checklist: checklist.map((c, i) => ({ n: i + 1, ...c })),
    }],
  }
}

let W: World = world()
let NOW = Date.parse('1970-01-12T13:50:00Z')

const ok = (stdout: string) => ({ exitCode: 0, stdout, stderr: '', isStdoutTruncated: false, isStderrTruncated: false })
const fail = () => ({ exitCode: 1, stdout: '', stderr: 'unknown', isStdoutTruncated: false, isStderrTruncated: false })

function answer(argv: readonly string[]) {
  const cmd = argv.join(' ')
  if (W.failing.has(cmd)) return fail()
  if (cmd === 'hexa ask list --json') return ok(JSON.stringify(W.asks))
  if (cmd.startsWith('hexa ask answer ')) {
    W.asks = W.asks.filter(a => !argv.includes(a.id))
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
  if (cmd.startsWith('stat ')) return W.cwds == null ? fail() : ok(W.cwds)
  if (cmd.includes('rev-list')) return ok('0\t0\n')
  if (cmd.includes('status --porcelain')) return ok('')
  if (cmd.includes(' diff ')) return ok('')
  if (cmd.startsWith('hexa adr accept') || cmd.startsWith('hexa spec accept')) return ok('accepted\n')
  if (cmd.startsWith('git add') || cmd.startsWith('git commit')) return ok('')
  if (cmd === 'hexa --help') return ok('Usage: hexa\n\nCommands:\n  status       Where am I\n  spec         Specs\n  loop         The loop\n  help         Print this\n\nOptions:\n')
  if (cmd === 'hexa describe') return ok(JSON.stringify({ verbs: [] }))
  return fail()
}

type Outcome = { out: string; err: string; code: number }
type Seen = { spawned: string[]; ran: string[]; copied: string[]; prompts: string[] }
let SCRIPT: { match: RegExp; outcome: Outcome }[] = []

function engine(on: any): Seen {
  const seen: Seen = { spawned: [], ran: [], copied: [], prompts: [] }
  on('process.spawn', async function* (_: any, e: any) {
    const cmd = e.argv.join(' ')
    seen.spawned.push(cmd)
    const o = SCRIPT.find(s => s.match.test(cmd))?.outcome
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

/** Each outermost Text, Button and Progress, top to bottom. */
function shown(root: any): { type: string; text: string; node: any }[] {
  const out: { type: string; text: string; node: any }[] = []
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

async function mount($: any, tab = 'tab-overview'): Promise<any> {
  const ui = await $.ui.mount({ ...PANE, surface: 'terminal' })
  await ui.press({ key: 'refresh' })
  await settle()
  await ui.press({ key: tab })
  await settle()
  return ui
}

async function refreshed(ui: any) {
  await ui.press({ key: 'refresh' })
  for (let i = 0; i < 4; i++) await settle()
}


// ── The Road as cards (2026-12-05: "this is too hard to read"). Each need is a
// compact card: a one-line title, at most one dim line of detail, its buttons
// on one row; the full question behind "details". One card per thing.

/** The drawn tree as plain text, as a terminal of `cols` columns shows it. */
function plain(n: any, cols: number): string[] {
  const cut = (s: string, w: number) => (s.length > w ? `${s.slice(0, Math.max(0, w - 1))}…` : s)
  const wrapTo = (s: string, w: number) => {
    const out: string[] = []
    for (const para of s.split('\n')) {
      let line = ''
      for (const word of para.split(' ')) {
        if (line && (line + ' ' + word).length > w) {
          out.push(line)
          line = word
        } else line = line ? `${line} ${word}` : word
      }
      out.push(line)
    }
    return out
  }
  const draw = (x: any, w: number): string[] => {
    if (x == null) return []
    if (typeof x === 'string' || typeof x === 'number') return [String(x)]
    const p = x.props ?? {}
    if (x.type === 'Text') {
      const t = textOf(x)
      return p.wrap === 'truncate-end' || p.wrap === 'truncate-middle' ? t.split('\n').map(l => cut(l, w)) : wrapTo(t, w)
    }
    if (x.type === 'Button') return [`[${textOf(x)}]`]
    if (x.type === 'Progress') return [`${labelOf(x)} ${'▰'.repeat(5)}`]
    if (x.type === 'Raster') return [`<raster ${p.columns}x${p.rows}>`]
    if (x.type === 'Input') return [`[${p.label ?? ''}: ______ ]`]
    if (x.type === 'Code' || x.type === 'Markdown') return String(p.source ?? p.text ?? '').split('\n')
    const pad = Number(p.paddingLeft ?? p.paddingX ?? 0) + Number(p.marginLeft ?? 0)
    const border = !!p.borderStyle
    const inner = Math.max(8, w - pad - (border ? 2 + 2 * Number(p.paddingX ?? 0) : 0))
    let lines: string[]
    if (p.flexDirection === 'row') {
      const parts = kids(x).map(c => draw(c, inner).join(' ')).filter(Boolean)
      lines = wrapTo(parts.join(' '), inner)
    } else lines = kids(x).flatMap(c => draw(c, inner))
    if (p.display === 'none') return []
    const top = Number(p.marginTop ?? 0)
    if (border) {
      const bw = Math.min(w - pad, Math.max(...lines.map(l => l.length)) + 2)
      lines = [`╭${'─'.repeat(bw)}╮`, ...lines.map(l => `│ ${l.padEnd(bw - 2)} │`), `╰${'─'.repeat(bw)}╯`]
    }
    return [...Array(top).fill(''), ...lines.map(l => ' '.repeat(pad) + l)]
  }
  return draw(n, cols)
}

const LONG_Q = 'ADR-2612042012: the spec was amended after you accepted it (S06 now says the supervisor may skip a step where it is delegated, and two scenarios were added). Read the 15 scenarios and accept the amended spec if they still say what correct means, or tell me what is wrong with them.'
const LONG_Q2 = 'The supervisor\'s harden run on agent/x stopped at its turn cap after 40 turns. It left 3 commits on its branch that are not on main. Do you want me to land them, drop the branch, or leave it for now?'

/** Gary's screen on 2026-12-05: two long asks, one of them the same spec that waits as a pending acceptance, no release open. */
function garyWorld(): World {
  const w = world({
    files: {
      '/p/hexa/docs/adrs/ADR-2612042012-x.md': ADR('ADR-2612042012', 'Supervisor delegation', 'Accepted'),
      '/p/hexa/docs/specs/ADR-2612042012.json': JSON.stringify({ adr: 'ADR-2612042012', feature: 'Supervisor delegation', specs: Array.from({ length: 15 }, (_, i) => ({ id: `S${i + 1}` })) }),
      '/p/hexa/docs/adrs/ADR-7-x.md': ADR('ADR-7', 'Seven', 'Accepted'),
      '/p/hexa/docs/specs/ADR-7.json': SEALED('ADR-7'),
    },
    asks: [
      { id: 'q-spec', adr: 'ADR-2612042012', question: LONG_Q, options: [{ label: 'Accept the amended spec', command: 'hexa spec accept ADR-2612042012' }, { label: 'Open it to accept', command: 'hexa spec accept ADR-2612042012' }, { label: 'Not now', command: '' }] },
      { id: 'q-run', question: LONG_Q2, options: [{ label: 'Land them', command: 'hexa dev worktree merge agent/x --force' }, { label: 'Drop the branch', command: '' }, { label: 'Leave it', command: '' }] },
    ],
    finish: { open: [
      { kind: 'unpushed', what: '3 commits are not pushed', fix: 'push it: git push' },
      { kind: 'orientation', what: 'the code graph is stale', fix: 'hexa graph build' },
      { kind: 'landed', what: '1 worktree already on main and clean: agent/y (/p/y)', fix: 'remove them: hexa dev worktree cleanup --force' },
    ] },
    release: { version: null, is_open: false, latest_tag: '26.12.2', next_version: '26.12.3', done_items: [], open: [], deferred_items: [], later: [],
      unscheduled_adrs: [{ adr: 'ADR-7', title: 'Seven' }, { adr: 'ADR-8', title: 'Eight' }], unscheduled_workplans: [] },
  })
  w.board = {
    summary: { percent: 40, built: 2, units: 5, drift: 0, by_state: { building: 1, accepted: 1 } },
    adrs: [
      { id: 'ADR-7', title: 'ADR-7: Seven', state: 'building', units: { done: 1, total: 2 } },
      { id: 'ADR-8', title: 'ADR-8: Eight', state: 'accepted', units: { done: 0, total: 1 } },
      { id: 'ADR-2612042012', title: 'ADR-2612042012: Supervisor delegation', state: 'accepted', units: { done: 0, total: 1 } },
    ],
  }
  w.status.loop = loopOn('ADR-7', Array.from({ length: 12 }, (_, i) => ({ title: `Step ${i + 1} of the work`, status: i < 9 ? 'done' : i === 9 ? 'doing' : 'todo' })))
  return w
}

test('Road at 70 columns, as text (printed for the person, asserts nothing of its look)', async ($, on) => {
  W = garyWorld()
  engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await $.ui.mount({ ...PANE, props: { ...PANE.props, bodyColumns: 70 }, surface: 'terminal' })
  try {
    await refreshed(ui)
    await ui.press({ key: 'tab-overview' })
    await settle()
    const lines = plain(await rootOf(ui), 70)
    console.log(`\n──── Road at 70 columns ────\n${lines.join('\n')}\n==== end of Road ====`)
    expect(lines.length).toBeGreaterThan(0)
  } finally {
    await ui.unmount()
  }
})

test('cards: each ask is a card of a title line, one detail line and a row of buttons; the full question is behind details', async ($, on) => {
  W = garyWorld()
  engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await mount($)
  try {
    const root = await rootOf(ui)
    // No line of the screen holds the whole question.
    expect(shown(root).filter(i => i.text.includes(LONG_Q2))).toEqual([])
    // The ask's card: a bordered box holding its buttons.
    let card: any = null
    walk(root, x => {
      if (x.type === 'Box' && x.props?.borderStyle && buttons(x).some(b => keyOf(b) === 'ask-q-run-0')) card = card ?? x
    })
    expect(card).not.toBeNull()
    const texts = shown(card).filter(i => i.type === 'Text')
    expect(texts.length).toBeLessThanOrEqual(2)
    for (const t of texts) expect(t.node.props?.wrap).toBe('truncate-end')
    // Details shows it whole.
    await ui.press({ key: 'details-q-run' })
    await settle()
    expect(shown(await rootOf(ui)).some(i => i.text.includes(LONG_Q2))).toBe(true)
  } finally {
    await ui.unmount()
  }
})

test('cards: an ask that accepts X and X waiting for acceptance are one card', async ($, on) => {
  W = garyWorld()
  engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await mount($)
  try {
    const root = await rootOf(ui)
    expect(buttons(root).some(b => keyOf(b) === 'ask-q-spec-0')).toBe(true)
    // The pending acceptance's own buttons are not drawn beside the ask's.
    expect(buttons(root).filter(b => keyOf(b) === 'acc-spec-ADR-2612042012')).toEqual([])
    expect(shown(root).filter(i => /spec of ADR-2612042012 waits/.test(i.text))).toEqual([])
    // The header counts it once: two asks, one supervisor item none, the pending spec folded in.
    expect(shown(root)[0]!.text).toContain('◆2')
  } finally {
    await ui.unmount()
  }
})

test('D3 with no release open, one line says so and what waits for one', async ($, on) => {
  W = garyWorld()
  engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await mount($)
  try {
    const t = shown(await rootOf(ui)).map(i => i.text)
    expect(t.filter(x => /no release is open/i.test(x)).length).toBe(1)
    expect(t.some(x => /No release is open \(v26\.12\.2 shipped\)\. 2 unbuilt ADRs wait for one/.test(x))).toBe(true)
    expect(t.some(x => /the supervisor has nothing to work on/.test(x))).toBe(false)
    expect(t.some(x => /See the ADRs on Work/.test(x))).toBe(false)
    expect(t.some(x => /No ADR names a release/.test(x))).toBe(false)
  } finally {
    await ui.unmount()
  }
})

test('D1 a long checklist is a bar, the open steps one per line, and the done ones on one line', async ($, on) => {
  W = garyWorld()
  engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await mount($)
  try {
    const t = shown(await rootOf(ui)).map(i => i.text)
    expect(t.some(x => /^checklist [▰▱]+ 9\/12$/.test(x))).toBe(true)
    expect(t.filter(x => /Step (10|11|12) of the work/.test(x) && !/✓/.test(x)).length).toBe(3)
    const done = t.filter(x => /^✓ 9 done: /.test(x))
    expect(done.length).toBe(1)
    expect(done[0]).toContain('Step 1 of the work')
  } finally {
    await ui.unmount()
  }
})

test('D5 the header puts a word after each glyph, and names the branch it reads', async ($, on) => {
  W = garyWorld()
  W.ghRuns = []
  W.supervise = { service: { running: false, pid: null }, pass: 0, last: null }
  W.status.git.branch = 'feat/x'
  W.status.git.dirty = 2
  W.worktrees = 'worktree /p/hexa\nHEAD abc1234ffff\nbranch refs/heads/feat/x\n'
  engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await mount($)
  try {
    const h = shown(await rootOf(ui))[0]!.text
    for (const part of ['CI none', 'sup off', 'feat/x', '◆2 for you', '⚙0 running']) expect(h).toContain(part)
    expect(h).not.toContain('sup ✗')
  } finally {
    await ui.unmount()
  }
})

test('D12 the footer is one line that holds refresh; there is no row of its own for it', async ($, on) => {
  W = garyWorld()
  engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await mount($)
  try {
    const items = shown(await rootOf(ui))
    const last = items[items.length - 1]!
    const refresh = items.find(i => i.type === 'Button' && keyOf(i.node) === 'refresh')
    expect(refresh).toBeDefined()
    // The refresh button sits in the footer's row, beside "updated … ago".
    const at = items.indexOf(refresh!)
    expect(at).toBeGreaterThanOrEqual(items.length - 2)
    expect(`${items[items.length - 2]!.text} ${last.text}`).toMatch(/updated \d+s ago/)
    expect(items.filter(i => /hexa 26\.12\.2/.test(i.text)).length).toBe(1)
  } finally {
    await ui.unmount()
  }
})

test('the release gauge and each lane\'s steps are drawn as colour cells where the surface has them, beside their text', async ($, on) => {
  W = world({ files: { '/p/hexa/docs/adrs/ADR-1-x.md': ADR('ADR-1', 'One', 'Accepted'), '/p/hexa/docs/specs/ADR-1.json': SEALED('ADR-1') } })
  W.release.open = [{ adr: 'ADR-1', title: 'One', missing: ['built 0 of 1'], command: 'hexa spec verify ADR-1 --built' }]
  W.release.done_items = [{ adr: 'ADR-2', title: 'Two' }]
  engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await mount($)
  try {
    const rasters = (await ui.findAll({ type: 'Raster' } as any)) as any[]
    expect(rasters.some(r => r.props?.key === 'gauge')).toBe(true)
    expect(rasters.some(r => r.props?.key === 'pips-ADR-1')).toBe(true)
    const g = rasters.find(r => r.props?.key === 'gauge')
    // columns × rows little-endian u32 triplets, base64.
    expect(atob(g.props.cells).length).toBe(g.props.columns * g.props.rows * 12)
  } finally {
    await ui.unmount()
  }
})
