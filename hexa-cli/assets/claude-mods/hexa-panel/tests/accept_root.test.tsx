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
    CWDS.push({ cmd, cwd: e.cwd ?? e.init?.cwd })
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


// ── An acceptance is recorded in the main checkout whenever it holds the record
// (2026-12-05: Gary accepted ADR-2612042012's spec from the pane and the commit,
// 2a344de, landed in another builder's worktree, because the session had moved
// into it). Another worktree is used only when the record is nowhere else.

const CWDS: { cmd: string; cwd: string | undefined }[] = []

const PENDING = (id: string) => JSON.stringify({ adr: id, feature: id, specs: [{ id: 'S01' }] })
const WT2 = 'worktree /p/hexa\nHEAD abc1234ffff\nbranch refs/heads/main\n\nworktree /p/.agents/x\nHEAD def5678ffff\nbranch refs/heads/agent/x\n'

/** The session has moved into the worktree /p/.agents/x; both checkouts hold the records. */
function movedWorld(): World {
  const w = world({
    worktrees: WT2,
    files: {
      '/p/hexa/docs/specs/ADR-X.json': PENDING('ADR-X'),
      '/p/.agents/x/docs/specs/ADR-X.json': PENDING('ADR-X'),
      '/p/hexa/docs/adrs/ADR-9-x.md': ADR('ADR-9', 'Nine', 'Proposed'),
      '/p/.agents/x/docs/adrs/ADR-9-x.md': ADR('ADR-9', 'Nine', 'Proposed'),
    },
  })
  w.status.project = '/p/.agents/x'
  w.board = { summary: { percent: 0, built: 0, units: 1, drift: 0, by_state: { proposed: 1 } }, adrs: [{ id: 'ADR-9', title: 'ADR-9: Nine', state: 'proposed', units: { done: 0, total: 1 } }] }
  return w
}

const cwdOf = (re: RegExp) => CWDS.filter(c => re.test(c.cmd)).map(c => c.cwd)

test('a spec acceptance is recorded and committed in the main checkout, not the worktree the session moved into', async ($, on) => {
  W = movedWorld()
  CWDS.length = 0
  engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await mount($)
  try {
    expect(await ui.find({ type: 'Button', key: 'acc-spec-ADR-X' } as any)).toBeDefined()
    await ui.press({ key: 'acc-spec-ADR-X' })
    for (let i = 0; i < 10; i++) await settle()
    expect(cwdOf(/^hexa spec accept ADR-X/)).toEqual(['/p/hexa'])
    expect(cwdOf(/^git commit/)).toEqual(['/p/hexa'])
  } finally {
    await ui.unmount()
  }
})

test('an ADR acceptance is recorded in the main checkout when it holds the ADR', async ($, on) => {
  W = movedWorld()
  CWDS.length = 0
  engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await mount($)
  try {
    await ui.press({ key: 'acc-adr-ADR-9' })
    for (let i = 0; i < 10; i++) await settle()
    expect(cwdOf(/^hexa adr accept ADR-9/)).toEqual(['/p/hexa'])
    expect(cwdOf(/^git commit/)).toEqual(['/p/hexa'])
  } finally {
    await ui.unmount()
  }
})
