// Opt-in regression test for KDE Plasma on Wayland. Needs a Wayland session with
// a ScreenCast portal that answers by itself, KGlobalAccel on the same bus, and
// CLIPPER_KEYS_DISPLAY: an X display where xdotool presses reach KGlobalAccel.
const { chromium } = require(process.env.CLIPPER_PLAYWRIGHT_MODULE || 'playwright')
const { spawn, spawnSync, execFileSync } = require('node:child_process')
const fs = require('node:fs/promises')
const path = require('node:path')
const os = require('node:os')
const assert = require('node:assert/strict')
const { toQt } = require('../electron/kde-shortcuts')
const root = path.resolve(__dirname, '..')
const executable = process.env.CLIPPER_ELECTRON_PATH || require('electron')
const args = [...(process.env.CLIPPER_ELECTRON_PATH ? [] : [root]), ...(process.getuid() === 0 ? ['--no-sandbox'] : [])]
const pause = ms => new Promise(resolve => setTimeout(resolve, ms))
let child, browser, page, profile, log = ''
const invoke = (channel, ...a) => page.evaluate(([c, a]) => window.clipper.invoke(c, ...a), [channel, a])
async function waitFor(check, message, timeout = 15000) {
  const end = Date.now() + timeout
  while (Date.now() < end) { const value = await check(); if (value) return value; await pause(120) }
  throw Error(message)
}
const press = key => execFileSync('xdotool', ['key', key], { env: { ...process.env, DISPLAY: process.env.CLIPPER_KEYS_DISPLAY } })
const systemKeys = id => execFileSync('gdbus', ['call', '--session', '-d', 'org.kde.kglobalaccel', '-o', '/kglobalaccel', '-m', 'org.kde.KGlobalAccel.shortcutKeys', JSON.stringify(['clipper', id, '', ''])], { encoding: 'utf8' })
/** The call System Settings makes when a person edits a key. */
const editInSystem = (id, key) => execFileSync('gdbus', ['call', '--session', '-d', 'org.kde.kglobalaccel', '-o', '/kglobalaccel', '-m', 'org.kde.KGlobalAccel.setForeignShortcutKeys', JSON.stringify(['clipper', id, 'Clipper', id]), `[([${toQt(key)},0,0,0],)]`])

async function start() {
  log = ''
  child = spawn(executable, [...args, '--remote-debugging-port=0'], { env: { ...process.env, CLIPPER_TEST_DATA: profile }, stdio: ['ignore', 'ignore', 'pipe'] })
  child.stderr.on('data', d => { log += d })
  browser = await chromium.connectOverCDP(await waitFor(() => /listening on (ws:\S+)/.exec(log)?.[1], 'No endpoint'))
  page = await waitFor(() => browser.contexts()[0].pages().find(p => p.url().startsWith('app:')), 'No renderer')
}

async function main() {
  profile = await fs.mkdtemp(path.join(os.tmpdir(), 'clipper-kde-test-'))
  await fs.mkdir(path.join(root, '.test-artifacts'), { recursive: true })
  await fs.writeFile(path.join(profile, 'settings.json'), JSON.stringify({
    setupDone: true, clipsDir: path.join(profile, 'clips'), captureMic: false, captureSystemAudio: false, language: 'es',
  }))
  await start()
  await waitFor(() => systemKeys('default-30').includes(String(toQt('F8'))), 'F8 is not a KDE shortcut')
  console.log('PASS keys are registered in KGlobalAccel')

  await page.locator('aside').getByText('Captura', { exact: true }).click()
  assert.equal(await page.getByText('Capturar una ventana').count(), 0)
  const all = () => page.locator('[data-portal-source]')
  const cards = { first: () => all().first(), nth: n => all().nth(n), locator: x => all().locator(x) }
  await page.getByRole('button', { name: 'Agregar fuente', exact: true }).click()
  await waitFor(async () => await cards.locator('video').count() === 1, 'The first source did not start')
  await page.getByRole('button', { name: 'Agregar fuente', exact: true }).click()
  await waitFor(async () => await cards.locator('video').count() === 2, 'The second source did not start')
  await cards.first().getByLabel('Nombre de la fuente').fill('Juego')
  await cards.first().getByLabel('Nombre de la fuente').press('Enter')
  const settings = await waitFor(async () => { const s = await invoke('settings:get'); return s.sessions[0].name === 'Juego' && s }, 'Rename was not saved')
  assert.equal(settings.sessions.length, 2)
  const second = settings.hotkeys.find(h => h.sessionId === settings.sessions[1].id)
  await waitFor(() => systemKeys(second.id).includes(String(toQt(second.accelerator))), 'The new source has no KDE shortcut')
  await pause(3000)
  await page.screenshot({ path: path.join(root, '.test-artifacts/kde-sources.png') })
  console.log('PASS two portal sources, renamed, each with its own KDE shortcut:', second.accelerator)

  press('F8')
  const [clip] = await waitFor(async () => { const l = await invoke('clips:list'); return l.length && l }, 'F8 did not save')
  assert.equal(clip.source.sessionName, 'Juego')
  press(second.accelerator)
  await waitFor(async () => (await invoke('clips:list')).some(c => c.source.sessionName === 'Fuente 2'), 'The second key did not save')
  assert.equal((await invoke('clips:list')).length, 2)
  console.log('PASS each global key saves its own source once')

  editInSystem('default-30', 'F6')
  await waitFor(async () => (await invoke('settings:get')).hotkeys.find(h => h.id === 'default-30').accelerator === 'F6', 'The KDE edit did not reach Clipper')
  await page.getByRole('button', { name: 'Atajos y ajustes', exact: true }).click()
  await page.locator('[data-hotkey="F6"]').waitFor()
  await page.screenshot({ path: path.join(root, '.test-artifacts/kde-shortcuts.png') })
  await pause(1600)
  press('F6')
  await waitFor(async () => (await invoke('clips:list')).length === 3, 'The edited key does not save')
  console.log('PASS a key changed in KDE changes and works in Clipper')

  await page.locator('[data-hotkey="F6"] button').first().click()
  await page.keyboard.press('Control+F11')
  await waitFor(() => systemKeys('default-30').includes(String(toQt('CommandOrControl+F11'))), 'The Clipper edit did not reach KDE')
  console.log('PASS a key changed in Clipper changes in KDE')

  await page.locator('aside').getByText('Captura', { exact: true }).click()
  await cards.nth(1).getByRole('button', { name: /^Quitar/ }).click()
  await waitFor(async () => (await invoke('settings:get')).sessions.length === 1, 'The source came back')
  await waitFor(() => !systemKeys(second.id).includes(String(toQt(second.accelerator))), 'The removed source kept its KDE shortcut')
  if (process.env.CLIPPER_PORTAL_DENY) {
    await fs.writeFile(process.env.CLIPPER_PORTAL_DENY, '')
    await page.getByRole('button', { name: 'Agregar fuente', exact: true }).click()
    await pause(2500)
    await fs.rm(process.env.CLIPPER_PORTAL_DENY)
    assert.equal((await invoke('settings:get')).sessions.length, 1)
    console.log('PASS cancelling the dialog leaves no source behind')
  }
  // CLIPPER_PORTAL_LOG gets a P for each dialog and an r for each restored permission.
  if (process.env.CLIPPER_PORTAL_LOG) {
    const quit = async () => {
      spawnSync(executable, [...args, '--quit'], { env: { ...process.env, CLIPPER_TEST_DATA: profile }, timeout: 15000 })
      await waitFor(() => child.exitCode !== null, 'Did not quit')
    }
    const dialogs = async () => (await fs.readFile(process.env.CLIPPER_PORTAL_LOG, 'utf8')).split('P').length - 1
    const saved = async () => JSON.parse(await fs.readFile(path.join(profile, 'portal-permissions.json'), 'utf8'))
    await page.getByRole('button', { name: 'Agregar fuente', exact: true }).click()
    await waitFor(async () => await cards.locator('video').count() === 2, 'The source did not start')
    for (let i = 1; i <= 2; i++) {
      await pause(1500)
      const before = await dialogs()
      assert.equal(Object.keys(await saved()).length, 2, 'One permission per source')
      await quit()
      await start()
      await page.locator('aside').getByText('Captura', { exact: true }).click()
      await waitFor(async () => await cards.locator('video').count() === 2, `Sources did not come back after restart ${i}`)
      assert.equal(await dialogs(), before, 'The desktop asked again')
    }
    console.log('PASS both sources come back after two restarts without a dialog')
    const before = await dialogs()
    await cards.first().getByRole('button', { name: 'Cambiar', exact: true }).click()
    await waitFor(async () => await dialogs() === before + 1, 'Change must open the dialog')
    await waitFor(async () => await cards.locator('video').count() === 2, 'The changed source did not start')
    await cards.nth(1).getByRole('button', { name: /^Quitar/ }).click()
    await waitFor(async () => Object.keys(await saved()).length === 1, 'The removed source kept its permission')
    console.log('PASS change asks again and removal forgets the permission')
  }
  spawnSync(executable, [...args, '--quit'], { env: { ...process.env, CLIPPER_TEST_DATA: profile }, timeout: 15000 })
  await waitFor(() => child.exitCode !== null, 'Did not quit')
  console.log('PASS removal and exit')
}
main().catch(async error => {
  console.error(error)
  console.error((await fs.readFile(path.join(profile, 'clipper.log'), 'utf8').catch(() => '')).slice(-3000))
  if (page) await page.screenshot({ path: path.join(root, '.test-artifacts/kde-failure.png') }).catch(() => {})
  process.exitCode = 1
}).finally(async () => {
  if (child && child.exitCode === null) { child.kill(); await pause(3000) }
  await fs.rm(profile, { recursive: true, force: true, maxRetries: 3 }).catch(() => {})
  process.exit()
})
