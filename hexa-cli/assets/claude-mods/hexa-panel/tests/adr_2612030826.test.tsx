// ADR-2612030826 §3: hexa-panel opens itself and polls only in a hexa project.
// Written from the spec's scenarios S05, S06, S07 and S09, before the code.
import { expect, test } from 'claude-code/testing'

const HEXA = '/w/hexa-project'
const PLAIN = '/w/plain-project'

/** What the pane did, as the engine beneath it saw. */
type Seen = { opened: string[]; ran: string[]; timers: number; registered: string[]; probed: string[] }

/**
 * The engine beneath the pane. `hexaDirs` are the folders that hold `.hexa/`;
 * every file-system question about a path is answered from them, so the pane
 * may ask in any of the ways the engine offers.
 */
function engine(on: any, hexaDirs: string[]): Seen {
  const seen: Seen = { opened: [], ran: [], timers: 0, registered: [], probed: [] }
  const isHexa = (p: string) => hexaDirs.some(d => p === `${d}/.hexa` || p === `${d}/.hexa/`)
  const path = (e: any) => String(e?.path ?? e)
  on('session.start', (_: any, e: any) => ({ cwd: e.cwd }))
  on('fs.exists', (_: any, e: any) => {
    seen.probed.push(path(e))
    return { value: isHexa(path(e)) }
  })
  on('fs.stat', (_: any, e: any) => {
    seen.probed.push(path(e))
    if (!isHexa(path(e))) throw Object.assign(new Error(`ENOENT: ${path(e)}`), { code: 'ENOENT' })
    return { value: { kind: 'directory', size: 0, mtimeMs: 0 } }
  })
  on('fs.list', (_: any, e: any) => {
    seen.probed.push(path(e))
    const dir = hexaDirs.find(d => path(e) === d)
    return { value: dir ? [{ name: '.hexa', kind: 'directory', size: 0 }] : [] }
  })
  on('fs.read', () => {
    throw Object.assign(new Error('ENOENT'), { code: 'ENOENT' })
  })
  on('process.run', (_: any, e: any) => {
    seen.ran.push(e.argv.join(' '))
    return { value: { exitCode: 1, stdout: '', stderr: 'not here', isStdoutTruncated: false, isStderrTruncated: false } }
  })
  on('ui.open', (_: any, e: any) => {
    seen.opened.push(String(e?.id ?? ''))
    return { value: { isPlaced: true } }
  })
  on('clock.every', () => {
    seen.timers++
    return { value: undefined }
  })
  on('clock.now', () => ({ value: 1_000_000 }))
  on('command.register', (_: any, e: any) => {
    seen.registered.push(String(e?.name ?? ''))
    return { value: { command: String(e?.name ?? '') } }
  })
  on('ui.toast', () => ({ value: undefined }))
  on('ui.notify', () => ({ value: { isSent: true, channel: 'test' } }))
  return seen
}

const hexaRuns = (s: Seen) => s.ran.filter(c => c.startsWith('hexa '))

/** S05 */
test('hexa-panel opens in a hexa project', async ($, on) => {
  const seen = engine(on, [HEXA])
  await $.session.start({ cwd: HEXA, surface: 'terminal', isInteractive: true })
  // It looked for the project's .hexa/ before deciding.
  expect(seen.probed.some(p => p.startsWith(`${HEXA}/.hexa`) || p === HEXA)).toBe(true)
  expect(seen.opened.length).toBeGreaterThan(0)
  expect(seen.ran).toContain('hexa status --json')
  expect(seen.timers).toBe(1)
})

/** S06 */
test('outside a hexa project the pane opens nothing, runs nothing and starts no timer', async ($, on) => {
  const seen = engine(on, [])
  await $.session.start({ cwd: PLAIN, surface: 'terminal', isInteractive: true })
  expect(seen.opened).toEqual([])
  expect(seen.ran).toEqual([])
  expect(seen.timers).toBe(0)
  expect(seen.registered).toContain('hexa-panel')
})

/** S07 */
test('/hexa-panel outside a hexa project says so instead of showing an error', async ($, on) => {
  const seen = engine(on, [])
  await $.session.start({ cwd: PLAIN, surface: 'terminal', isInteractive: true })
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  expect(seen.opened.length).toBe(1)
  const ui = await $.ui.mount({
    plugin: 'hexa-panel',
    component: 'Pane',
    requestId: seen.opened[0] ?? 'hexa',
    surface: 'terminal',
    props: { title: 'hexa', isFocused: false, bodyColumns: 60, placement: 'dock', scroll: { offset: 0, bodyRows: 40 }, view: {} },
  } as any)
  const said: any = await ui.find({ type: 'Text', text: /not a hexa project/ })
  expect(said).toBeDefined()
  expect(String(said.text)).toContain('hexa init')
  expect(hexaRuns(seen)).toEqual([])
  await ui.unmount()
})

/** S09 */
test('for any working directory, the pane opens and polls exactly when .hexa/ is there', async ($, on) => {
  const dirs = [HEXA, PLAIN, '/w/b', '/w/c', '/w/d']
  const seen = engine(on, [HEXA, '/w/c'])
  // Sessions in an order that alternates, repeats, and starts outside a project.
  for (const cwd of [PLAIN, HEXA, '/w/b', '/w/c', PLAIN, '/w/d', HEXA]) {
    seen.opened.length = 0
    seen.ran.length = 0
    seen.timers = 0
    await $.session.start({ cwd, surface: 'terminal', isInteractive: true })
    const isProject = cwd === HEXA || cwd === '/w/c'
    expect([cwd, seen.opened.length > 0]).toEqual([cwd, isProject])
    expect([cwd, seen.timers > 0]).toEqual([cwd, isProject])
    if (!isProject) expect([cwd, hexaRuns(seen)]).toEqual([cwd, []])
  }
  expect(dirs.length).toBe(5)
})
