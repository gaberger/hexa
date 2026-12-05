import { expect, test } from 'claude-code/testing'

// ADR-2612041155 P1: the health header (§1) and the release gauge (§2), one
// test per accepted scenario, written from the scenarios' given/when/then
// (docs/specs/ADR-2612041155.json), not from the code.
import * as panel from '../hooks/register'

const P: any = panel

const PANE = {
  plugin: 'hexa-panel',
  component: 'Pane',
  requestId: 'hexa',
  props: {
    title: 'hexa',
    isFocused: false,
    bodyColumns: 80,
    placement: 'dock',
    scroll: { offset: 0, bodyRows: 400 },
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
const SEALED_SPEC = JSON.stringify({ adr: 'ADR-1', accepted: { by: 'G' }, sealed: ['t.rs'], specs: [{ id: 'S01', test: 'a::b', red: 'abc' }] })

function world(over: Partial<World> = {}): World {
  return {
    status: {
      ok: true,
      project: '/p/hexa',
      git: { repo: true, branch: 'main', head: 'abc1234', upstream: 'github/main', ahead: 0, behind: 0, dirty: 0 },
      loop: {
        session: 'me',
        loops: [
          {
            session: 'me', this_session: true, alive: true, adr: 'ADR-1', stage: 'build', gate: 'cargo test -p hexa-cli',
            age: '1m', worktree: '/p/hexa',
            checklist: [
              { n: 1, title: 'Seal tests', status: 'done' },
              { n: 2, title: 'Build it', status: 'doing' },
            ],
          },
        ],
      },
      runs: [],
      agents: [],
      tasks: [],
      next: { text: 'check the tests', command: 'hexa spec verify ADR-1' },
    },
    board: {
      summary: { percent: 50, built: 1, units: 2, drift: 0, by_state: { building: 1 } },
      adrs: [{ id: 'ADR-1', title: 'ADR-1: The thing', state: 'building', units: { done: 1, total: 2 } }],
    },
    features: { features: [] },
    finish: { open: [] },
    ps: '  42  75 /x/bin/hexa analyze /p/hexa\n',
    asks: [],
    supervise: {
      service: { running: true, pid: '7', state: 'running' },
      pass: 3,
      last: {
        at: '1970-01-12T13:45:00Z', trigger: 'timer', spent_today_usd: 1.25, actions: [], errors: [], budget_alert: false,
        items: [
          { adr: 'ADR-5', class: 'person', why: 'it records no gate', action: { kind: 'report', command: 'add a `## Gate` section to ADR-5' } },
          { adr: 'ADR-6', class: 'waiting', why: 'its gate was not run this pass', action: { kind: 'report', command: '' } },
        ],
      },
    },
    release: {
      version: '26.12.2', is_open: true, latest_tag: '26.12.1', next_version: '26.12.3',
      done_items: [{ adr: 'ADR-2', title: 'Two' }],
      open: [{ adr: 'ADR-1', title: 'The thing', missing: ['not built'], command: 'hexa spec verify ADR-1' }],
      deferred_items: [], later: [], unscheduled_adrs: [{ adr: 'ADR-4', title: 'Four' }], unscheduled_workplans: [],
    },
    worktrees: 'worktree /p/hexa\nHEAD abc1234ffff\nbranch refs/heads/main\n',
    porcelain: '',
    upstream: null,
    ghRuns: [],
    ghJobs: { jobs: [] },
    files: {
      '/p/hexa/docs/adrs/ADR-1-the-thing.md': ADR('ADR-1', 'The thing', 'Accepted'),
      '/p/hexa/docs/specs/ADR-1.json': SEALED_SPEC,
    },
    ...over,
  }
}

let W: World = world()

const ok = (stdout: string) => ({ exitCode: 0, stdout, stderr: '', isStdoutTruncated: false, isStderrTruncated: false })
const fail = () => ({ exitCode: 1, stdout: '', stderr: 'unknown', isStdoutTruncated: false, isStderrTruncated: false })

function answer(argv: readonly string[]) {
  const cmd = argv.join(' ')
  if (cmd === 'hexa ask list --json') return ok(JSON.stringify(W.asks))
  if (cmd.startsWith('hexa ask answer ')) return ok('answered\n')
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
  if (cmd.includes('rev-list')) return ok('0\t3\n')
  if (cmd.includes('status --porcelain')) return ok('')
  if (cmd.includes(' diff ')) return ok('')
  if (cmd === 'hexa --help') return ok('Usage: hexa\n\nCommands:\n  status       Where am I\n  spec         Specs\n  help         Print this\n\nOptions:\n')
  if (cmd === 'hexa describe') return ok(JSON.stringify({ verbs: [] }))
  return fail()
}

type Seen = { spawned: string[]; copied: string[]; prompts: string[] }

function engine(on: any): Seen {
  const seen: Seen = { spawned: [], copied: [], prompts: [] }
  on('process.spawn', async function* (_: any, e: any) {
    seen.spawned.push(e.argv.join(' '))
    yield { stream: 'stdout', text: 'ok\n' }
    return { value: { code: 0, signal: null } }
  })
  on('command.register', () => ({ value: { command: 'hexa-panel' } }))
  on('ui.open', () => ({ value: { isPlaced: true } }))
  on('clock.every', () => ({ value: undefined }))
  on('clock.now', () => ({ value: 1_000_000 }))
  on('fs.exists', () => ({ value: true }))
  on('session.cwd', () => ({ value: '/p/hexa' }))
  on('process.run', (_: any, e: any) => ({ value: answer(e.argv) }))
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


/** Every Text on the screen, in order. */
async function texts(ui: any): Promise<string[]> {
  return ((await ui.findAll({ type: 'Text' })) as any[]).map(t => String(t.text ?? ''))
}

async function open$($: any, on: any, columns = 80) {
  engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await $.ui.mount({ ...PANE, props: { ...PANE.props, bodyColumns: columns }, surface: 'terminal' })
  await ui.press({ key: 'tab-overview' })
  return ui
}

const CALM = () => world({
  ps: '',
  asks: [],
  upstream: 'aaa1111',
  ghRuns: [{ name: 'CI', status: 'completed', conclusion: 'success', url: 'u1', databaseId: 1 }],
  ghJobs: { jobs: [] },
  supervise: { service: { running: true, pid: '7', state: 'running' }, pass: 3, last: { at: '1970-01-12T13:45:00Z', trigger: 'timer', spent_today_usd: 0.5, actions: [], errors: [], budget_alert: false, items: [] } },
})

const TROUBLE = () => {
  const w = CALM()
  w.upstream = 'bbb2222'
  w.ghRuns = [{ name: 'CI', status: 'completed', conclusion: 'failure', url: 'u2', databaseId: 2 }]
  w.ghJobs = { jobs: [{ name: 'gates', status: 'completed', conclusion: 'failure', steps: [] }] }
  w.status = { ...w.status, git: { ...w.status.git, ahead: 4 } }
  w.ps = '  42  75 /x/bin/hexa do run t\n  43  12 /x/bin/hexa spec verify ADR-1\n'
  w.asks = [{ id: 'q1', question: 'Ship it?', options: [{ label: 'Yes', command: 'hexa release check 26.12.3' }] }]
  return w
}

test('S01 a healthy header needs no reading', async ($, on) => {
  W = CALM()
  const ui = await open$($, on)
  const first = (await texts(ui))[0] ?? ''
  for (const part of ['hexa 26.12.2', 'CI ✓', 'sup ●', 'main ✓', '⚙0', '◆0']) expect(first).toContain(part)
  await ui.unmount()
})

test('S02 a failing part of the header says what failed', async ($, on) => {
  W = TROUBLE()
  const ui = await open$($, on)
  const first = (await texts(ui))[0] ?? ''
  for (const part of ['CI ✗ gates', 'main ↑4', '⚙2', '◆1']) expect(first).toContain(part)
  expect(first).not.toContain('CI ✓')
  await ui.unmount()
})

test('S03 the header is always first, one line at 60 columns or more and at most two below', async ($, on) => {
  // The engine is set up once: the harness takes hooks only before the first call.
  W = CALM()
  engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  for (const make of [CALM, TROUBLE]) {
    for (const columns of [40, 48, 59, 60, 80, 120]) {
      W = make()
      const ui = await $.ui.mount({ ...PANE, props: { ...PANE.props, bodyColumns: columns }, surface: 'terminal' })
      await ui.press({ key: 'refresh' })
      await ui.press({ key: 'tab-overview' })
      const t = await texts(ui)
      expect(t[0] ?? '').toContain('CI ')
      if (columns >= 60) expect(t[0] ?? '').toContain('◆')
      else expect(`${t[0]}\n${t[1]}`).toContain('◆')
      await ui.unmount()
    }
  }
})

test('S04 the open release is a gauge with one cell per ADR', async ($, on) => {
  W = CALM()
  W.release = {
    version: '26.12.3', is_open: true, latest_tag: '26.12.2', next_version: '26.12.4',
    done_items: [{ adr: 'ADR-2', title: 'Two' }],
    open: [
      { adr: 'ADR-1', title: 'The thing', missing: ['10 of 15 scenarios have no test', 'built 0 of 1'], command: 'hexa spec tests ADR-1 --crate hexa-cli --only S06', progress: { scenarios: 15, tested: 5, built_done: 0, built_total: 1 } },
      { adr: 'ADR-3', title: 'Three', missing: ['spec not accepted'], command: 'hexa spec accept ADR-3', progress: { scenarios: 4, tested: 0, built_done: 0, built_total: 1 } },
    ],
    deferred_items: [], later: [], unscheduled_adrs: [], unscheduled_workplans: [],
  }
  const ui = await open$($, on)
  const t = await texts(ui)
  // A Progress is drawn as text on the terminal: the bar's own line names the release and its share.
  const all = JSON.stringify(((await ui.findAll({})) as any[]).map((x: any) => x.label ?? x.text ?? ''))
  expect(/Release 26\.12\.3[^"]*%/.test(all)).toBe(true)
  const cells = t.find(x => x.includes('█') && x.includes('▓') && x.includes('◆'))
  expect(cells).toBeDefined()
  expect(t.some(x => x.includes('1 of 3 ADRs ready'))).toBe(true)
  expect(t.some(x => x.includes('v26.12.2 shipped'))).toBe(true)
  await ui.unmount()
})

test('S05 with no release open, the screen offers to start one with the furthest-along ADRs', async ($, on) => {
  W = CALM()
  W.release = { version: null, is_open: false, latest_tag: '26.12.2', next_version: '26.12.3', done_items: [], open: [], deferred_items: [], later: [],
    unscheduled_adrs: [{ adr: 'ADR-7', title: 'Seven' }, { adr: 'ADR-8', title: 'Eight' }, { adr: 'ADR-9', title: 'Nine' }], unscheduled_workplans: [] }
  W.board = {
    summary: { percent: 30, built: 3, units: 6, drift: 0, by_state: { building: 2 } },
    adrs: [
      { id: 'ADR-7', title: 'Seven', state: 'building', units: { done: 2, total: 3 } },
      { id: 'ADR-8', title: 'Eight', state: 'accepted', units: { done: 0, total: 1 } },
      { id: 'ADR-9', title: 'Nine', state: 'building', units: { done: 1, total: 2 } },
    ],
  }
  const ui = await open$($, on)
  expect((await texts(ui)).some(x => /no release is open/i.test(x))).toBe(true)
  expect(await ui.find({ key: 'rel-start-ADR-7' })).toBeDefined()
  expect(await ui.find({ key: 'rel-start-ADR-9' })).toBeDefined()
  expect(await ui.find({ key: 'rel-start-ADR-8' })).toBeUndefined()
  const all = JSON.stringify(((await ui.findAll({})) as any[]).map((x: any) => x.label ?? x.text ?? ''))
  expect(/ADRs ready/.test(all)).toBe(false)
  await ui.unmount()
})
