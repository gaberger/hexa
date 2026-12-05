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


// ── An ask whose answer accepts (ADR-2612041155 §5): one press records it.
// Gary pressed "Accept the amended spec" on an ask and nothing was recorded:
// the answer only opened the spec, and the ask stayed open.

const PENDING_SPEC = JSON.stringify({ adr: 'ADR-X', feature: 'x', specs: [{ id: 'S01' }] })

function askWorld(): World {
  return world({
    files: {
      '/p/hexa/docs/adrs/ADR-X-x.md': ADR('ADR-X', 'X', 'Accepted'),
      '/p/hexa/docs/specs/ADR-X.json': PENDING_SPEC,
    },
    asks: [{
      id: 'q-x',
      adr: 'ADR-X',
      question: 'ADR-X: the spec was amended; accept it again?',
      options: [{ label: 'Accept the amended spec', command: 'hexa spec accept ADR-X' }, { label: 'Not now', command: '' }],
    }],
  })
}

/** The ask's buttons on Road, by label. */
async function askButton(ui: any, label: RegExp): Promise<any> {
  return buttons(await rootOf(ui)).find(b => /^ask-q-x-/.test(keyOf(b)) && label.test(labelOf(b)))
}

test('an accepting answer accepts at once as the person, then answers the ask', async ($, on) => {
  W = askWorld()
  const seen = engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await mount($)
  try {
    const b = await askButton(ui, /Accept the amended spec/)
    expect(b).toBeDefined()
    await ui.press({ key: keyOf(b) })
    for (let i = 0; i < 10; i++) await settle()
    const ran = [...seen.ran, ...seen.spawned]
    const accept = ran.findIndex(c => c === 'hexa spec accept ADR-X --by Gary')
    const answered = ran.findIndex(c => c.startsWith('hexa ask answer q-x '))
    expect(accept).toBeGreaterThanOrEqual(0)
    expect(answered).toBeGreaterThan(accept)
    // Never handed to Claude, and no document opened for a second press.
    expect(seen.prompts).toEqual([])
    expect(buttons(await rootOf(ui)).some(x => keyOf(x) === 'back')).toBe(false)
    await refreshed(ui)
    const t = shown(await rootOf(ui)).map(i => i.text)
    expect(t.some(x => /the spec was amended; accept it again\?/.test(x) && !/answered|✓/.test(x))).toBe(false)
    expect(t.some(x => /✓/.test(x) && /ADR-X accepted by Gary/.test(x))).toBe(true)
  } finally {
    await ui.unmount()
  }
})

test('with no person named, an accepting answer runs nothing and says how to name one, on the ask', async ($, on) => {
  W = askWorld()
  W.failing.add('git config hexa.person')
  const seen = engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await mount($)
  try {
    await ui.press({ key: keyOf(await askButton(ui, /Accept the amended spec/)) })
    for (let i = 0; i < 10; i++) await settle()
    expect([...seen.ran, ...seen.spawned].filter(c => /^hexa (spec accept|ask answer)/.test(c))).toEqual([])
    const t = shown(await rootOf(ui)).map(i => i.text)
    expect(t.some(x => /No person is named/.test(x))).toBe(true)
    expect(await askButton(ui, /Accept the amended spec/)).toBeDefined()
  } finally {
    await ui.unmount()
  }
})

test('a refused acceptance leaves the ask open with hexa\'s reason', async ($, on) => {
  W = askWorld()
  W.failing.add('hexa spec accept ADR-X --by Gary')
  const seen = engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await mount($)
  try {
    await ui.press({ key: keyOf(await askButton(ui, /Accept the amended spec/)) })
    for (let i = 0; i < 10; i++) await settle()
    expect([...seen.ran, ...seen.spawned].filter(c => /^hexa ask answer/.test(c))).toEqual([])
    const t = shown(await rootOf(ui)).map(i => i.text)
    expect(t.some(x => /✗/.test(x) && /unknown/.test(x))).toBe(true)
    expect(t.some(x => /accept it again\?/.test(x))).toBe(true)
  } finally {
    await ui.unmount()
  }
})

test('"Open it to accept" still opens the document and runs nothing', async ($, on) => {
  W = askWorld()
  W.asks[0].options[0].label = 'Open it to accept'
  const seen = engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await mount($)
  try {
    await ui.press({ key: keyOf(await askButton(ui, /Open it to accept/)) })
    for (let i = 0; i < 10; i++) await settle()
    expect([...seen.ran, ...seen.spawned].filter(c => /^hexa (spec accept|ask answer)/.test(c))).toEqual([])
    expect(buttons(await rootOf(ui)).some(x => keyOf(x) === 'back')).toBe(true)
  } finally {
    await ui.unmount()
  }
})
