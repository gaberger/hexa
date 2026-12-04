import { expect, test } from 'claude-code/testing'

// ADR-2612040806: the panel's Overview answers what ships next, what needs the
// person and what is running. One test per accepted scenario, written from the
// scenarios' given/when/then (docs/specs/ADR-2612040806.json), not from the code.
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

const settle = async () => {
  for (let i = 0; i < 50; i++) await Promise.resolve()
}

/** Reads the world and opens the pane on the Overview. */
async function open($: any) {
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await $.ui.mount({ ...PANE, surface: 'terminal' })
  await ui.press({ key: 'tab-overview' })
  return ui
}

// ── reading the drawn tree

const kids = (n: any): any[] => (Array.isArray(n?.children) ? n.children : [])

function walk(n: any, f: (n: any) => void) {
  if (!n || typeof n !== 'object') return
  f(n)
  for (const c of kids(n)) walk(c, f)
}

function textOf(n: any): string {
  if (n == null) return ''
  if (typeof n === 'string' || typeof n === 'number') return String(n)
  if (typeof n.text === 'string') return n.text
  if (n.type === 'Button') return String(n.props?.label ?? '') + kids(n).map(textOf).join('')
  return kids(n).map(textOf).join('')
}

/** A section's title: the bold, upper-case first line of a column box. */
function headingOf(n: any): string | null {
  if (n?.type !== 'Box') return null
  const line = kids(n)[0]
  if (line?.type !== 'Text') return null
  const h = kids(line)[0]
  const t = kids(h)
  if (h?.type === 'Text' && h.props?.bold && t.length === 1 && typeof t[0] === 'string' && /^[A-Z][A-Z ()]*$/.test(t[0])) return t[0]
  return null
}

async function rootOf(ui: any): Promise<any> {
  return ((await ui.findAll({ type: 'Box' } as any)) as any[])[0]
}

async function sections(ui: any): Promise<{ title: string; node: any }[]> {
  const out: { title: string; node: any }[] = []
  walk(await rootOf(ui), n => {
    const t = headingOf(n)
    if (t) out.push({ title: t, node: n })
  })
  return out
}

async function section(ui: any, title: string): Promise<any | null> {
  return (await sections(ui)).find(s => s.title === title.toUpperCase())?.node ?? null
}

function texts(n: any): string[] {
  const out: string[] = []
  walk(n, x => {
    if (x.type === 'Text') out.push(textOf(x))
  })
  return out
}

function buttons(n: any): any[] {
  const out: any[] = []
  walk(n, x => {
    if (x.type === 'Button') out.push(x)
  })
  return out
}

/** The deepest box whose text holds every one of `parts`. */
function boxWith(n: any, ...parts: string[]): any | null {
  let hit: any = null
  walk(n, x => {
    if (x.type === 'Box' && parts.every(p => textOf(x).includes(p))) hit = x
  })
  return hit
}

/** The next-step cards on a tree: the guide's "Now (…)" card, and any "Next step" box. */
function nextStepLines(n: any): string[] {
  return texts(n).filter(t => /^Now \(/.test(t) || /^next step$/i.test(t.trim()))
}

const PLACEHOLDER = /<[^>]+>/
const THREE = ['SHIPS NEXT', 'NEEDS YOU', 'RUNNING']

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

/** A world from a seed: any mix of release, asks, supervisor items, processes and loop. */
function anyWorld(seed: number): World {
  const r = rng(seed)
  const w = world()
  w.release = pick(r, [
    w.release,
    { version: null, is_open: false, release: null, done: [], open: [], deferred: [], latest_tag: '26.12.1', unscheduled_adrs: [{ adr: 'ADR-4', title: 'Four' }], unscheduled_workplans: [], later: [] },
    { ...w.release, open: [{ adr: 'ADR-1', title: 'The thing', missing: ['no tests'], command: 'hexa spec tests ADR-1 --crate <crate dir>' }] },
  ])
  w.asks = pick(r, [[], [{ id: 'q1', question: 'Push the commits?', options: [{ label: 'Push', command: 'git push' }, { label: 'Not yet', command: '' }] }]])
  const n = pick(r, [0, 1, 3, 8])
  w.supervise = pick(r, [
    w.supervise,
    { service: { running: false, pid: null }, pass: 0, last: null },
    {
      ...w.supervise,
      last: {
        ...w.supervise.last,
        items: Array.from({ length: n }, (_, i) => ({
          adr: `ADR-${100 + i}`, class: 'person', why: pick(r, ['its gate does not pass on the default branch', 'it records no gate']),
          action: { kind: 'report', command: pick(r, [`hexa spec tests ADR-${100 + i} --crate <crate dir>`, `hexa spec accept ADR-${100 + i}`]) },
        })),
      },
    },
  ])
  w.ps = pick(r, ['', w.ps, `${w.ps}  43  10 /x/bin/hexa harden src --gate x\n`])
  const loops = w.status.loop.loops
  w.status.loop = pick(r, [{ session: 'me', loops }, { session: 'me', loops: [] }, { session: 'me', loops: [], previous: loops[0] }])
  w.status.next = pick(r, [w.status.next, { text: 'seal them', command: 'hexa spec tests ADR-1 --crate <crate dir>' }, null])
  w.finish = pick(r, [{ open: [] }, { open: [{ kind: 'unpushed', what: '2 commits not on github/main', fix: 'push it: git push' }] }])
  w.porcelain = pick(r, ['', ' M src/a.rs\n'])
  return w
}

// ── §1 Overview holds three blocks, in this order, and nothing else

test('S01 overview is three blocks, in order', async ($, on) => {
  W = world({
    asks: [{ id: 'q1', question: 'Push the 5 commits?', options: [{ label: 'Push', command: 'git push' }, { label: 'Not yet', command: '' }] }],
  })
  engine(on)
  const ui = await open($)
  try {
    expect((await sections(ui)).map(s => s.title)).toEqual(THREE)
  } finally {
    await ui.unmount()
  }
})

test('S02 overview carries none of the moved sections', async ($, on) => {
  W = world({
    worktrees: 'worktree /p/hexa\nHEAD abc1234ffff\nbranch refs/heads/main\n\nworktree /p/.agents/x\nHEAD def5678ffff\nbranch refs/heads/agent/x\n',
    porcelain: ' M src/a.rs\n?? scratch.txt\n',
  })
  W.status.agents = [{ agent_id: 'abcdef123456', agent_type: 'hexa-builder', age_secs: 90, in_worktree: true }]
  W.status.tasks = [{ id: 't1', name: 'parser', status: 'running', owner: 'me', leases: ['src/p.rs'] }]
  engine(on)
  const ui = await open($)
  try {
    const titles = (await sections(ui)).map(s => s.title)
    for (const moved of ['LOOP', 'AGENTS', 'SUPERVISOR', 'CI', 'WORKING TREE', 'WORKTREES', 'DECISIONS (ADRS)', 'NEXT STEP']) expect(titles).not.toContain(moved)
    expect(texts(await rootOf(ui)).filter(t => /^next step$/i.test(t.trim()))).toEqual([])
  } finally {
    await ui.unmount()
  }
})

test('S03 no release scoped says so', async ($, on) => {
  W = world({
    release: {
      version: null, is_open: false, release: null, done: [], open: [], deferred: [], latest_tag: '26.12.1', later: [],
      unscheduled_adrs: Array.from({ length: 11 }, (_, i) => ({ adr: `ADR-${20 + i}`, title: `Unscheduled ${i}` })),
      unscheduled_workplans: [],
    },
  })
  engine(on)
  const ui = await open($)
  try {
    const ships = await section(ui, 'Ships next')
    expect(ships).not.toBeNull()
    const lines = texts(ships).filter(t => /no ADR names a release/i.test(t))
    expect(lines.length).toBe(1)
    expect(lines[0]).toMatch(/\b11\b/)
    const bs = buttons(ships)
    expect(bs.length).toBeGreaterThan(0)
    // The button leads to where ADRs are scoped: away from the Overview.
    await ui.press({ key: bs[0].props.key })
    await settle()
    const tab = (await ui.find({ type: 'Button', key: 'tab-overview' } as any)) as any
    expect(tab?.props?.variant).not.toBe('primary')
  } finally {
    await ui.unmount()
  }
})

test('S04 overview is always the three blocks', async ($, on) => {
  engine(on)
  for (let seed = 1; seed <= 12; seed++) {
    W = anyWorld(seed)
    const ui = await open($)
    try {
      const titles = (await sections(ui)).map(s => s.title)
      // Only the three, each at most once, in their order.
      expect(titles.filter(t => !THREE.includes(t))).toEqual([])
      expect(titles).toEqual(THREE.filter(t => titles.includes(t)))
    } finally {
      await ui.unmount()
    }
  }
})

// ── §2 There is one next step, and it comes from guide()

const WORK = (over: any = {}) => ({ adr: 'ADR-X', title: 'x', status: 'accepted', spec: 'sealed', scenarios: 4, sealed: ['t.rs'], pending: 0, ...over })
const SNAP = (over: any = {}): any => ({
  at: 0, project: '/p', person: 'Gary', error: null, tree: null,
  git: { branch: 'main', head: 'abc', upstream: '', ahead: 0, behind: 0, dirty: 0 },
  procs: [], runs: [], tasks: [], subagents: [], otherLoops: [], worktrees: [], board: null, next: null,
  pending: [], features: [], finish: [], loopIsPrevious: false,
  loop: { session: 'me', adr: 'ADR-X', stage: 'build', gate: 'cargo test', age: '', alive: true, thisSession: true, worktree: '/p', checklist: [] },
  ...over,
})

function nowStep(g: any) {
  return g.steps.find((s: any) => s.state === 'now')
}

test('S05 a sealed spec with nothing pending is never told to seal', () => {
  const g = P.guide(SNAP({ work: WORK(), next: { text: 'seal the tests', command: 'hexa spec tests ADR-X --crate <crate dir>' } }))
  expect(nowStep(g)?.label).not.toBe('Seal failing tests')
  const a = g.now.action
  const cmd = a?.kind === 'run' ? a.argv.join(' ') : a?.kind === 'copy' ? a.cmd : ''
  expect(cmd).not.toMatch(/hexa spec tests/)
})

test('S06 there is no second next step', async ($, on) => {
  // The ADR is proposed: guide() asks the person to accept it, while hexa status says to close the stage.
  W = world({ ps: '', files: { '/p/hexa/docs/adrs/ADR-1-the-thing.md': ADR('ADR-1', 'The thing', 'Proposed') } })
  W.status.next = { text: 'move to done', command: 'hexa loop stage done' }
  const expected = P.guide(SNAP({ work: { adr: 'ADR-1', title: 'The thing', status: 'proposed', spec: 'none', scenarios: 0, sealed: [], pending: 0 } })).now.text
  engine(on)
  const ui = await open($)
  try {
    const root = await rootOf(ui)
    expect(nextStepLines(root).length).toBe(1)
    expect(boxWith(root, nextStepLines(root)[0]!, expected)).not.toBeNull()
    expect(texts(root).some(t => t.includes('hexa loop stage done'))).toBe(false)
  } finally {
    await ui.unmount()
  }
})

test("S07 the person's step sits under Needs you", async ($, on) => {
  W = world({ ps: '', files: { '/p/hexa/docs/adrs/ADR-1-the-thing.md': ADR('ADR-1', 'The thing', 'Proposed') } })
  engine(on)
  const ui = await open($)
  try {
    const needs = await section(ui, 'Needs you')
    const running = await section(ui, 'Running')
    expect(needs).not.toBeNull()
    expect(nextStepLines(needs).length).toBe(1)
    expect(nextStepLines(needs)[0]).toMatch(/^Now \(your step/)
    expect(running ? nextStepLines(running).length : 0).toBe(0)
  } finally {
    await ui.unmount()
  }
})

test("S08 the agent's step sits under Running", async ($, on) => {
  // Accepted ADR, sealed spec, nothing pending, not built: building to the tests is the agent's step.
  W = world({ ps: '' })
  engine(on)
  const ui = await open($)
  try {
    const needs = await section(ui, 'Needs you')
    const running = await section(ui, 'Running')
    expect(running).not.toBeNull()
    const lines = nextStepLines(running)
    expect(lines.length).toBe(1)
    expect(needs ? nextStepLines(needs).length : 0).toBe(0)
    const card = boxWith(running, lines[0]!)
    let withButton: any = null
    walk(running, x => {
      if (x.type === 'Box' && textOf(x).includes(lines[0]!) && buttons(x).length) withButton = x
    })
    expect(card).not.toBeNull()
    expect(buttons(withButton).some(b => /ask claude/i.test(String(b.props?.label ?? '')))).toBe(true)
  } finally {
    await ui.unmount()
  }
})

test('S09 guide() gives one step for any snapshot', () => {
  const r = rng(2612040806)
  for (let i = 0; i < 300; i++) {
    const spec = pick(r, ['none', 'draft', 'accepted', 'sealed'] as const)
    const pending = pick(r, [0, 0, 2])
    const work = pick(r, [null, WORK({ status: pick(r, ['proposed', 'accepted', 'completed']), spec, pending, sealed: spec === 'sealed' ? ['t.rs'] : [] })])
    const s = SNAP({
      work,
      next: pick(r, [null, { text: 'seal', command: 'hexa spec tests ADR-X --crate <crate dir>' }, { text: 'done', command: 'hexa loop stage done' }, { text: 'v', command: 'hexa spec verify ADR-X' }]),
      tree: pick(r, [null, { staged: [], unstaged: [], untracked: 0, findings: [{ tone: 'error', text: 'staged by hand', detail: [], fixes: [] }] }]),
      procs: pick(r, [[], [{ pid: 1, secs: 9, args: 'hexa spec tests ADR-X --crate y' }]]),
      pending: pick(r, [[], [{ kind: 'adr', id: 'ADR-9', title: 'x', scenarios: null }]]),
      finish: pick(r, [[], [{ kind: 'unpushed', what: '1 commit not on github/main', fix: 'push it: git push' }]]),
      board: pick(r, [null, { builtIds: ['ADR-X'] }]),
      loop: pick(r, [null, SNAP().loop, { ...SNAP().loop, gate: 'cargo test -p hexa-cli' }]),
    })
    const g = P.guide(s, pick(r, [null, 'hexa refused it']))
    expect(g.steps.filter((x: any) => x.state === 'now').length).toBeLessThanOrEqual(1)
    expect(typeof g.now?.text).toBe('string')
    if (work && work.spec === 'sealed' && work.pending === 0) {
      expect(nowStep(g)?.label).not.toBe('Seal failing tests')
      const a = g.now.action
      const cmd = a?.kind === 'run' ? a.argv.join(' ') : a?.kind === 'copy' ? a.cmd : ''
      expect(cmd).not.toMatch(/^hexa spec tests/)
    }
  }
})

// ── §3 A command with a placeholder is never offered to run or copy

test('S10 a placeholder command is not runnable', () => {
  expect(typeof P.runnable).toBe('function')
  expect(P.runnable('hexa spec tests ADR-2612031602 --crate <crate dir>')).toBe(false)
})

test('S11 a plain command stays runnable', () => {
  expect(typeof P.runnable).toBe('function')
  expect(P.runnable('hexa spec verify ADR-2612031602')).toBe(true)
})

test('S12 a placeholder step is offered to Claude, not run', async ($, on) => {
  const cmd = 'hexa spec tests ADR-2612031602 --crate <crate dir>'
  // No loop: the next step is hexa status's, and its command holds a placeholder.
  W = world({ ps: '', files: {} })
  W.status.loop = { session: 'me', loops: [] }
  W.status.next = { text: 'seal the failing tests', command: cmd }
  const seen = engine(on)
  const ui = await open($)
  try {
    const root = await rootOf(ui)
    const lines = nextStepLines(root)
    expect(lines.length).toBe(1)
    const card = boxWith(root, lines[0]!, cmd)
    expect(card).not.toBeNull()
    expect(texts(card).some(t => t.includes(cmd))).toBe(true)
    const bs = buttons(card)
    expect(bs.some(b => /\b(run|copy)\b/i.test(String(b.props?.label ?? '')))).toBe(false)
    const ask = bs.find(b => /ask claude/i.test(String(b.props?.label ?? '')))
    expect(ask).toBeDefined()
    await ui.press({ key: ask.props.key })
    for (let i = 0; i < 10 && !seen.prompts.length; i++) await settle()
    expect(seen.prompts.some(p => p.includes(cmd))).toBe(true)
    expect(seen.copied).toEqual([])
    expect(seen.spawned).toEqual([])
  } finally {
    await ui.unmount()
  }
})

test('S13 no overview action runs a placeholder', async ($, on) => {
  const seen = engine(on)
  for (const seed of [3, 5, 8, 13, 21]) {
    W = anyWorld(seed)
    // Every command source carries a placeholder in this run.
    W.status.next = { text: 'seal them', command: 'hexa spec tests ADR-1 --crate <crate dir>' }
    if (W.release?.is_open) W.release.open = [{ adr: 'ADR-1', title: 'The thing', missing: ['no tests'], command: 'hexa spec tests ADR-1 --crate <crate dir>' }]
    W.finish = { open: [{ kind: 'other', what: 'something to fix', fix: 'fix it: hexa spec tests ADR-1 --crate <crate dir>' }] }
    if (W.supervise?.last?.items)
      W.supervise.last.items = [{ adr: 'ADR-7', class: 'person', why: 'its spec has no sealed tests', action: { kind: 'report', command: 'hexa spec tests ADR-7 --crate <dir>' } }]
    const ui = await open($)
    try {
      const keys = buttons(await rootOf(ui))
        .map(b => String(b.props?.key ?? ''))
        .filter(k => k && !/^tab-/.test(k) && k !== 'refresh' && k !== 'help')
      for (const key of keys) {
        await ui.press({ key: 'tab-overview' })
        if (!(await ui.find({ type: 'Button', key } as any))) continue
        seen.spawned.length = 0
        seen.copied.length = 0
        seen.prompts.length = 0
        await ui.press({ key })
        for (let i = 0; i < 5; i++) await settle()
        expect(seen.copied.filter(c => PLACEHOLDER.test(c))).toEqual([])
        expect(seen.spawned.filter(c => PLACEHOLDER.test(c))).toEqual([])
        expect(seen.prompts.filter(p => /^Run `[^`]*<[^>]+>[^`]*`/.test(p))).toEqual([])
      }
    } finally {
      await ui.unmount()
    }
  }
})
