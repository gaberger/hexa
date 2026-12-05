import { expect, test } from 'claude-code/testing'

import { adrOf, specState, crateOfGate, parseRelease, releasedPath, homePath, acceptTarget, staleSpecs, parseAsks, answerText, svAction, hasPlaceholder, fillInText, parseSupervisor, parseVersion, specMarkdown, headline, parseCi, workCount, parseBoard, plainNext, tidyArgs, amendSha, sealedOf, blockedReason, blockers, pendingAmends, diagnoseTree, fixCommand, guide, parseAcceptances, REASONS, fingerprint, joinArgs, refusalReason, suggestedCommands, pageOf, parseHelpVerbs, risk, SELECT_MAX, splitArgs, toLines, diff, featureOptions, filterFeatures, parsePs, parseWorktrees, splitPath, tidyPath, tidyText, worktreeNote } from '../hooks/register'

const PANE = {
  plugin: 'hexa-panel',
  component: 'Pane',
  requestId: 'hexa',
  props: {
    title: 'hexa',
    isFocused: false,
    bodyColumns: 60,
    placement: 'dock',
    scroll: { offset: 0, bodyRows: 80 },
    view: {},
  },
} as const

const STATUS = {
  ok: true,
  project: '/p/hexa',
  git: { repo: true, branch: 'main', head: 'abc1234', upstream: 'github/main', ahead: 5, behind: 0, dirty: 0 },
  loop: {
    session: 'me',
    loops: [
      {
        session: 'me', this_session: true, alive: true, adr: 'ADR-1', stage: 'build', gate: 'cargo test',
        age: '1m', worktree: '/p/hexa',
        checklist: [
          { n: 1, title: 'Seal tests', status: 'done' },
          { n: 2, title: 'Build it', status: 'doing' },
        ],
      },
    ],
  },
  runs: [],
  agents: [{ agent_id: 'abcdef123456', agent_type: 'hexa-builder', age_secs: 90, in_worktree: true }],
  tasks: [{ id: 't1', name: 'parser', status: 'running', owner: 'me', leases: ['src/p.rs'] }],
  next: { text: 'do x', command: 'hexa spec verify ADR-1' },
}

const BOARD = {
  summary: { percent: 87, built: 106, units: 121, drift: 1, by_state: { built: 87, building: 2, proposed: 1 } },
  adrs: [
    { id: 'ADR-2', title: 'ADR-2: two', state: 'building', units: { done: 3, total: 4 } },
    { id: 'ADR-9', title: 'ADR-9: a new idea', state: 'proposed', units: { done: 0, total: 1 } },
  ],
}

const FEATURES = {
  features: [
    { adr: 'ADR-9', feature: 'a new idea', state: 'proposed', built: { done: 0, total: 1 }, released: null },
    { adr: 'ADR-2', feature: '`hexa two` works', state: 'accepted', built: { done: 3, total: 4 }, released: null },
    { adr: 'ADR-1', feature: 'old thing', state: 'completed', built: { done: 1, total: 1 }, released: 'v26.11.1' },
  ],
}

/** What `ps` lists: a test sets it to see the pane with nothing running. */
const PS = { text: '  42  75 /home/u/.local/bin/hexa harden src --gate x\n  43 1 hexa status --json\n  44 9 vim\n' }
/** What every ADR file reads as: a test sets it to see the pane past acceptance. */
const ADR_TEXT = { text: '# ADR-9: a new idea\n\n**Status:** Proposed\n' }
const FINISH = { open: [{ kind: 'unpushed', what: '5 commits not on github/main', fix: 'push it: git push' }] }

const WT = 'worktree /p/hexa\nHEAD abc1234ffff\nbranch refs/heads/main\n\nworktree /p/.agents/x\nHEAD def5678ffff\nbranch refs/heads/agent/x\n'

/** The agent/x worktree: how far it is from main, and its uncommitted files. A test sets them. */
const AGENT_X = { revList: '180\t11\n', status: ' M a\n M b\n' }

/** What hexa supervise status --json says; a test changes it. */
const SUPERVISE: any = {
  service: { running: true, pid: '42', state: 'running' },
  pass: 4,
  last: {
    at: '1970-01-12T13:45:00Z', trigger: 'local change', spent_today_usd: 3.4066, actions: [], errors: [], budget_alert: false,
    items: [
      { adr: 'ADR-5', class: 'person', why: 'it records no gate', action: { kind: 'report', command: 'add a `## Gate` section to ADR-5' } },
      { adr: 'ADR-6', class: 'waiting', why: 'its gate was not run this pass', action: { kind: 'report', command: '' } },
    ],
  },
}

/** Lets the pane's background run move on: a few turns of the promise queue. */
const settle = async () => {
  for (let i = 0; i < 50; i++) await Promise.resolve()
}

const ok = (stdout: string) => ({ exitCode: 0, stdout, stderr: '', isStdoutTruncated: false, isStderrTruncated: false })

/** `git config hexa.person` (empty: unset) and `git config user.name`; a test changes them. */
const PERSON = { hexa: 'Gary', user: 'datum lead' }

/** Each `docs/adrs` listing by folder, when a test sets it; otherwise every folder holds ADR-9. */
const ADR_DIRS: { map: Record<string, string[]> | null } = { map: null }

/** The folder each command ran in. */
const CWDS: { argv: string; cwd: string | undefined }[] = []

/** The open questions `hexa ask list --json` gives; a test sets them. */
const ASKS: { list: any[] } = { list: [] }

function answer(argv: readonly string[], ran: string[]) {
  const cmd = argv.join(' ')
  ran.push(cmd)
  if (cmd === 'hexa ask list --json') return ok(JSON.stringify(ASKS.list))
  if (cmd.startsWith('hexa ask answer ')) return ok('answered\n')
  if (cmd === 'hexa status --json') return ok(JSON.stringify(STATUS))
  if (cmd === 'hexa adr board') return ok(JSON.stringify(BOARD))
  if (cmd === 'hexa adr features') return ok(JSON.stringify(FEATURES))
  if (cmd === 'hexa finish --json') return ok(JSON.stringify(FINISH))
  if (cmd === 'hexa --version') return ok('hexa 26.11.19 (1a99fa6-dirty)\n')
  if (cmd === 'hexa supervise status --json') return ok(JSON.stringify(SUPERVISE))
  if (cmd === 'git --no-optional-locks worktree list --porcelain') return ok(WT)
  if (cmd === 'git config hexa.person') return PERSON.hexa ? ok(`${PERSON.hexa}\n`) : { exitCode: 1, stdout: '', stderr: '', isStdoutTruncated: false, isStderrTruncated: false }
  if (cmd === 'git config user.name') return ok(`${PERSON.user}\n`)
  if (cmd.startsWith('ps ')) return ok(PS.text)
  if (cmd.includes('rev-list')) return ok(AGENT_X.revList)
  if (cmd.includes('status --porcelain')) return ok(argv[3] === '/p/hexa' ? '' : AGENT_X.status)
  if (cmd.startsWith('hexa adr accept')) return ok('accepted\n')
  if (cmd === 'hexa --help') return ok('Usage: hexa\n\nCommands:\n  status       Where am I\n  do           One gated change\n  hook         internal\n  help         Print this\n\nOptions:\n')
  if (cmd === 'hexa describe') return ok(JSON.stringify({ verbs: [{ verb: 'agent register', does: 'claims', usage: 'hexa agent register --task <n>', writes: true, dry_run: true }] }))
  return { exitCode: 1, stdout: '', stderr: 'unknown', isStdoutTruncated: false, isStderrTruncated: false }
}

/** The environment each command the pane ran was given. */
const ENVS: any[] = []

/** Commands the stubbed hexa refuses, with what it says. */
const REFUSE: Record<string, string> = {}

function engine(on: any, ran: string[] = [], asked: string[] = [], spawned: string[] = []) {
  on('process.spawn', async function* (_: any, e: any) {
    const cmd = e.argv.join(' ')
    spawned.push(cmd)
    if (REFUSE[cmd]) {
      yield { stream: 'stderr', text: REFUSE[cmd] }
      return { value: { code: 1, signal: null } }
    }
    yield { stream: 'stdout', text: '\u001b[1mline one\u001b[0m\nline ' }
    yield { stream: 'stdout', text: 'two\n50%\r100%\n' }
    return { value: { code: 0, signal: null } }
  })
  on('command.register', () => ({ value: { command: 'hexa-panel' } }))
  on('ui.open', () => ({ value: { isPlaced: true } }))
  on('clock.every', () => ({ value: undefined }))
  on('clock.now', () => ({ value: 1_000_000 }))
  // The pane's tests run in a hexa project (ADR-2612030826 §3).
  on('fs.exists', () => ({ value: true }))
  on('session.cwd', () => ({ value: '/p/hexa' }))
  on('process.run', (_: any, e: any) => {
    ENVS.push(e.env ?? e.init?.env ?? null)
    CWDS.push({ argv: e.argv.join(' '), cwd: e.cwd ?? e.init?.cwd })
    return { value: answer(e.argv, ran) }
  })
  on('fs.list', (_: any, e: any) => {
    const path = String(e.path ?? e)
    if (ADR_DIRS.map) return { value: (ADR_DIRS.map[path] ?? []).map(name => ({ name, kind: 'file', size: 1 })) }
    return { value: path.endsWith('adrs') ? [{ name: 'ADR-9-a-new-idea.md', kind: 'file', size: 1 }] : [] }
  })
  on('fs.read', () => ({ value: ADR_TEXT.text }))
  on('ui.toast', () => ({ value: undefined }))
  on('ui.notify', () => ({ value: { isSent: true, channel: 'test' } }))
  on('ui.copy', () => ({ value: { isCopied: true } }))
  on('tool.call', (_: any, e: any) => {
    const q = e.input?.questions?.[0]?.question ?? e.questions?.[0]?.question ?? ''
    asked.push(String(q))
    return { result: { questions: e.input?.questions ?? e.questions, answers: { [q]: 'Accept' } } }
  })
}

test('parsers read hexa and git output', () => {
  const procs = parsePs('  42  75 /x/hexa do run t\n 43 1 hexa adr board\n 44 2 vim hexa\n')
  expect(procs.length).toBe(1)
  expect(procs[0]?.args).toBe('hexa do run t')
  const wts = parseWorktrees(WT)
  expect(wts.length).toBe(2)
  expect(wts[1]?.branch).toBe('agent/x')
  expect(wts[0]?.isMain).toBe(true)
})

test('the overview shows what runs; the work tab shows the loop, agents, worktrees and board', async ($, on) => {
  engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)

  for (const surface of ['terminal', 'desktop'] as const) {
    const ui = await $.ui.mount({ ...PANE, surface })
    // The tab chosen on one surface is kept: start each from the Overview.
    await ui.press({ key: 'tab-overview' })
    expect((await ui.find({ type: 'Text', text: /for 1m/ }))?.text).toBe('● harden src --gate x  for 1m')
    expect(await ui.find({ type: 'Text', text: /status --json/ })).toBeUndefined()
    // One next step, the guide's: hexa status's own Next step box is gone (ADR-2612040806 §2).
    expect(await ui.find({ type: 'Text', text: /^Next step$/ })).toBeUndefined()
    await ui.press({ key: 'tab-work' })
    expect((await ui.find({ type: 'Text', text: /Build it/ }))?.text).toBe('▸ Build it  ← now')
    expect((await ui.find({ type: 'Text', text: /1 done/ }))?.text).toBe('✓ 1 done')
    expect((await ui.find({ type: 'Text', text: /hexa-builder/ }))?.text).toBe('◆ hexa-builder  abcdef12 · for 1m · own worktree')
    expect((await ui.find({ type: 'Text', text: /holds/ }))?.text).toBe('   holds src/p.rs')
    expect((await ui.find({ type: 'Text', text: /not on main/ }))?.text).toContain('11 commits not on main, 180 behind')
    expect((await ui.find({ type: 'Text', text: /1 waiting for you/ }))).toBeDefined()
    await ui.unmount()
  }
})

test('Road lists an ADR to accept among the needs, and accepting with a typed reason records the reason and the person', async ($, on) => {
  const ran: string[] = []
  const asked: string[] = []
  engine(on, ran, asked)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await $.ui.mount({ ...PANE, surface: 'terminal' })

  // What waits on the person is on Road, under the gauge (ADR-2612041155 §4, §7).
  await ui.press({ key: 'tab-overview' })
  expect((await ui.find({ type: 'Text', text: /ADR-9 is proposed/ }))?.text).toContain('a new idea')

  // A reason field opens only when asked for (ADR-2612041155 §5).
  await ui.press({ key: 'review-adr-ADR-9' })
  expect((await ui.find({ type: 'Text', text: /Accept this decision/ }))).toBeDefined()

  // An empty Enter: nothing runs, and the box says what is missing.
  await ui.input({ key: 'rationale', text: '   ' })
  expect(ran.some(c => c.startsWith('hexa adr accept'))).toBe(false)
  expect((await ui.find({ type: 'Text', text: /The reason is empty/ }))).toBeDefined()
  // An ADR's box has no Accept button: the field's text arrives on Enter.
  expect(await ui.find({ type: 'Button', key: 'accept' } as any)).toBeUndefined()

  // Enter with a reason records it at once, with no second Confirm, as the named person.
  await ui.input({ key: 'rationale', text: 'it is the right call' })
  for (let i = 0; i < 20 && !ran.some(c => c.startsWith('hexa adr accept')); i++) await settle()
  expect(ran).toContain('hexa adr accept ADR-9 --rationale it is the right call --by Gary')
  expect(await ui.find({ type: 'Button', key: 'confirm' } as any)).toBeUndefined()
  // The person accepts, never Claude.
  expect(asked.length).toBe(0)
  await ui.unmount()
})

test('the accept box sits above a long document, never below the fold', async ($, on) => {
  const was = ADR_TEXT.text
  ADR_TEXT.text = '# ADR-9: a new idea\n\n**Status:** Proposed\n\n' + Array.from({ length: 200 }, (_, i) => `line ${i} of a long decision`).join('\n\n')
  try {
    engine(on)
    await $.command.run({ command: 'hexa-panel', args: '' } as any)
    const ui = await $.ui.mount({ ...PANE, surface: 'terminal' })
    await ui.press({ key: 'tab-overview' })
    await ui.press({ key: 'review-adr-ADR-9' })
    const texts = ((await ui.findAll({ type: 'Text' })) as any[]).map(t => String(t.text ?? ''))
    const box = texts.findIndex(t => /Accept this decision/.test(t))
    const fold = texts.findIndex(t => /more lines in the file/.test(t))
    expect(box).toBeGreaterThan(-1)
    expect(fold).toBeGreaterThan(-1)
    expect(box).toBeLessThan(fold)
    await ui.unmount()
  } finally {
    ADR_TEXT.text = was
  }
})

test('a waiting step shows what it waits on, in the panel and not the chat', async ($, on) => {
  const loop = STATUS.loop.loops[0]! as any
  const was = loop.checklist
  loop.checklist = [...was, { n: 3, title: 'Merge the pull request', status: 'waiting', waiting_on: 'PR #12 in the merge queue' }]
  try {
    engine(on)
    await $.command.run({ command: 'hexa-panel', args: '' } as any)
    const ui = await $.ui.mount({ ...PANE, surface: 'terminal' })
    await ui.press({ key: 'tab-work' })
    expect((await ui.find({ type: 'Text', text: /Merge the pull request/ }))?.text).toBe('~ Merge the pull request  · waiting on PR #12 in the merge queue')
    expect(await ui.find({ type: 'Button', key: 'task-done-3' } as any)).toBeUndefined()
    await ui.unmount()
  } finally {
    loop.checklist = was
  }
})

test('an ask to accept what is already accepted says so at the top, and closes', async ($, on) => {
  ASKS.list = [{ id: 'reaccept-7', question: 'Re-accept ADR-7', options: [{ label: 'Open it to accept', command: 'hexa spec accept ADR-7' }, { label: 'Not yet', command: '' }] }]
  try {
    const ran: string[] = []
    engine(on, ran)
    await $.command.run({ command: 'hexa-panel', args: '' } as any)
    const ui = await $.ui.mount({ ...PANE, surface: 'terminal' })
    await ui.press({ key: 'ask-reaccept-7-0' })
    const texts = ((await ui.findAll({ type: 'Text' })) as any[]).map(t => String(t.text ?? ''))
    const said = texts.findIndex(t => /already accepted/.test(t))
    expect(said).toBeGreaterThan(-1)
    expect(said).toBeLessThan(6)
    expect(ran).toContain('hexa ask answer reaccept-7 Open it to accept')
    await ui.unmount()
  } finally {
    ASKS.list = []
  }
})

test('accepting names the person from hexa.person, never git user.name, and asks for one when unset', async ($, on) => {
  PERSON.hexa = ''
  try {
    const ran: string[] = []
    engine(on, ran)
    await $.command.run({ command: 'hexa-panel', args: '' } as any)
    const ui = await $.ui.mount({ ...PANE, surface: 'terminal' })
    await ui.press({ key: 'tab-overview' })
    // The one-press Accept on Road (ADR-2612041155 §5): with no person named, it records nothing and says how to name one.
    await ui.press({ key: 'acc-adr-ADR-9' })
    for (let i = 0; i < 5; i++) await settle()
    let texts = ((await ui.findAll({ type: 'Text' })) as any[]).map(t => String(t.text ?? ''))
    expect(ran.some(c => c.startsWith('hexa adr accept'))).toBe(false)
    expect(texts.some(t => /datum lead/.test(t))).toBe(false)
    expect(texts.some(t => /hexa\.person/.test(t))).toBe(true)
    // The accept box, opened to give a reason, says the same.
    await ui.press({ key: 'review-adr-ADR-9' })
    texts = ((await ui.findAll({ type: 'Text' })) as any[]).map(t => String(t.text ?? ''))
    expect(texts.some(t => /datum lead/.test(t))).toBe(false)
    expect(texts.some(t => /hexa\.person/.test(t))).toBe(true)
    await ui.unmount()
  } finally {
    PERSON.hexa = 'Gary'
  }
})

test('with no person named, pressing a reason says how to name one once, not twice', async ($, on) => {
  PERSON.hexa = ''
  try {
    engine(on)
    await $.command.run({ command: 'hexa-panel', args: '' } as any)
    const ui = await $.ui.mount({ ...PANE, surface: 'terminal' })
    await ui.press({ key: 'tab-overview' })
    await ui.press({ key: 'review-adr-ADR-9' })
    await ui.press({ key: 'reason-0' })
    const texts = ((await ui.findAll({ type: 'Text' })) as any[]).map(t => String(t.text ?? ''))
    expect(texts.filter(t => /No person is named/.test(t)).length).toBe(1)
    await ui.unmount()
  } finally {
    PERSON.hexa = 'Gary'
  }
})

test('an ADR that exists only in another worktree is read and accepted there', async ($, on) => {
  const was = ADR_TEXT.text
  ADR_TEXT.text = '# ADR-77: adopt factum\n\n**Status:** Proposed\n'
  ADR_DIRS.map = { '/p/hexa/docs/adrs': [], '/p/.agents/x/docs/adrs': ['ADR-77-adopt-factum.md'] }
  ASKS.list = [{ id: 'accept-77', question: 'Accept ADR-77?', options: [{ label: 'Open it to accept', command: 'hexa adr accept ADR-77' }] }]
  CWDS.length = 0
  try {
    const ran: string[] = []
    engine(on, ran)
    await $.command.run({ command: 'hexa-panel', args: '' } as any)
    const ui = await $.ui.mount({ ...PANE, surface: 'terminal' })
    await ui.press({ key: 'ask-accept-77-0' })
    expect(await ui.find({ type: 'Text', text: /Accept this decision/ })).toBeDefined()
    expect(await ui.find({ type: 'Text', text: /\/p\/\.agents\/x|agent\/x/ })).toBeDefined()
    expect(await ui.find({ type: 'Text', text: /already accepted/ })).toBeUndefined()
    // Enter records it at once (ADR-2612041155 §5), in the worktree that holds the ADR.
    await ui.input({ key: 'rationale', text: 'it is right' })
    for (let i = 0; i < 20 && !CWDS.some(c => c.argv.startsWith('hexa adr accept ADR-77')); i++) await settle()
    const accept = CWDS.find(c => c.argv.startsWith('hexa adr accept ADR-77'))
    expect(accept?.cwd).toBe('/p/.agents/x')
    await ui.unmount()
  } finally {
    ADR_TEXT.text = was
    ADR_DIRS.map = null
    ASKS.list = []
  }
})

test('the Work tab filters and lists features', async ($, on) => {
  engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await $.ui.mount({ ...PANE, surface: 'terminal' })
  // Features are on Work, not a tab of their own (ADR-2612041155 §7).
  await ui.press({ key: 'tab-work' })
  expect((await ui.find({ type: 'Text', text: /of 3 completed/ }))).toBeDefined()
  const feats = async () => (await ui.findAll({ type: 'Button' })).filter((b: any) => /^feat-\d+$/.test(String(b.key)))
  expect((await feats()).length).toBe(2)
  expect(((await ui.find({ type: 'Button', key: 'feat-1' } as any)) as any)?.props.label).toBe('◐ hexa two works')
  await ui.press({ key: 'filter-all' })
  expect((await feats()).length).toBe(3)
  // Pressing a feature opens its ADR, headed by where the feature stands.
  await ui.press({ key: 'feat-1' })
  expect(await ui.find({ type: 'Button', key: 'back' } as any)).toBeDefined()
  expect(await ui.find({ type: 'Text', text: /hexa two works · accepted/ })).toBeDefined()
  await ui.unmount()
})

test('hexa finish is a housekeeping count on Road, and each item with its command to copy on Work', async ($, on) => {
  engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await $.ui.mount({ ...PANE, surface: 'terminal' })
  // To finish is no longer a tab: a count among the needs (ADR-2612041155 §7).
  await ui.press({ key: 'tab-overview' })
  expect((await ui.find({ type: 'Text', text: /housekeeping/ }))?.text).toMatch(/\b1\b/)
  expect(await ui.find({ type: 'Button', key: 'tab-finish' } as any)).toBeUndefined()
  await ui.press({ key: 'tab-work' })
  expect((await ui.find({ type: 'Text', text: /^git push$/ }))?.text).toBe('git push')
  expect(await ui.find({ type: 'Button', key: 'fin-0' } as any)).toBeDefined()
  await ui.unmount()
})

test('pressing d shows the done steps', async ($, on) => {
  engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await $.ui.mount({ ...PANE, surface: 'terminal' })
  await ui.press({ key: 'tab-work' })
  expect(await ui.find({ type: 'Text', text: /Seal tests/ })).toBeUndefined()
  await ui.press({ key: 'done' })
  expect((await ui.find({ type: 'Text', text: /Seal tests/ }))?.text).toBe('✓ Seal tests')
  await ui.unmount()
})

test('diff turns changes into notes', () => {
  const base: any = {
    pending: [], procs: [{ pid: 1, secs: 70, args: 'hexa harden x' }], board: { builtIds: ['A'] },
    loop: { session: 's', stage: 'gate', gate: 'g', checklist: [] }, worktrees: [], git: { head: 'a', branch: 'main' },
  }
  const after: any = {
    ...base,
    pending: [{ kind: 'spec', id: 'ADR-5', title: 't', scenarios: 4 }],
    procs: [],
    board: { builtIds: ['A', 'B'] },
    loop: { ...base.loop, stage: 'build' },
    git: { head: 'b', branch: 'main' },
  }
  const texts = diff(base, after).map(n => n.text)
  expect(texts).toContain('Spec for ADR-5 waits for your acceptance (4 scenarios)')
  expect(texts).toContain('Finished: harden x (1m)')
  expect(texts).toContain('B is now built')
  expect(texts).toContain('Loop moved to build')
  expect(texts).toContain('New commit on main: b')
})

test('a worktree with nothing of its own says it is safe to remove', () => {
  const n = worktreeNote({ path: '/x', branch: 'b', head: 'h', ahead: 0, behind: 79, dirty: 0, isMain: false }, 'main')
  expect(n.text).toBe('79 behind main, nothing of its own → safe to remove')
  expect(filterFeatures([], 'open').length).toBe(0)
})

test('before the first read the pane says so', async ($, on) => {
  const ui = await $.ui.mount({ ...PANE, surface: 'terminal' })
  expect((await ui.find({ type: 'Text' }))?.text).toBe('Reading hexa state…')
  await ui.unmount()
})

test('an ADR with several features gives each option its own value, and opens its ADR', () => {
  const f = (feature: string) => ({ adr: 'ADR-7', feature, state: 'accepted', done: 0, total: 1, released: null })
  const opts = featureOptions([f('one'), f('two'), f('three')])
  expect(new Set(opts.map(o => o.value)).size).toBe(3)
  expect(opts.map(o => adrOf(o.value))).toEqual(['ADR-7', 'ADR-7', 'ADR-7'])
})

test('the Work tab draws the features when one ADR names several', async ($, on) => {
  engine(on)
  FEATURES.features.push({ adr: 'ADR-2', feature: 'a second one', state: 'accepted', built: { done: 3, total: 4 }, released: null })
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await $.ui.mount({ ...PANE, surface: 'terminal' })
  await ui.press({ key: 'tab-work' })
  const feats = (await ui.findAll({ type: 'Button' })).filter((b: any) => /^feat-\d+$/.test(String(b.key)))
  expect(feats.length).toBe(3)
  FEATURES.features.pop()
  await ui.unmount()
})

test('paths are shown beside the project, not from the root', () => {
  const p = '/home/u/projects/hexa'
  expect(tidyPath(p, p)).toBe('this checkout')
  expect(tidyPath('/home/u/projects/hexa/docs/adrs', p)).toBe('./docs/adrs')
  expect(tidyPath('/home/u/projects/.hexa-agents/factory-rebaser', p)).toBe('../.hexa-agents/factory-rebaser')
  expect(tidyPath('/home/u/other/x', p)).toBe('~/other/x')
  expect(tidyPath('/opt/x/y', p)).toBe('/opt/x/y')
  expect(tidyText('left work in /home/u/projects/hexa now', p)).toBe('left work in this checkout now')
  expect(splitPath('agent/c6b299f6: 11 commits not on main (/home/u/projects/.hexa-agents/factory-rebaser)', p)).toEqual({
    what: 'agent/c6b299f6: 11 commits not on main',
    path: '../.hexa-agents/factory-rebaser',
  })
  expect(splitPath('5 commits not on github/main', p)).toEqual({ what: '5 commits not on github/main', path: null })
})

test('a long feature list on Work is paged, every feature on some page', async ($, on) => {
  engine(on)
  const saved = FEATURES.features.slice()
  for (let i = 0; i < 130; i++)
    FEATURES.features.push({ adr: `ADR-${100 + i}`, feature: `f${i}`, state: 'completed', built: { done: 1, total: 1 }, released: null })
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await $.ui.mount({ ...PANE, props: { ...PANE.props, scroll: { offset: 0, bodyRows: 200 } }, surface: 'terminal' })
  await ui.press({ key: 'tab-work' })
  await ui.press({ key: 'filter-completed' })
  const feats = async () => (await ui.findAll({ type: 'Button' })).filter((b: any) => /^feat-\d+$/.test(String(b.key))).length
  let shown = await feats()
  expect(shown).toBeGreaterThan(0)
  expect(shown).toBeLessThanOrEqual(SELECT_MAX)
  let seen = shown
  while (await ui.find({ type: 'Button', key: 'feat-next' } as any)) {
    await ui.press({ key: 'feat-next' })
    shown = await feats()
    expect(shown).toBeLessThanOrEqual(SELECT_MAX)
    seen += shown
  }
  expect(seen).toBe(131)
  FEATURES.features.length = 0
  FEATURES.features.push(...saved)
  await ui.unmount()
})

test('pageOf clamps a page past the end', () => {
  const p = pageOf([1, 2, 3, 4, 5], 9, 2)
  expect(p).toEqual({ items: [5], page: 2, pages: 3, from: 4 })
})


test('command lines split as a shell would, and join back', () => {
  expect(splitArgs(`do run "fix the bug" --file src/a.rs -e 'cargo test -p x'`)).toEqual([
    'do', 'run', 'fix the bug', '--file', 'src/a.rs', '-e', 'cargo test -p x',
  ])
  expect(splitArgs('adr  board ')).toEqual(['adr', 'board'])
  expect(splitArgs(`a "" b`)).toEqual(['a', '', 'b'])
  expect(joinArgs(['hexa', 'do', 'run', 'fix it', '-e', "it's"])).toBe(`hexa do run 'fix it' -e 'it'\\''s'`)
  expect(toLines('\u001b[32mok\u001b[0m\n10%\r99%')).toEqual(['ok', '99%'])
  expect(parseHelpVerbs('Commands:\n  status   Where\n  hook   x\n\nOptions:\n').map(v => v.verb)).toEqual(['status'])
})

test('risk: each command is graded; only outward-facing and discarding ones ask first, some verbs are not for the pane', () => {
  expect(risk(['status']).confirm).toBe(false)
  expect(risk(['adr', 'board']).level).toBe('read')
  expect(risk(['loop', 'resume'])).toEqual({ level: 'local', why: "writes hexa's own records (.hexa/)", confirm: false })
  // A press runs at once, whatever it changes here (ADR-2612041155 §5).
  expect(risk(['do', 'run', 'x'])).toMatchObject({ level: 'git', confirm: false })
  expect(risk(['harden', 'src'])).toMatchObject({ level: 'git', confirm: false })
  expect(risk(['dev', 'worktree', 'remove', 'agent/x'])).toMatchObject({ level: 'git', confirm: false })
  expect(risk(['mystery'])).toMatchObject({ level: 'local', confirm: false })
  expect(risk(['pr', 'open'])).toEqual({ level: 'read', why: 'prints only: nothing is sent without --send', confirm: false })
  // Only these wait for Confirm: a --send, a push, a self-update, installing the supervisor, a discarding removal.
  expect(risk(['pr', 'open', '--send'])).toMatchObject({ level: 'outward', confirm: true })
  expect(risk(['git', 'push', 'github', 'main'])).toMatchObject({ level: 'outward', confirm: true })
  expect(risk(['self-update'])).toMatchObject({ level: 'outward', confirm: true })
  expect(risk(['supervise', 'install'])).toMatchObject({ confirm: true })
  expect(risk(['dev', 'worktree', 'remove', 'agent/x', '--discard'])).toMatchObject({ level: 'outward', confirm: true })
  expect(risk(['hey', 'do', 'it']).level).toBe('blocked')
  expect(risk(['hook', 'pre']).level).toBe('blocked')
  expect(risk(['do', 'run', '--help']).level).toBe('read')
  expect(risk(['spec', 'tests', 'ADR-1', '--dry-run']).level).toBe('read')
})

test('the run tab runs a typed read verb at once and streams its output', async ($, on) => {
  const spawned: string[] = []
  engine(on, [], [], spawned)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await $.ui.mount({ ...PANE, surface: 'terminal' })
  await ui.press({ key: 'tab-run' })
  await ui.input({ key: 'cmd-free', text: 'adr board' })
  for (let i = 0; i < 20 && !(await ui.find({ type: 'Text', text: /done in/ })); i++) await settle()
  expect(spawned).toEqual(['hexa adr board'])
  const code: any = await ui.find({ type: 'Code' })
  expect(code.props.source).toBe('line one\nline two\n100%')
  expect((await ui.find({ type: 'Text', text: /done in/ }))).toBeDefined()
  await ui.unmount()
})

test('a blocked verb never runs', async ($, on) => {
  const spawned: string[] = []
  engine(on, [], [], spawned)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await $.ui.mount({ ...PANE, surface: 'terminal' })
  await ui.press({ key: 'tab-run' })

  await ui.input({ key: 'cmd-free', text: 'hey do the thing' })
  expect((await ui.find({ type: 'Text', text: /Not from here/ }))).toBeDefined()
  expect(await ui.find({ type: 'Button', key: 'confirm-run' } as any)).toBeUndefined()
  await ui.press({ key: 'confirm-cancel' })
  for (let i = 0; i < 5; i++) await settle()
  expect(spawned).toEqual([])
  await ui.unmount()
})

test('picking a verb puts it in the field label, and Enter runs it with the arguments typed', async ($, on) => {
  const spawned: string[] = []
  engine(on, [], [], spawned)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await $.ui.mount({ ...PANE, surface: 'terminal' })
  await ui.press({ key: 'tab-run' })
  const sel: any = await ui.find({ type: 'Select' })
  expect(sel.props.options.map((o: any) => o.value)).toEqual(['agent register', 'do', 'status'])
  await ui.select({ key: 'verbs', value: 'status' } as any)
  const field: any = await ui.find({ type: 'Input' })
  expect(field.props.label).toBe('hexa status')
  await ui.input({ key: 'cmd-status', text: '' })
  for (let i = 0; i < 20 && spawned.length === 0; i++) await settle()
  expect(spawned).toEqual(['hexa status'])
  await ui.unmount()
})

test('a failed run offers the hexa commands its output suggests', () => {
  const lines = [
    'Error: not done: a plan ends with its tasks done and everything on main; these are not:',
    '  - unlanded: agent/c6b299f6: 11 commits not on main (/home/u/projects/.hexa-agents/factory-rebaser)',
    '    land it: hexa dev worktree merge agent/c6b299f6 --force',
    '  - run `hexa graph build` first.',
    '  usage: hexa spec tests <ADR> --crate <dir>',
    'hexa loop stage done',
  ]
  expect(suggestedCommands(lines, 'hexa loop stage done')).toEqual([
    'hexa dev worktree merge agent/c6b299f6 --force',
    'hexa graph build',
  ])
})

const SNAP: any = {
  at: 0, project: '/p', person: 'Gary', error: null,
  git: { branch: 'main', head: 'abc', upstream: '', ahead: 0, behind: 0, dirty: 0 },
  procs: [], runs: [], tasks: [], subagents: [], otherLoops: [], worktrees: [], board: null, next: null,
  pending: [], features: [], finish: [], loopIsPrevious: false,
  loop: { session: 'me', adr: 'ADR-1', stage: 'build', gate: 'x', age: '', alive: true, thisSession: true, worktree: '/p',
    checklist: [{ n: 1, title: 'Seal tests', status: 'done' }, { n: 2, title: 'Build it', status: 'doing' }] },
}

test('a command is not offered while a rule the pane can read forbids it', () => {
  expect(blockedReason(['hexa', 'loop', 'stage', 'done'], SNAP, [], 0)).toBe('1 checklist step is not done (first: Build it)')
  const allDone = { ...SNAP, loop: { ...SNAP.loop, checklist: SNAP.loop.checklist.map((c: any) => ({ ...c, status: 'done' })) } }
  expect(blockedReason(['loop', 'stage', 'done'], allDone, [], 0)).toBeNull()
  // Another session's loop is not this one's rule.
  expect(blockedReason(['hexa', 'loop', 'stage', 'done'], { ...SNAP, loopIsPrevious: true }, [], 0)).toBeNull()
  expect(blockedReason(['hexa', 'status'], SNAP, [], 0)).toBeNull()
})

test('a refused command stays unoffered until the state it was refused in changes', () => {
  const refusal = { cmd: 'hexa spec verify ADR-1', fingerprint: fingerprint(SNAP), why: 'scenario S03 fails', at: 0 }
  expect(blockedReason(['hexa', 'spec', 'verify', 'ADR-1'], SNAP, [refusal], 120_000)).toBe(
    'hexa refused it 2m ago and nothing has changed since: scenario S03 fails')
  expect(blockedReason(['hexa', 'spec', 'verify', 'ADR-2'], SNAP, [refusal], 0)).toBeNull()
  // A new commit, an edited file, a finished step or a merged worktree lifts it.
  for (const changed of [
    { ...SNAP, git: { ...SNAP.git, head: 'def' } },
    { ...SNAP, git: { ...SNAP.git, dirty: 1 } },
    { ...SNAP, finish: [{ kind: 'unlanded', what: 'x', fix: 'y' }] },
    { ...SNAP, worktrees: [{ path: '/w', branch: 'agent/x', head: '1', ahead: 0, behind: 0, dirty: 0, isMain: false }] },
  ]) expect(blockedReason(['hexa', 'spec', 'verify', 'ADR-1'], changed, [refusal], 0)).toBeNull()
})

test('the reason given for a refusal is hexa\'s own error line', () => {
  expect(refusalReason(['', 'Error: not done: a plan ends with its tasks done', '  - unlanded: x'])).toBe('not done: a plan ends with its tasks done')
  expect(refusalReason(['something broke'])).toBe('something broke')
  expect(refusalReason([])).toBe('it failed')
})

test('after hexa refuses the next step, the pane shows why instead of a Run button', async ($, on) => {
  const spawned: string[] = []
  REFUSE['hexa spec verify ADR-1'] = 'Error: scenario S03 fails\n'
  engine(on, [], [], spawned)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await $.ui.mount({ ...PANE, surface: 'terminal' })
  await ui.press({ key: 'tab-run' })
  await ui.press({ key: 'run-next' })
  for (let i = 0; i < 20 && !(await ui.find({ type: 'Text', text: /exit 1/ })); i++) await settle()
  expect(spawned).toEqual(['hexa spec verify ADR-1'])
  expect(await ui.find({ type: 'Button', key: 'run-next' } as any)).toBeUndefined()
  expect(await ui.find({ type: 'Button', key: 'again' } as any)).toBeUndefined()
  expect((await ui.find({ type: 'Text', text: /Run it: hexa refused it .* scenario S03 fails/ }))).toBeDefined()
  delete REFUSE['hexa spec verify ADR-1']
  await ui.unmount()
})

test('an ADR can be accepted with one press and the default reason, no typing', async ($, on) => {
  const ran: string[] = []
  engine(on, ran)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  let ui = await $.ui.mount({ ...PANE, surface: 'terminal' })
  // One press on Road records it with REASONS[0] (ADR-2612041155 §5).
  await ui.press({ key: 'tab-overview' })
  await ui.press({ key: 'acc-adr-ADR-9' })
  for (let i = 0; i < 20 && !ran.some(c => c.startsWith('hexa adr accept')); i++) await settle()
  expect(ran).toContain(`hexa adr accept ADR-9 --rationale ${REASONS[0]} --by Gary`)
  expect(await ui.find({ type: 'Button', key: 'confirm' } as any)).toBeUndefined()
  await ui.unmount()
  // A pressed reason in the accept box records it too, with no second Confirm.
  ran.length = 0
  ui = await $.ui.mount({ ...PANE, surface: 'terminal' })
  await ui.press({ key: 'tab-overview' })
  await ui.press({ key: 'review-adr-ADR-9' })
  await ui.press({ key: 'reason-1' })
  for (let i = 0; i < 20 && !ran.some(c => c.startsWith('hexa adr accept')); i++) await settle()
  expect(ran).toContain(`hexa adr accept ADR-9 --rationale ${REASONS[1]} --by Gary`)
  await ui.unmount()
})

test('the working tree names a merge that stopped partway, and acceptances waiting to be committed', () => {
  const porcelain = [
    'M  hexa-cli/src/main.rs',
    'A  hexa-cli/tests/new_spec.rs',
    'M  docs/adrs/ADR-2610281500-managed-mode.md',
    ' M docs/adrs/ADR-2612030826-setup.md',
    ' M .hexa/loop.json',
    '?? scratch.txt',
  ].join('\n')
  const diff = [
    'diff --git a/docs/adrs/ADR-2612030826-setup.md b/docs/adrs/ADR-2612030826-setup.md',
    '--- a/docs/adrs/ADR-2612030826-setup.md',
    '+++ b/docs/adrs/ADR-2612030826-setup.md',
    '-**Status:** Proposed',
    '+**Status:** Accepted',
    '+> 2026-12-03 Accepted: Reviewed and approved (by Gary)',
  ].join('\n')
  const branch = ['hexa-cli/src/main.rs', 'hexa-cli/tests/new_spec.rs', 'docs/adrs/ADR-2610281500-managed-mode.md', 'hexa-infer/tests/stub.rs']
  const r = diagnoseTree(porcelain, diff, { 'agent/c6b': branch, 'agent/other': ['x.rs'] })
  const [merge, accept] = r.findings
  expect(merge?.tone).toBe('error')
  expect(merge?.text).toBe('2 source files are staged from agent/c6b: 3 of its 4 files, so a merge stopped partway')
  expect(merge?.detail[0]).toBe('not staged from the branch: hexa-infer/tests/stub.rs')
  expect(merge?.fixes.map(f => f.cmd)).toEqual([
    'git restore --staged hexa-cli/src/main.rs hexa-cli/tests/new_spec.rs docs/adrs/ADR-2610281500-managed-mode.md',
    'hexa dev worktree merge agent/c6b --force',
  ])
  expect(accept?.text).toBe('1 acceptance not committed: ADR-2612030826')
  expect(accept?.detail[0]).toMatch(/after the staged source/)
  expect(accept?.fixes[0]?.cmd).toBe(`git commit -m 'docs(adr): accepted ADR-2612030826' -- docs/adrs/ADR-2612030826-setup.md`)
})

test('a clean tree says so, and a spec acceptance is found too', () => {
  expect(diagnoseTree('', '', {}).findings).toEqual([{ tone: 'ok', text: 'Nothing waits to be committed.', detail: [], fixes: [] }])
  expect(parseAcceptances('+++ b/docs/specs/ADR-2612030826.json\n+  "accepted": {\n')).toEqual([
    { id: 'ADR-2612030826', file: 'docs/specs/ADR-2612030826.json' },
  ])
})

const WORK = (over: any = {}) => ({ adr: 'ADR-7', title: 'a thing', status: 'accepted', spec: 'accepted', scenarios: 9, sealed: [], ...over })

test('the guide walks the pipeline: each step names whose it is and why', () => {
  const at = (work: any, extra: any = {}) => guide({ ...SNAP, tree: null, work, ...extra })

  const proposed = at(WORK({ status: 'proposed', spec: 'none' }))
  expect(proposed.steps.map(s => s.state)).toEqual(['now', 'todo', 'todo', 'todo', 'todo', 'todo'])
  expect(proposed.now.who).toBe('you')
  expect(proposed.now.action).toEqual({ kind: 'open', label: 'Open ADR-7', doc: 'adr', id: 'ADR-7' })

  const draft = at(WORK({ spec: 'draft' }))
  expect(draft.steps.map(s => s.state)).toEqual(['done', 'done', 'now', 'todo', 'todo', 'todo'])
  expect(draft.now.text).toBe('Read the 9 scenarios and accept them if they say what "correct" means.')

  const accepted = at(WORK())
  expect(accepted.now.who).toBe('agent')
  expect(accepted.now.action).toMatchObject({ kind: 'ask', cmd: 'hexa spec tests ADR-7 --crate <crate>' })

  const sealed = at(WORK({ spec: 'sealed', sealed: ['t.rs'] }))
  expect(sealed.now.action).toEqual({ kind: 'run', label: 'Check the tests', argv: ['hexa', 'spec', 'verify', 'ADR-7'] })

  const built = at(WORK({ spec: 'sealed' }), { board: { builtIds: ['ADR-7'] } })
  expect(built.steps[5]?.state).toBe('now')
})

test('what blocks the work comes before the next pipeline step', () => {
  const tree = { staged: [], unstaged: [], untracked: 0, findings: [{ tone: 'error', text: '2 source files are staged by hand', detail: [], fixes: [] }] }
  const g = guide({ ...SNAP, tree, work: WORK() })
  expect(g.now.text).toBe('Sort out the working tree first.')
  expect(g.now.why).toMatch(/^2 source files are staged by hand\. /)
  // The pipeline still shows where the work stands.
  expect(g.steps.find(s => s.state === 'now')?.label).toBe('Seal failing tests')

  const busy = guide({ ...SNAP, tree: null, work: WORK(), procs: [{ pid: 1, secs: 9, args: '/usr/bin/hexa spec tests ADR-7 --crate x' }] })
  expect(busy.now).toMatchObject({ who: 'hexa', text: 'Wait: hexa spec tests ADR-7 --crate x is running.' })
})

test('with no ADR in the loop the guide falls back to the inbox, then hexa\'s next step', () => {
  expect(guide({ ...SNAP, tree: null, work: null, pending: [{ kind: 'adr', id: 'ADR-9', title: 'x', scenarios: null }] }).now.action)
    .toEqual({ kind: 'tab', label: 'Review them', tab: 'inbox' })
  expect(guide({ ...SNAP, tree: null, work: null, next: { text: 'do x', command: 'hexa status' } }).now.action)
    .toEqual({ kind: 'run', label: 'Run it', argv: ['hexa', 'status'] })
  expect(guide({ ...SNAP, tree: null, work: null }).now.text).toBe('Nothing is in flight.')
})

test('a refused next step becomes the list of what blocks it, each with whose it is', () => {
  const finish = [
    { kind: 'unpushed', what: '16 commits not on github/main', fix: 'push it: git push' },
    { kind: 'task', what: '[ ] 3 Land on main', fix: 'finish it, then: hexa loop task done 3' },
    { kind: 'unlanded', what: 'agent/c6b: 11 commits not on main (/p/x)', fix: 'land it: hexa dev worktree merge agent/c6b --force' },
    { kind: 'landed', what: '1 worktree already on main and clean: agent/cos (/p/y)', fix: 'remove them: hexa dev worktree cleanup --force' },
    { kind: 'orientation', what: 'the code graph is stale: graph context answers about old code', fix: 'hexa graph build' },
  ]
  const other = { ...SNAP.loop, session: '0714b968aaaa', adr: 'ADR-2612030826', thisSession: false, alive: true, checklist: [{ n: 3, title: 'Land on main', status: 'todo' }] }
  const s = { ...SNAP, tree: null, work: null, finish, otherLoops: [other], next: { text: 'move to done', command: 'hexa loop stage done' },
    loop: { ...SNAP.loop, adr: 'none', stage: 'harden', checklist: [] } }
  const bs = blockers(s)
  expect(bs.map(b => b.who)).toEqual(['you', 'other', 'you', 'agent', 'agent'])
  expect(bs[1]?.why).toBe('Session 0714b968 is on ADR-2612030826. It finishes this; wait for it.')
  expect(bs[2]).toMatchObject({ text: 'agent/c6b: 11 commits not on main', action: { kind: 'copy', cmd: 'hexa dev worktree merge agent/c6b --force' } })
  expect(bs[0]?.action).toEqual({ kind: 'copy', label: 'Copy git push', cmd: 'git push' })

  const g = guide(s, 'hexa refused it')
  expect(g.title).toBe('A small change (no ADR) · stage harden · gate x')
  expect(g.blockers.length).toBe(5)
  // What needs the person comes first; the optional push after it, then housekeeping, then other sessions'.
  expect(g.blockers.map(b => b.who)).toEqual(['you', 'you', 'agent', 'agent', 'other'])
  expect(g.blockers[1]?.optional).toBe(true)
  expect(g.now.text).toBe('agent/c6b: 11 commits not on main')
  expect(g.now.who).toBe('you')

  // With only housekeeping and a push left, the guide says plainly that nothing needs the person.
  const quiet = guide({ ...s, otherLoops: [], finish: [finish[0]!, finish[3]!, finish[4]!] }, 'hexa refused it')
  expect(quiet.now).toMatchObject({ who: 'agent', text: 'Nothing here needs you.', action: null })
  expect(quiet.now.why).toContain('2 housekeeping items')
  expect(quiet.blockers.map(b => b.who)).toEqual(['you', 'agent', 'agent'])
  expect(fixCommand('finish it, then: hexa loop task done 3')).toBe('hexa loop task done 3')
  expect(fixCommand('close it out, once everything above is done: hexa loop stage done')).toBe('hexa loop stage done')
})

test('an edited sealed test waits in the inbox and the guide, with the sha hexa asks to confirm', () => {
  const sealed = new Map([['ADR-7', ['hexa-cli/tests/adr_7_spec.rs']], ['ADR-8', ['x.rs']]])
  const p = pendingAmends(sealed, ['hexa-cli/tests/adr_7_spec.rs', 'other.rs'])
  expect(p).toEqual([{ kind: 'amend', id: 'ADR-7', title: 'Sealed test edited: hexa-cli/tests/adr_7_spec.rs', scenarios: null, file: 'hexa-cli/tests/adr_7_spec.rs' }])
  expect(pendingAmends(sealed, [])).toEqual([])
  const sha = 'a'.repeat(64)
  expect(amendSha(`  To record it, as shown:\n\n    hexa spec amend ADR-7 --file f.rs --reason "x" --confirm ${sha}\n`)).toBe(sha)
  expect(amendSha('nothing')).toBeNull()
  const g = guide({ ...SNAP, tree: null, work: WORK({ spec: 'sealed' }), pending: p })
  expect(g.now).toMatchObject({ who: 'you', text: 'Review the edit to a sealed test of ADR-7 and record it.', action: { kind: 'tab', tab: 'inbox' } })
})

test('a sealed test that already matches its recorded seal waits for no amend (factum, 2026-12-04)', () => {
  // The edit was amended and resealed in the working tree, the spec record not yet
  // committed: hexa spec amend says "nothing to amend", so the panel must not offer it.
  const sealed = new Map([['ADR-7', ['a.rs', 'b.rs']]])
  const p = pendingAmends(sealed, ['a.rs', 'b.rs'], new Set(['a.rs']))
  expect(p.map(x => x.file)).toEqual(['b.rs'])
  expect(pendingAmends(sealed, ['a.rs'], new Set(['a.rs']))).toEqual([])
})

test('every command the pane runs carries this session\'s id, so hexa answers for this session\'s loop', async ($, on) => {
  ENVS.length = 0
  engine(on)
  on('session.id', () => ({ value: 'sess-123' }))
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  expect(ENVS.length).toBeGreaterThan(0)
  expect(ENVS.filter(x => x?.HEXA_SESSION_ID !== 'sess-123')).toEqual([])
})

test('a spec\'s sealed files are read from the map hexa writes, and from an older list', () => {
  expect(sealedOf({ 'hexa-cli/tests/a_spec.rs': 'abc', 'b.rs': 'def' })).toEqual(['hexa-cli/tests/a_spec.rs', 'b.rs'])
  expect(sealedOf(['x.rs'])).toEqual(['x.rs'])
  expect(sealedOf(undefined)).toEqual([])
})

test('what is open is a housekeeping count on Road, and each item with its button on Work', async ($, on) => {
  const savedNext = STATUS.next
  const savedOpen = FINISH.open.slice()
  const savedPs = PS.text
  const savedAdr = ADR_TEXT.text
  // The loop's ADR is finished: what is left is housekeeping and a push.
  const loop = STATUS.loop.loops[0]!
  const savedAdrId = loop.adr
  loop.adr = 'ADR-9'
  const boardAdr = BOARD.adrs.find((a: any) => a.id === 'ADR-9')!
  boardAdr.state = 'built'
  ADR_TEXT.text = '# ADR-9: done\n\n**Status:** Completed\n'
  STATUS.next = { text: 'move to done', command: 'hexa loop stage done' }
  PS.text = '  44 9 vim\n'
  FINISH.open.push(
    { kind: 'landed', what: '1 worktree already on main and clean: agent/cos (/p/y)', fix: 'remove them: hexa dev worktree cleanup --force' },
    { kind: 'orientation', what: 'the code graph is stale: graph context answers about old code', fix: 'hexa graph build' },
  )
  engine(on)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await $.ui.mount({ ...PANE, surface: 'terminal' })
  try {
    await ui.press({ key: 'tab-overview' })
    expect(await ui.find({ type: 'Text', text: /Nothing here needs you/ })).toBeDefined()
    // The open items are one count among the needs (ADR-2612041155 §7); the help texts are gone.
    expect((await ui.find({ type: 'Text', text: /housekeeping/ }))?.text).toMatch(/\b3\b/)
    expect(await ui.find({ type: 'Button', key: 'help' } as any)).toBeUndefined()
    // On Work, each item, and a button for each that is a hexa command.
    await ui.press({ key: 'tab-work' })
    expect(await ui.find({ type: 'Text', text: /^git push$/ })).toBeDefined()
    // Keyed by the command, so a press's result stays on its own row.
    expect(await ui.find({ type: 'Button', key: 'fin-run-hexa dev worktree cleanup --force' } as any)).toBeDefined()
    expect(await ui.find({ type: 'Button', key: 'fin-run-hexa graph build' } as any)).toBeDefined()
  } finally {
    STATUS.next = savedNext
    PS.text = savedPs
    ADR_TEXT.text = savedAdr
    loop.adr = savedAdrId
    boardAdr.state = 'proposed'
    FINISH.open.length = 0
    FINISH.open.push(...savedOpen)
    await ui.unmount()
  }
})

test('hexa\'s next step reads as a sentence, without its worktree path or stage prefix', () => {
  expect(plainNext('ADR-2612030826 (worktree /var/home/u/hexa): stage build: the gate is recorded and no task is pending — move to harden'))
    .toBe('The gate is recorded and no task is pending: move to harden')
  expect(plainNext('none (worktree /p/x): stage harden: run the gate')).toBe('Run the gate')
  expect(plainNext('something hexa says')).toBe('Something hexa says')
})

test('the running command shows the project as . and drifted ADRs say what drift means', () => {
  expect(tidyArgs('analyze /var/home/u/hexa', '/var/home/u/hexa')).toBe('analyze .')
  expect(tidyArgs('analyze /elsewhere', '/var/home/u/hexa')).toBe('analyze /elsewhere')
  const s: any = { procs: [{ args: 'hexa analyze /p/hexa' }], runs: [], project: '/p/hexa', pending: [] }
  expect(headline(s)).toBe('Running: analyze .')
  const { board } = parseBoard({
    summary: { percent: 87, built: 1, units: 2, drift: 1, by_state: {} },
    adrs: [{ id: 'ADR-1', state: 'built', drift: ['status-behind-evidence'] }, { id: 'ADR-2', state: 'built', drift: [] }],
  })
  expect(board?.adrs).toBe(2)
  expect(board?.drifted).toEqual([{ id: 'ADR-1', why: 'work is built from it, but its status has not caught up: if it is still Proposed, it needs your acceptance; if every part is built, close it from its loop with hexa loop stage done' }])
})

test('hexa\'s own state files are not counted as uncommitted work', () => {
  expect(workCount(' M .hexa/loop.json\n M .hexa/memory.jsonl\n')).toBe(0)
  expect(workCount(' M .hexa/loop.json\n M src/a.rs\n?? docs/x.md\n')).toBe(2)
})

test('CI names the job and step that failed, and says when it is still running', () => {
  const runs = [
    { name: 'CI', status: 'in_progress', conclusion: '', url: 'u1', databaseId: 1 },
    { name: 'CodeQL', status: 'completed', conclusion: 'success', url: 'u2', databaseId: 2 },
  ]
  const jobs = { u1: { jobs: [
    { name: 'lint', status: 'completed', conclusion: 'failure', steps: [{ name: 'Lint', conclusion: 'failure' }] },
    { name: 'gates', status: 'in_progress', conclusion: null, steps: [] },
  ] } }
  const ci = parseCi('ba4300c', runs, jobs)
  expect(ci?.state).toBe('failing')
  expect(ci?.runs[0]).toMatchObject({ name: 'CI', failed: ['lint: Lint'], running: ['gates'] })
  expect(parseCi('abc', [runs[1]], {})?.state).toBe('passing')
  expect(parseCi('abc', [{ ...runs[0], conclusion: '' }], { u1: { jobs: [{ name: 'gates', status: 'in_progress', steps: [] }] } })?.state).toBe('running')
  expect(parseCi('abc', [], {})?.state).toBe('none')
  expect(parseCi('abc', null, {})).toBeNull()
})

test('a worktree with nothing of its own gets a button that removes it alone', async ($, on) => {
  const ran: string[] = []
  const spawned: string[] = []
  // With work of its own (11 commits, 2 files) there is no button.
  engine(on, ran, [], spawned)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  let ui = await $.ui.mount({ ...PANE, surface: 'terminal' })
  await ui.press({ key: 'tab-work' })
  expect(await ui.find({ type: 'Button', key: 'rm-agent/x' } as any)).toBeUndefined()
  await ui.unmount()
  const saved = { ...AGENT_X }
  AGENT_X.revList = '451\t0\n'
  AGENT_X.status = ''
  try {
    await $.command.run({ command: 'hexa-panel', args: '' } as any)
    ui = await $.ui.mount({ ...PANE, surface: 'terminal' })
    await ui.press({ key: 'refresh' })
    await settle()
    await ui.press({ key: 'tab-work' })
    await ui.press({ key: 'rm-agent/x' })
    // A removal that discards nothing runs at once (ADR-2612041155 §5): hexa itself refuses if anything would be lost.
    for (let i = 0; i < 20 && !spawned.includes('hexa dev worktree remove agent/x'); i++) await settle()
    expect(spawned).toContain('hexa dev worktree remove agent/x')
    expect(await ui.find({ type: 'Button', key: 'confirm-run' } as any)).toBeUndefined()
  } finally {
    AGENT_X.revList = saved.revList
    AGENT_X.status = saved.status
    await ui.unmount()
  }
})

test('a spec reads as Markdown: a section per decision, each scenario with Given, When and Then', () => {
  const md = specMarkdown({
    adr: 'ADR-7', feature: 'paging', description: 'Split a list into pages',
    specs: [
      { id: 'S01', decision: ['§1'], kind: 'example', description: 'An even split', given: '10 items', when: 'paged by 5', then: '2 pages' },
      { id: 'S02', decision: ['§1'], kind: 'negative', description: 'No empty page', given: '10 items', when: 'paged by 5', then: 'no third page' },
      { id: 'S03', decision: ['§2'], kind: 'property', description: 'Every item once', given: 'any list', when: 'paged', then: 'each item on one page' },
    ],
  })!
  expect(md).toContain('# paging')
  expect(md).toContain('*3 scenarios · Not accepted yet.*')
  expect(md).toContain('## §1')
  expect(md).toContain('### S02 · No empty page *(must refuse)*')
  expect(md).toContain('### S03 · Every item once *(for every case)*')
  expect(md).toContain('- **Given** 10 items\n- **When** paged by 5\n- **Then** 2 pages')
  expect(md.indexOf('## §1')).toBeLessThan(md.indexOf('## §2'))
  expect(specMarkdown({ adr: 'x', accepted: { by: 'Gary', at: '2026-12-03T17:53:22Z' }, specs: [{ id: 'S1', decision: ['§1'], description: 'd', given: 'g', when: 'w', then: 't' }] }))
    .toContain('Accepted by Gary on 2026-12-03.')
  expect(specMarkdown({})).toBeNull()
})

test('the supervisor section says whether it runs, what its last pass did, and what needs you', async ($, on) => {
  const spawned: string[] = []
  engine(on, [], [], spawned)
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await $.ui.mount({ ...PANE, props: { ...PANE.props, scroll: { offset: 0, bodyRows: 400 } }, surface: 'terminal' })
  try {
    await ui.press({ key: 'tab-work' })
    expect(await ui.find({ type: 'Text', text: /running · pass 4/ })).toBeDefined()
    expect(await ui.find({ type: 'Text', text: /acted on 0 · \$3\.41 spent today/ })).toBeDefined()
    expect(await ui.find({ type: 'Text', text: /^1 needs you$/ })).toBeDefined()
    expect(await ui.find({ type: 'Text', text: /add a `## Gate` section to ADR-5/ })).toBeDefined()
    expect(await ui.find({ type: 'Text', text: /^1 waiting on something else/ })).toBeDefined()
    // A pass now runs at once; stopping it is confirmed first.
    await ui.press({ key: 'sv-wake' })
    await settle()
    expect(spawned).toContain('hexa supervise wake')
  } finally {
    await ui.unmount()
  }
  const off = parseSupervisor({ service: { running: false, pid: null }, pass: 0, last: null })
  expect(off).toMatchObject({ running: false, pass: 0, at: null, forYou: [], waiting: 0 })
  expect(parseSupervisor({})).toBeNull()
})

test('the footer names the hexa version and the commit it was built from', async ($, on) => {
  engine(on, [], [], [])
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await $.ui.mount({ ...PANE, props: { ...PANE.props, scroll: { offset: 0, bodyRows: 400 } }, surface: 'terminal' })
  try {
    // The version is in the header; the footer names the commit it was built from.
    expect(await ui.find({ type: 'Text', text: /^@ 1a99fa6 \(dirty\) · updated/ })).toBeDefined()
    expect(await ui.find({ type: 'Text', text: /^hexa 26\.11\.19 │/ })).toBeDefined()
  } finally {
    await ui.unmount()
  }
  expect(parseVersion('hexa 26.11.19 (abc1234)')).toEqual({ version: '26.11.19', commit: 'abc1234', dirty: false })
  expect(parseVersion('hexa 26.11.19')).toEqual({ version: '26.11.19', commit: null, dirty: false })
  expect(parseVersion('nope')).toBeNull()
})

test('Run it on the overview hands the command to Claude in the chat, not to the Run tab', async ($, on) => {
  const spawned: string[] = []
  const asked: string[] = []
  engine(on, [], [], spawned)
  on('prompt.submit', async (_$: any, e: any) => {
    asked.push(e.text)
    return { drop: 'test' } as any
  })
  const loop = STATUS.loop.loops[0]!
  const savedAdr = loop.adr
  const savedPs = PS.text
  const boardAdr = BOARD.adrs.find((a: any) => a.id === 'ADR-9')!
  loop.adr = 'none'
  PS.text = '  44 9 vim\n'
  boardAdr.state = 'built'
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await $.ui.mount({ ...PANE, props: { ...PANE.props, scroll: { offset: 0, bodyRows: 400 } }, surface: 'terminal' })
  try {
    await ui.press({ key: 'guide-act' })
    for (let i = 0; i < 10 && !asked.length; i++) await settle()
    expect(asked.length).toBe(1)
    expect(asked[0]).toMatch(/^Run `hexa .+` and tell me what it did\.$/)
    expect(spawned.filter(c => !/--json|--version|^git /.test(c))).toEqual([])
  } finally {
    loop.adr = savedAdr
    PS.text = savedPs
    boardAdr.state = 'proposed'
    await ui.unmount()
  }
})

test('a branch not on main can be dropped from the pane, and a copied command handed to Claude', async () => {
  const s: any = { ...SNAP, finish: [
    { kind: 'unlanded', what: 'supervise/ADR-9: 1 commit not on main (/w)', fix: 'land it: hexa dev worktree merge supervise/ADR-9 --force' },
  ] }
  const b = blockers(s)[0]!
  expect(b.action).toMatchObject({ kind: 'copy', cmd: 'hexa dev worktree merge supervise/ADR-9 --force' })
  expect(b.more).toEqual([{ kind: 'run', label: 'Drop the branch', argv: ['hexa', 'dev', 'worktree', 'remove', 'supervise/ADR-9', '--discard'] }])
  // Dropping commits is confirmed first, and says it reaches the remote.
  const r = risk(['dev', 'worktree', 'remove', 'supervise/ADR-9', '--discard'], [])
  expect(r).toMatchObject({ level: 'outward', confirm: true })
})

test('each item the supervisor hands the person has a way to act on it from the pane', async ($, on) => {
  // An acceptance is the person's: the pane's Accept, never a run handed to Claude.
  expect(svAction({ adr: 'ADR-5', why: 'its spec is drafted', next: 'hexa spec accept ADR-5' })).toEqual({ kind: 'accept', target: { kind: 'spec', id: 'ADR-5' } })
  // A command with a placeholder, or a step in words, goes to Claude with what the supervisor said.
  const seal = svAction({ adr: 'ADR-7', why: 'its spec is accepted and has no sealed tests', next: 'hexa spec tests ADR-7 --crate <dir>' })
  expect(seal.kind).toBe('ask')
  expect((seal as any).text).toMatch(/ADR-7 needs me: its spec is accepted.*hexa spec tests ADR-7 --crate <dir>/)
  expect(svAction({ adr: 'ADR-5', why: 'it records no gate', next: 'add a `## Gate` section to ADR-5' }).kind).toBe('ask')
  const asked: string[] = []
  engine(on, [], [], [])
  on('prompt.submit', async (_$: any, e: any) => {
    asked.push(e.text)
    return { drop: 'test' } as any
  })
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  const ui = await $.ui.mount({ ...PANE, props: { ...PANE.props, scroll: { offset: 0, bodyRows: 400 } }, surface: 'terminal' })
  try {
    await ui.press({ key: 'tab-work' })
    await ui.press({ key: 'sv-ask-sv-ADR-5-it-records-no-gate-w' })
    for (let i = 0; i < 10 && !asked.length; i++) await settle()
    expect(asked[0]).toMatch(/ADR-5 needs me: it records no gate/)
  } finally {
    await ui.unmount()
  }
})

test('a suggested command with a placeholder is never run as it stands; Claude is asked to fill it in', () => {
  expect(hasPlaceholder(['hexa', 'spec', 'tests', 'ADR-7', '--crate', '<dir>'])).toBe(true)
  // The shape that reached hexa: a placeholder with a space, split in two.
  expect(hasPlaceholder(['hexa', 'spec', 'tests', 'ADR-7', '--crate', '<crate', 'dir>'])).toBe(true)
  expect(hasPlaceholder(['hexa', 'spec', 'tests', 'ADR-7', '--crate', 'hexa-cli'])).toBe(false)
  expect(hasPlaceholder(['hexa', 'loop', 'gate', 'cargo test 2>&1 | head'])).toBe(false)
  expect(fillInText(['hexa', 'spec', 'tests', 'ADR-7', '--crate', '<dir>'])).toMatch(/hexa spec tests ADR-7 --crate .<dir>.*placeholder to fill in/)
})


test('an ask is read from hexa ask list --json, and an answer tells Claude what to run', () => {
  const asks = parseAsks([
    { id: 'push-main', question: 'Push the 5 commits?', options: [{ label: 'Push', command: 'git push github main' }, { label: 'Not yet', command: '' }] },
    { id: 'bad', question: 'no options', options: [] },
    'junk',
  ])
  expect(asks.map(a => a.id)).toEqual(['push-main'])
  const a = asks[0]!
  expect(answerText(a, a.options[0]!)).toBe('My answer to "Push the 5 commits?": Push. Run `git push github main` and tell me what it did.')
  expect(answerText(a, a.options[1]!)).toBe('My answer to "Push the 5 commits?": Not yet. Carry on with that.')
  expect(parseAsks(null)).toEqual([])
})

test('a spec that changed since it was accepted is pending again, naming who accepted it', () => {
  const got = staleSpecs([
    { adr: 'ADR-1', feature: 'f1', scenarios: 3, acceptance: 'none', accepted_by: null },
    { adr: 'ADR-2', feature: 'f2', scenarios: 4, acceptance: 'holds', accepted_by: 'Gary' },
    { adr: 'ADR-3', feature: 'f3', scenarios: 8, acceptance: 'stale', accepted_by: 'Gary' },
  ])
  expect(got).toEqual([{ kind: 'spec', id: 'ADR-3', title: 'f3 (changed since Gary accepted it)', scenarios: 8, again: true }])
  expect(staleSpecs(null)).toEqual([])
})

test('an answer that accepts a spec or an ADR opens it for the person; it is never handed to Claude', () => {
  expect(acceptTarget('hexa spec accept ADR-2612031730')).toEqual({ kind: 'spec', id: 'ADR-2612031730' })
  expect(acceptTarget('hexa adr accept ADR-7 --rationale x')).toEqual({ kind: 'adr', id: 'ADR-7' })
  expect(acceptTarget('hexa spec amend ADR-9 --file hexa-cli/tests/a.rs')).toEqual({ kind: 'amend', id: 'ADR-9', file: 'hexa-cli/tests/a.rs' })
  expect(acceptTarget('git push github main')).toBeNull()
  expect(acceptTarget('')).toBeNull()
})

test('the pane names the directory it reads, with home as ~', () => {
  expect(homePath('/home/u/projects/hexa')).toBe('~/projects/hexa')
  expect(homePath('/home/gary/projects/hexa/')).toBe('~/projects/hexa')
  expect(homePath('/srv/work/app')).toBe('/srv/work/app')
  expect(homePath('/home/gary')).toBe('~')
})

test('an ADR the board found only on another branch or worktree is not offered for acceptance here', () => {
  const { proposed } = parseBoard({
    summary: { percent: 0, built: 0, units: 0, drift: 0, by_state: {} },
    adrs: [
      { id: 'ADR-1', title: 'Here', state: 'proposed', in_current: true },
      { id: 'ADR-2', title: 'Elsewhere', state: 'proposed', in_current: false, elsewhere: ['feat/x'] },
      { id: 'ADR-3', title: 'Older board, no field', state: 'proposed' },
    ],
  })
  expect(proposed.map(p => p.id)).toEqual(['ADR-1', 'ADR-3'])
})

test('the open release is read with its items; a release that is not open is none', () => {
  const j = {
    version: '26.12.2', is_open: true, latest_tag: '26.12.1', next_version: '26.12.3',
    done_items: [{ adr: 'ADR-1', title: 'One' }],
    open: [{ adr: 'ADR-2', title: 'Two', missing: ['no spec'], command: 'hexa spec draft ADR-2' }],
    deferred_items: [{ adr: 'ADR-3', title: 'Three', to: '26.12.3' }],
    later: ['26.12.3'],
    unscheduled_adrs: [{ adr: 'ADR-4', title: 'Four' }],
    unscheduled_workplans: ['wp-a'],
  }
  const r = parseRelease(j)!
  expect(r.version).toBe('26.12.2')
  expect(r.done.map(x => x.adr)).toEqual(['ADR-1'])
  expect(r.open[0]).toEqual({ adr: 'ADR-2', title: 'Two', missing: ['no spec'], command: 'hexa spec draft ADR-2' })
  expect(r.deferred[0]?.to).toBe('26.12.3')
  expect(r.unscheduled).toEqual([{ adr: 'ADR-4', title: 'Four' }])
  expect(r.unscheduledPlans).toEqual(['wp-a'])
  expect(parseRelease({ ...j, is_open: false })).toBeNull()
  expect(parseRelease({ version: null, done: [], open: [] })).toBeNull()
})

test('the ADR file a scope or defer wrote is read from what hexa printed', () => {
  expect(releasedPath('✓ ADR-1 is in release 26.12.2 (docs/adrs/ADR-1-x.md)\n')).toBe('docs/adrs/ADR-1-x.md')
  expect(releasedPath('✓ ADR-1 moved from release 26.12.2 to 26.12.3 (docs/adrs/ADR-1-x.md)')).toBe('docs/adrs/ADR-1-x.md')
  expect(releasedPath('nothing')).toBeNull()
})

test('a spec whose scenarios record their red commit is sealed, and its scenarios with no test are counted', () => {
  const j = {
    accepted: { by: 'G' },
    sealed: ['hexa-cli/tests/adr_1_spec.rs'],
    specs: [{ id: 'S01', test: 'a::b', red: 'abc' }, { id: 'S02', test: null, red: null }],
  }
  expect(specState(j)).toEqual({ spec: 'sealed', scenarios: 2, sealed: ['hexa-cli/tests/adr_1_spec.rs'], pending: 1 })
  expect(specState({ ...j, specs: [{ id: 'S01' }] }).spec).toBe('accepted')
  expect(specState({ ...j, red: 'abc', specs: [] }).spec).toBe('sealed')
  expect(specState({ specs: [] }).spec).toBe('draft')
})

test('a gate names the crate its tests go in', () => {
  expect(crateOfGate('cargo test -p hexa-cli --test adr_1')).toBe('hexa-cli')
  expect(crateOfGate('cargo test --package hexa-core')).toBe('hexa-core')
  expect(crateOfGate('npm test')).toBeNull()
})

test('a sealed spec with scenarios left asks for them by hand, never a regeneration with a placeholder', () => {
  const g = guide({ ...SNAP, tree: null, work: WORK({ spec: 'sealed', sealed: ['t.rs'], pending: 4, scenarios: 24 }) })
  expect(g.now.text).toContain('4 of 24')
  expect(g.now.action?.kind).toBe('ask')
  const fresh = guide({ ...SNAP, tree: null, work: WORK(), loop: { ...(SNAP as any).loop, gate: 'cargo test -p hexa-cli' } })
  const a = fresh.now.action as any
  expect(a.kind).toBe('run')
  expect(a.argv).toEqual(['hexa', 'spec', 'tests', 'ADR-7', '--crate', 'hexa-cli'])
  const none = guide({ ...SNAP, tree: null, work: WORK(), loop: null }).now.action as any
  if (none?.kind === 'copy') expect(none.cmd).not.toContain('<crate dir>')
})

test('a job the supervisor started runs in its own worktree: it is marked, and is not the work that blocks this checkout', () => {
  const ps = [
    '  10     1   7200 /home/u/.local/bin/hexa supervise serve',
    '  20    10     52 /home/u/.local/bin/hexa spec tests ADR-1 --crate hexa-exec',
    '  30    25      5 /home/u/.local/bin/hexa do gate --files a -e t -m m',
    '  25     1    900 bash',
  ].join('\n')
  const p = parsePs(ps)
  expect(p.find(x => x.pid === 20)?.supervisor).toBe(true)
  expect(p.find(x => x.pid === 30)?.supervisor).toBeUndefined()
  const g = guide({ ...SNAP, tree: null, work: WORK({ spec: 'sealed', sealed: ['t.rs'] }), procs: p.filter(x => x.pid !== 30) })
  expect(g.now.text).not.toContain('is running')
  expect(parsePs('  42  75 /x/hexa do run t')[0]).toEqual({ pid: 42, secs: 75, args: 'hexa do run t' })
})

test('the close-out steps never block hexa loop stage done, which carries them out', () => {
  const loop = { ...(SNAP as any).loop, checklist: [{ n: 1, title: 'Land on main', status: 'done', closeout: 'land' }, { n: 2, title: 'Close ADR-1', status: 'todo', closeout: 'close' }] }
  expect(blockedReason(['hexa', 'loop', 'stage', 'done'], { ...SNAP, loop } as any, [], 0)).toBeNull()
  const work = { ...loop, checklist: [...loop.checklist, { n: 3, title: 'Build it', status: 'todo' }] }
  expect(blockedReason(['hexa', 'loop', 'stage', 'done'], { ...SNAP, loop: work } as any, [], 0)).toContain('Build it')
})
