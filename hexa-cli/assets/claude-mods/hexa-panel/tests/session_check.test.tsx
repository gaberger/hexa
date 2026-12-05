// The pane never calls a hexa project "not a hexa project": not while it is
// still looking for .hexa/ (a reload draws the open pane at once), and not
// after a failed look that /hexa-panel can repeat. Written before the fix.
import { expect, test } from 'claude-code/testing'

const HEXA = '/w/hexa-project'

type Seen = { opened: string[]; ran: string[] }

/** `look` answers whether `<cwd>/.hexa` exists; it may wait or throw. */
function engine(on: any, look: (p: string) => Promise<boolean> | boolean): Seen {
  const seen: Seen = { opened: [], ran: [] }
  const path = (e: any) => String(e?.path ?? e)
  on('session.start', (_: any, e: any) => ({ cwd: e.cwd }))
  on('session.cwd', () => ({ value: HEXA }))
  on('session.id', () => ({ value: 'sess-1' }))
  on('fs.exists', async (_: any, e: any) => ({ value: await look(path(e)) }))
  on('fs.stat', async (_: any, e: any) => {
    if (!(await look(path(e)))) throw Object.assign(new Error(`ENOENT: ${path(e)}`), { code: 'ENOENT' })
    return { value: { kind: 'directory', size: 0, mtimeMs: 0 } }
  })
  on('fs.read', () => {
    throw Object.assign(new Error('ENOENT'), { code: 'ENOENT' })
  })
  on('fs.list', () => ({ value: [] }))
  on('process.run', (_: any, e: any) => {
    seen.ran.push(e.argv.join(' '))
    return { value: { exitCode: 1, stdout: '', stderr: 'not here', isStdoutTruncated: false, isStderrTruncated: false } }
  })
  on('ui.open', (_: any, e: any) => {
    seen.opened.push(String(e?.id ?? ''))
    return { value: { isPlaced: true } }
  })
  on('clock.every', () => ({ value: undefined }))
  on('clock.now', () => ({ value: 1_000_000 }))
  on('command.register', (_: any, e: any) => ({ value: { command: String(e?.name ?? '') } }))
  on('ui.toast', () => ({ value: undefined }))
  on('ui.notify', () => ({ value: { isSent: true, channel: 'test' } }))
  return seen
}

const mount = ($: any) =>
  $.ui.mount({
    plugin: 'hexa-panel',
    component: 'Pane',
    requestId: 'hexa',
    surface: 'terminal',
    props: { title: 'hexa', isFocused: false, bodyColumns: 60, placement: 'dock', scroll: { offset: 0, bodyRows: 40 }, view: {} },
  } as any)

test('while it is still looking for .hexa/, the pane does not say the folder is not a hexa project', async ($, on) => {
  let release: () => void = () => {}
  const waiting = new Promise<void>(r => (release = r))
  engine(on, async p => {
    await waiting
    return p === `${HEXA}/.hexa`
  })
  const started = $.session.start({ cwd: HEXA, surface: 'terminal', isInteractive: true })
  const ui = await mount($)
  try {
    expect(await ui.find({ type: 'Text', text: /not a hexa project/ })).toBeUndefined()
  } finally {
    release()
    await started
    await ui.unmount()
  }
  // Once it knows, it still does not.
  const after = await mount($)
  expect(await after.find({ type: 'Text', text: /not a hexa project/ })).toBeUndefined()
  await after.unmount()
})

test('a look for .hexa/ that failed is repeated by /hexa-panel, and the pane then shows the project', async ($, on) => {
  let fail = true
  const seen = engine(on, p => {
    if (fail) throw new Error('the engine could not answer yet')
    return p === `${HEXA}/.hexa`
  })
  await $.session.start({ cwd: HEXA, surface: 'terminal', isInteractive: true })
  fail = false
  await $.command.run({ command: 'hexa-panel', args: '' } as any)
  for (let i = 0; i < 10 && !seen.ran.includes('hexa status --json'); i++) await new Promise(r => setTimeout(r, 10))
  expect(seen.ran).toContain('hexa status --json')
  const ui = await mount($)
  expect(await ui.find({ type: 'Text', text: /not a hexa project/ })).toBeUndefined()
  await ui.unmount()
})
