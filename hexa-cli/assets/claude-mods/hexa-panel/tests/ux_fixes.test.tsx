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

const SNAP = (over: any = {}): any => ({
  at: 0, project: '/p', person: 'Gary', error: null, tree: null,
  git: { branch: 'main', head: 'abc', upstream: '', ahead: 0, behind: 0, dirty: 0 },
  procs: [], runs: [], tasks: [], subagents: [], otherLoops: [], worktrees: [], board: null, next: null,
  pending: [], features: [], finish: [], loopIsPrevious: false,
  loop: { session: 'me', adr: 'ADR-1', stage: 'build', gate: 'cargo test', age: '', alive: true, thisSession: true, worktree: '/p', checklist: [] },
  ...over,
})

// ── A. noise: the pane sees its own polls

test('A1 the pane\'s own polls, hexa\'s internal verbs and the supervisor service are not work in flight', () => {
  const ps = [
    '  10     1   7200 /x/bin/hexa supervise serve',
    '  11     1      1 /x/bin/hexa dev worktree cleanup --json',
    '  12     1      0 /x/bin/hexa __hexa-confine bash -c x',
    '  13     1      0 /x/bin/hexa --version',
    '  14     1      0 /x/bin/hexa ask list --json',
    '  15     1      0 /x/bin/hexa describe',
    '  16     1      0 /x/bin/hexa release status --json',
    '  17     1      0 /x/bin/hexa do run --help',
    '  20     1     75 /x/bin/hexa spec verify ADR-1',
    '  21     1     12 /x/bin/hexa do run t',
  ].join('\n')
  expect(P.parsePs(ps).map((p: any) => p.args)).toEqual(['hexa spec verify ADR-1', 'hexa do run t'])
})

test('A1 a hexa process working in another project is not this project\'s work', () => {
  const procs = [
    { pid: 20, secs: 9, args: 'hexa do run t' },
    { pid: 21, secs: 9, args: 'hexa harden src' },
    { pid: 22, secs: 9, args: 'hexa analyze .' },
    { pid: 23, secs: 9, args: 'hexa spec tests ADR-1 --crate x', supervisor: true },
  ]
  const cwds = P.parseCwds("'/proc/20/cwd' -> '/p/hexa/sub'\n'/proc/21/cwd' -> '/elsewhere/app'\n'/proc/22/cwd' -> '/p/.agents/x'\n'/proc/23/cwd' -> '/home/u/.hexa/sv'\n")
  expect(cwds.get(21)).toBe('/elsewhere/app')
  const kept = P.inProject(procs, cwds, ['/p/hexa', '/p/.agents/x']).map((p: any) => p.pid)
  // The supervisor's own jobs run in its own worktree and stay.
  expect(kept).toEqual([20, 22, 23])
  // Nothing known about where they run: all stay.
  expect(P.inProject(procs, new Map(), ['/p/hexa']).length).toBe(4)
})

test('A2 a run that started is not news; one that finished says how long it ran, and a blink is not news', () => {
  const base: any = SNAP({ at: 0, procs: [{ pid: 1, secs: 70, args: 'hexa harden x' }, { pid: 2, secs: 1, args: 'hexa analyze .' }] })
  const after: any = SNAP({ at: 5_000, procs: [{ pid: 3, secs: 0, args: 'hexa do run t' }] })
  const notes = P.diff(base, after)
  const texts = notes.map((n: any) => n.text)
  expect(texts.filter((t: string) => /^Started/.test(t))).toEqual([])
  expect(texts).toContain('Finished: harden x (1m)')
  // Seen for 6s in all: a poll, not work.
  expect(texts.filter((t: string) => /analyze/.test(t))).toEqual([])
  // A process finishing is history, not something the person did.
  expect(notes.find((n: any) => /harden/.test(n.text))?.outcome).toBeFalsy()
})

test('A3 a stage that ticks off several steps is one note', () => {
  const steps = (status: string) => [1, 2, 3].map(n => ({ n, title: `Step ${n}`, status }))
  const before: any = SNAP({ loop: { ...SNAP().loop, checklist: steps('todo') } })
  const after: any = SNAP({ loop: { ...SNAP().loop, checklist: steps('done') } })
  const notes = P.diff(before, after).filter((n: any) => /Step/.test(n.text))
  expect(notes.length).toBe(1)
  expect(notes[0].text).toContain('Step 1')
  expect(notes[0].text).toContain('Step 3')
})

test('A3 an acceptance made from the pane is noted once, not again when the next read sees it', async ($, on) => {
  W = world({ files: { '/p/hexa/docs/adrs/ADR-9-x.md': ADR('ADR-9', 'Nine', 'Proposed') } })
  W.board = { summary: { percent: 0, built: 0, units: 1, drift: 0, by_state: { proposed: 1 } }, adrs: [{ id: 'ADR-9', title: 'ADR-9: Nine', state: 'proposed', units: { done: 0, total: 1 } }] }
  engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await mount($)
  try {
    expect(await ui.find({ type: 'Button', key: 'acc-adr-ADR-9' } as any)).toBeDefined()
    // hexa records it: the next read lists the ADR as accepted.
    W.board = { ...W.board, adrs: [{ ...W.board.adrs[0], state: 'accepted' }] }
    await ui.press({ key: 'acc-adr-ADR-9' })
    for (let i = 0; i < 6; i++) await settle()
    await refreshed(ui)
    await ui.press({ key: 'tab-inbox' })
    await settle()
    // The inbox's own lines end in "… ago"; the activity strip's in a clock time.
    const said = shown(await rootOf(ui)).map(i => i.text).filter(t => /ADR-9 accepted/.test(t) && /ago$/.test(t))
    expect(said.length).toBe(1)
  } finally {
    await ui.unmount()
  }
})

test('A4 the Inbox tab counts only what failed, and the activity strip only what the person did', async ($, on) => {
  W = world({ ps: '  42  75 /x/bin/hexa harden src\n' })
  engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await mount($)
  try {
    W.ps = ''
    await refreshed(ui)
    const root = await rootOf(ui)
    const inboxTab = buttons(root).find(b => keyOf(b) === 'tab-inbox')
    expect(labelOf(inboxTab)).toBe('Inbox')
    // A finished harden is in the inbox's history, not on the strip.
    expect(shown(root).map(i => i.text).filter(t => /Finished/.test(t))).toEqual([])
    // A run the person started and hexa refused is counted.
    SCRIPT = [{ match: /^hexa spec verify ADR-1$/, outcome: { out: '', err: 'error: S03 fails\n', code: 1 } }]
    W.status.next = { text: 'check', command: 'hexa spec verify ADR-1' }
    await refreshed(ui)
    await ui.press({ key: 'tab-run' })
    await ui.press({ key: 'run-next' })
    for (let i = 0; i < 8; i++) await settle()
    const tab = buttons(await rootOf(ui)).find(b => keyOf(b) === 'tab-inbox')
    expect(labelOf(tab)).toBe('Inbox (1 failed)')
  } finally {
    SCRIPT = []
    await ui.unmount()
  }
})

// ── B. suggestions and buttons hexa refuses, or that mislead

const WORK = (over: any = {}) => ({ adr: 'ADR-1', title: 'x', status: 'accepted', spec: 'sealed', scenarios: 4, sealed: ['t.rs'], pending: 0, ...over })

test('B1 a close-out step is closed by hexa loop stage done, and a land step waits until everything is on main', () => {
  const close = { n: 2, title: 'Close ADR-1', status: 'doing', closeout: 'close' }
  const land = { n: 1, title: 'Land on main', status: 'doing', closeout: 'land' }
  expect(P.doneArgv(close)).toEqual(['hexa', 'loop', 'stage', 'done'])
  expect(P.doneArgv({ n: 3, title: 'Build', status: 'doing' })).toEqual(['hexa', 'loop', 'task', 'done', '3'])
  const s = SNAP({ work: WORK(), loop: { ...SNAP().loop, checklist: [{ ...land, status: 'done' }, close] } })
  // Ticking the close step by hand is refused until the ADR is Completed: the pane says so first.
  expect(P.blockedReason(['hexa', 'loop', 'task', 'done', '2'], s, [], 0)).toMatch(/stage done/)
  const unlanded = SNAP({ finish: [{ kind: 'unlanded', what: 'agent/x: 2 commits not on main', fix: 'land it: hexa dev worktree merge agent/x --force' }], loop: { ...SNAP().loop, checklist: [land] } })
  expect(P.blockedReason(['hexa', 'loop', 'task', 'done', '1'], unlanded, [], 0)).toMatch(/not on main|land/i)
  expect(P.blockedReason(['hexa', 'loop', 'stage', 'done'], unlanded, [], 0)).toMatch(/not on main|land/i)
  const dirty = SNAP({ finish: [{ kind: 'uncommitted', what: '2 files are uncommitted', fix: 'hexa do gate --files a -e t -m m' }] })
  expect(P.blockedReason(['hexa', 'loop', 'stage', 'done'], dirty, [], 0)).toMatch(/uncommitted/)
})

test('B1 the checklist offers to close the ADR, never to tick its close-out step', async ($, on) => {
  W = world({ files: { '/p/hexa/docs/adrs/ADR-1-x.md': ADR('ADR-1', 'One', 'Accepted'), '/p/hexa/docs/specs/ADR-1.json': SEALED('ADR-1') } })
  W.release.open = [{ adr: 'ADR-1', title: 'One', missing: ['built 0 of 1'], command: 'hexa spec verify ADR-1 --built' }]
  W.status.loop = loopOn('ADR-1', [{ title: 'Build', status: 'done' }, { title: 'Close ADR-1', status: 'doing', closeout: 'close' }])
  engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await mount($)
  try {
    const bs = buttons(await rootOf(ui))
    expect(bs.filter(b => /mark .*done/.test(labelOf(b)))).toEqual([])
    expect(bs.some(b => /Close ADR-1/.test(labelOf(b)) && /stage done/.test(labelOf(b)))).toBe(true)
  } finally {
    await ui.unmount()
  }
})

test('B2 Land and close offers hexa loop stage done when hexa says it is next', () => {
  const g = P.guide(SNAP({ work: WORK(), board: { builtIds: ['ADR-1'] }, next: { text: 'move to done', command: 'hexa loop stage done' } }))
  expect(g.steps.find((x: any) => x.state === 'now')?.label).toBe('Land and close')
  expect(g.now.action).toMatchObject({ kind: 'run', argv: ['hexa', 'loop', 'stage', 'done'] })
})

test('B3 a supervisor report keeps its kind, and a read-only one runs in the pane under its own command', async ($, on) => {
  const sv = P.parseSupervisor({ service: { running: true, pid: '1' }, pass: 1, last: { items: [{ adr: null, class: 'person', why: 'run run-20261205T101010Z-ab12cd (harden) was flagged: turn-cap', action: { kind: 'report', command: 'hexa spend --runs' } }] } })
  expect(sv.forYou[0].kind).toBe('report')
  expect(P.plainWhy(sv.forYou[0].why)).toBe('a harden run was flagged: turn-cap')
  W = world()
  W.supervise.last.items = [{ adr: null, class: 'person', why: 'run run-20261205T101010Z-ab12cd (harden) was flagged: turn-cap', action: { kind: 'report', command: 'hexa spend --runs' } }]
  const seen = engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  for (const tab of ['tab-overview', 'tab-work']) {
    const ui = await mount($, tab)
    try {
      const bs = buttons(await rootOf(ui))
      expect(bs.filter(b => /^\s*do it\s*$/i.test(labelOf(b)))).toEqual([])
      const b = bs.find(x => /hexa spend --runs/.test(labelOf(x)))
      expect([tab, b !== undefined]).toEqual([tab, true])
      seen.spawned.length = 0
      seen.prompts.length = 0
      await ui.press({ key: keyOf(b) })
      for (let i = 0; i < 6; i++) await settle()
      expect(seen.spawned).toContain('hexa spend --runs')
      expect(seen.prompts).toEqual([])
    } finally {
      await ui.unmount()
    }
  }
})

test('B4 an acceptance the supervisor hands over is the person\'s, and stage done is offered only in its own loop', () => {
  expect(P.svAction({ adr: 'ADR-5', why: 'its spec is drafted', next: 'hexa spec accept ADR-5' })).toEqual({ kind: 'accept', target: { kind: 'spec', id: 'ADR-5' } })
  expect(P.svAction({ adr: 'ADR-5', why: 'built', next: 'hexa loop stage done   # under ADR-5' }, 'ADR-5')).toEqual({ kind: 'run', argv: ['hexa', 'loop', 'stage', 'done'] })
  const other = P.svAction({ adr: 'ADR-5', why: 'built', next: 'hexa loop stage done   # under ADR-5' }, 'ADR-9')
  expect(other.kind).toBe('ask')
  expect(other.text).toContain('ADR-5')
  expect(other.text).not.toContain('#')
})

test('B5 a next step that is not a hexa command is never run as hexa <it>', async ($, on) => {
  W = world()
  W.status.next = { text: 'the gate is red', command: 'cargo test -p x' }
  const seen = engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await mount($, 'tab-run')
  try {
    await ui.press({ key: 'run-next' })
    for (let i = 0; i < 6; i++) await settle()
    expect(seen.spawned.filter(c => /^hexa cargo/.test(c))).toEqual([])
    expect(seen.spawned).toContain('cargo test -p x')
  } finally {
    await ui.unmount()
  }
})

test('B6 a gate to record is the person\'s to fill in, never run as hexa wrote it', () => {
  const s = P.parseStatus({ next: { kind: 'record-gate', text: 'record a gate', command: "hexa loop gate 'cargo test --test my_feature'" }, loop: { loops: [] } }, 'me')
  expect(s.next?.kind).toBe('record-gate')
  const g = P.guide(SNAP({ loop: null, work: null, next: s.next }))
  expect(g.now.action?.kind).toBe('ask')
})

test('B7 a release lane never runs an accept without its reason, nor a verb hexa does not have', async ($, on) => {
  W = world({ files: { '/p/hexa/docs/adrs/ADR-1-x.md': ADR('ADR-1', 'One', 'Proposed'), '/p/hexa/docs/adrs/ADR-2-x.md': ADR('ADR-2', 'Two', 'Accepted') } })
  W.release.open = [
    { adr: 'ADR-1', title: 'One', missing: ['not accepted'], command: 'hexa adr accept ADR-1' },
    { adr: 'ADR-2', title: 'Two', missing: ['the board could not be read'], command: 'hexa adr show ADR-2' },
  ]
  const seen = engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await mount($)
  try {
    for (const b of buttons(await rootOf(ui)).filter(x => /^rel-run-/.test(keyOf(x)))) {
      await ui.press({ key: 'tab-overview' })
      await ui.press({ key: keyOf(b) })
      for (let i = 0; i < 6; i++) await settle()
    }
    const all = [...seen.spawned, ...seen.ran]
    expect(all.filter(c => c === 'hexa adr accept ADR-1' || /^hexa adr show/.test(c))).toEqual([])
    expect(all.some(c => /^hexa adr accept ADR-1 --rationale .+ --by Gary$/.test(c))).toBe(true)
  } finally {
    await ui.unmount()
  }
})

test('B8 a suggestion that waits on something is not offered, and discarding verbs ask first', () => {
  const lines = ['finish it, then: hexa loop task done 3', 'when it arrives: hexa spec verify ADR-1', 'run hexa graph build']
  expect(P.suggestedCommands(lines)).toEqual(['hexa graph build'])
  expect(P.risk(['hexa', 'loop', 'clear']).confirm).toBe(true)
  expect(P.risk(['hexa', 'plan', 'drafts', 'clear']).confirm).toBe(true)
})

test('B9 To finish says whose each item is, never runs a discard, and Road counts only housekeeping as housekeeping', async ($, on) => {
  W = world({
    finish: { open: [
      { kind: 'unpushed', what: '3 commits are not pushed', fix: 'push it: git push' },
      { kind: 'draft', what: '2 draft workplans: a, b', fix: 'discard them: hexa plan drafts clear' },
      { kind: 'orientation', what: 'the code graph is stale', fix: 'hexa graph build' },
      { kind: 'task', what: '[ ] 3 Build it', fix: 'finish it, then: hexa loop task done 3' },
    ] },
  })
  const seen = engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  let ui = await mount($)
  try {
    const t = shown(await rootOf(ui)).map(i => i.text).find(x => /housekeeping/.test(x)) ?? ''
    expect(t).toMatch(/\b4\b/)
    expect(t).toMatch(/1 housekeeping/)
  } finally {
    await ui.unmount()
  }
  ui = await mount($, 'tab-work')
  try {
    for (const b of buttons(await rootOf(ui)).filter(x => /^fin-/.test(keyOf(x)))) {
      await ui.press({ key: 'tab-work' })
      await ui.press({ key: keyOf(b) })
      for (let i = 0; i < 6; i++) await settle()
    }
    expect([...seen.spawned].filter(c => /drafts clear|loop task done/.test(c))).toEqual([])
    expect(shown(await rootOf(ui)).some(i => /yours/i.test(i.text))).toBe(true)
  } finally {
    await ui.unmount()
  }
})

test('B10 a done release says to tag it, without naming a script the project may not have', async ($, on) => {
  W = world()
  W.release.done_items = [{ adr: 'ADR-2', title: 'Two' }]
  engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await mount($)
  try {
    const t = shown(await rootOf(ui)).map(i => i.text).find(x => /is done/.test(x)) ?? ''
    expect(t).toContain('tag v26.12.3')
    expect(t).not.toContain('scripts/release.sh')
  } finally {
    await ui.unmount()
  }
})

test('B11 what the pane tells Claude and the person names commands with what they need', async ($, on) => {
  const g = P.guide(SNAP({ work: WORK({ pending: 2, scenarios: 6 }) }))
  expect(g.now.action.text).toContain('hexa spec red ADR-1')
  expect(g.now.action.text).toMatch(/hexa do gate --expect-red --files/)
  const { board } = P.parseBoard({ summary: { percent: 1, built: 1, units: 1, drift: 1, by_state: {} }, adrs: [{ id: 'ADR-1', state: 'built', drift: ['status-behind-evidence'] }] })
  expect(board.drifted[0].why).not.toMatch(/hexa adr complete closes it/)
  expect(board.drifted[0].why).toContain('hexa loop stage done')
  // A button that hands its command to Claude says so on its row.
  W = world({ files: {} })
  W.status.next = { text: 'check it', command: 'hexa spec verify ADR-1' }
  W.release.open = []
  const seen = engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await mount($)
  try {
    await ui.press({ key: 'guide-act' })
    for (let i = 0; i < 6; i++) await settle()
    expect(seen.prompts.length).toBe(1)
    expect(shown(await rootOf(ui)).some(i => /✓ sent to Claude/.test(i.text))).toBe(true)
  } finally {
    await ui.unmount()
  }
})
