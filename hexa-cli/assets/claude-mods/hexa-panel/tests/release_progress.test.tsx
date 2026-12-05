import { expect, test } from 'claude-code/testing'

// Ships next shows where the release build stands: for each open ADR, every
// step from accepted to built, done or not, and for the release, how many ADRs
// are done, the check and the tag. Asked for on 2026-12-04: "i need to see an
// overview of where we are in the release build, whats done and what is still
// needed to do".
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

test('each step of an open ADR is named, done or not, from what release status says is missing', () => {
  const steps = (m: string[]) => P.releaseSteps(m).map((s: any) => `${s.done ? '✓' : '○'} ${s.step}${s.detail ? ` (${s.detail})` : ''}`)
  expect(steps(['10 of 15 scenarios have no test', 'built 0 of 1'])).toEqual(['✓ accepted', '✓ spec', '✓ spec accepted', '○ tests (10 of 15 have none)', '○ built (0 of 1)'])
  expect(steps([])).toEqual(['✓ accepted', '✓ spec', '✓ spec accepted', '✓ tests', '✓ built'])
  // Nothing after a missing spec can be done; built is read apart, from the board.
  expect(steps(['no spec', 'built 0 of 2'])).toEqual(['✓ accepted', '○ spec', '○ spec accepted', '○ tests', '○ built (0 of 2)'])
  expect(steps(['not accepted'])).toEqual(['○ accepted', '○ spec', '○ spec accepted', '○ tests', '○ built'])
  expect(steps(['spec changed since it was accepted by G'])).toEqual(['✓ accepted', '✓ spec', '○ spec accepted', '✓ tests', '✓ built'])
  // What hexa says that is none of these is never dropped.
  expect(steps(['the board could not be read (`hexa adr board`)']).at(-1)).toBe('○ the board could not be read (`hexa adr board`)')
})

test('Road shows the steps of each open ADR as pips, and the release steps: ADRs done, check, tag', async ($, on) => {
  W = world({
    release: {
      version: '26.12.3', is_open: true, latest_tag: '26.12.2', next_version: '26.12.4',
      done_items: [{ adr: 'ADR-2', title: 'Two' }],
      open: [{
        adr: 'ADR-1', title: 'The thing', missing: ['10 of 15 scenarios have no test', 'built 0 of 1'], command: 'hexa spec verify ADR-1',
        progress: { scenarios: 15, tested: 5, built_done: 0, built_total: 1 },
      }],
      deferred_items: [], later: [], unscheduled_adrs: [], unscheduled_workplans: [],
    },
  })
  engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await $.ui.mount({ ...PANE, surface: 'terminal' })
  await ui.press({ key: 'tab-overview' })
  // Each open ADR's five steps as pips, tests and built with their counts (ADR-2612041155 §3, §8).
  expect((await ui.find({ type: 'Text', text: /spec ok/ }))?.text).toBe('● accepted  ● spec  ● spec ok  ◐ tests 5/15  ○ built 0/1')
  expect((await ui.find({ type: 'Text', text: /^To ship/ }))?.text).toBe('To ship: 1 ADR to finish, then check, then tag v26.12.3')
  expect(await ui.find({ key: 'rel-run-ADR-1' } as any)).toBeDefined()
  await ui.unmount()
})

test('a release with every ADR done says the next step is the tag', async ($, on) => {
  W = world({
    release: {
      version: '26.12.3', is_open: true, latest_tag: '26.12.2', next_version: '26.12.4',
      done_items: [{ adr: 'ADR-2', title: 'Two' }], open: [],
      deferred_items: [], later: [], unscheduled_adrs: [], unscheduled_workplans: [],
    },
  })
  engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await $.ui.mount({ ...PANE, surface: 'terminal' })
  await ui.press({ key: 'tab-overview' })
  expect((await ui.find({ type: 'Text', text: /is done/ }))?.text).toBe('Everything in 26.12.3 is done. Tag it: scripts/release.sh 26.12.3')
  await ui.unmount()
})

test('the one-line summary of an open ADR uses its counts, and says when the spec waits on the person', () => {
  expect(P.releaseSummary(['10 of 15 scenarios have no test', 'built 0 of 1'], { scenarios: 15, tested: 5, builtDone: 0, builtTotal: 1 })).toBe('spec ✓ · tests 5 of 15 · built 0 of 1')
  expect(P.releaseSummary([])).toBe('spec ✓ · tests ✓ · built ✓')
  expect(P.releaseSummary(['spec not accepted'])).toBe('spec waits on you · tests ✓ · built ✓')
  expect(P.releaseSummary(['not accepted'])).toBe('ADR not accepted · tests · built')
  expect(P.releaseSummary(['the board could not be read'])).toBe('spec ✓ · tests ✓ · built ✓ · the board could not be read')
})

test('a next step that is prose, not a hexa command, is said in words and is never a button', async ($, on) => {
  W = world({
    release: {
      version: '26.12.3', is_open: true, latest_tag: '26.12.2', next_version: '26.12.4',
      done_items: [],
      open: [{ adr: 'ADR-1', title: 'The thing', missing: ['10 of 15 scenarios have no test'], command: 'write a failing test for S06, commit it with `hexa do gate --expect-red`' }],
      deferred_items: [], later: [], unscheduled_adrs: [], unscheduled_workplans: [],
    },
  })
  engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await $.ui.mount({ ...PANE, surface: 'terminal' })
  await ui.press({ key: 'tab-overview' })
  expect(await ui.find({ key: 'rel-run-ADR-1' } as any)).toBeUndefined()
  expect((await ui.find({ type: 'Text', text: /^next: write a failing test/ }))).toBeDefined()
  await ui.unmount()
})
