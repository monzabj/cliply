// Opt-in Linux regression test. It needs a graphical session (Xvfb with a window
// manager is enough), PipeWire or PulseAudio, xdotool, xclip and paplay on X11.
// Under Wayland it saves through `--clip`, the path a desktop shortcut uses.
// Settings, buffers and clips are isolated in a temporary profile.
const { chromium } = require(process.env.CLIPPER_PLAYWRIGHT_MODULE || 'playwright')
const { spawn, execFileSync, spawnSync } = require('node:child_process')
const fs = require('node:fs/promises')
const path = require('node:path')
const os = require('node:os')
const assert = require('node:assert/strict')
const { sourceRef } = require('../electron/source-identity')
const { isWayland } = require('../electron/linux')
const ffmpeg = require('ffmpeg-static')
const root = path.resolve(__dirname, '..')
const executable = process.env.CLIPPER_ELECTRON_PATH || require('electron')
const appArgs = process.env.CLIPPER_ELECTRON_PATH ? [] : [root]
if (process.getuid() === 0) appArgs.push('--no-sandbox')
const pause = ms => new Promise(resolve => setTimeout(resolve, ms))
const children = []
let child, browser, page, profile, log = ''
const invoke = (channel, ...args) => page.evaluate(([c, a]) => window.clipper.invoke(c, ...a), [channel, args])
async function waitFor(check, message, timeout = 20000) {
  const deadline = Date.now() + timeout
  while (Date.now() < deadline) { const value = await check(); if (value) return value; await pause(150) }
  throw Error(message)
}
const env = () => ({ ...process.env, CLIPPER_TEST_DATA: profile })
const key = name => execFileSync('xdotool', ['key', name])
/** Loudness of one frequency, in dB. */
function tone(file, frequency) {
  const { stderr } = spawnSync(ffmpeg, ['-hide_banner', '-i', file, '-af', `bandpass=f=${frequency}:w=20,volumedetect`, '-vn', '-f', 'null', '-'], { encoding: 'utf8' })
  return Number(/max_volume: (-?[\d.]+) dB/.exec(stderr)?.[1] ?? -Infinity)
}
function probe(file) {
  const { stderr } = spawnSync(ffmpeg, ['-hide_banner', '-i', file, '-map', '0:v', '-f', 'null', '-'], { encoding: 'utf8' })
  const [, h, m, s] = /Duration: (\d+):(\d+):([\d.]+)/.exec(stderr)
  const size = /Video:.*?\b(\d{3,5}x\d{3,5})\b/.exec(stderr)[1]
  return { duration: h * 3600 + m * 60 + Number(s), size, frames: Number([...stderr.matchAll(/frame=\s*(\d+)/g)].pop()[1]) }
}
async function launch() {
  child = spawn(executable, [...appArgs, '--hidden', '--remote-debugging-port=0'], { env: env(), stdio: ['ignore', 'ignore', 'pipe'] })
  child.stderr.on('data', data => { log += data })
  const url = await waitFor(() => /DevTools listening on (ws:\/\/\S+)/.exec(log)?.[1], 'No Electron endpoint')
  browser = await chromium.connectOverCDP(url)
  page = await waitFor(() => browser.contexts()[0].pages().find(p => p.url().startsWith('app:')), 'Renderer unavailable')
  await page.locator('aside').getByText(/^escritorio$/i).waitFor()
}
async function play(frequency) {
  const file = path.join(profile, `${frequency}.wav`)
  execFileSync(ffmpeg, ['-v', 'error', '-f', 'lavfi', '-i', `sine=${frequency}:d=90`, '-af', 'volume=4', '-ac', '2', '-ar', '48000', file])
  children.push(spawn('paplay', [`--client-name=tono-${frequency}`, file], { stdio: 'ignore' }))
}

async function main() {
  profile = await fs.mkdtemp(path.join(os.tmpdir(), 'clipper-linux-test-'))
  const clipsDir = path.join(profile, 'clips')
  await fs.writeFile(path.join(profile, 'settings.json'), JSON.stringify({
    setupDone: true, clipsDir, captureMic: false, captureSystemAudio: true, captureAppAudio: true, fps: 60, videoBitrateMbps: 8,
    hotkeys: [], language: 'es', sessions: [{ id: 'test', name: 'Test', source: null, autoArm: false }],
  }))
  await fs.writeFile(path.join(profile, 'migrations.json'), '["mic-on-1.3"]')
  await fs.writeFile(path.join(profile, 'input-settings.json'), JSON.stringify({ enabled: true }))
  await play(440)
  await launch()

  const screens = (await invoke('sources:list')).filter(s => s.type === 'screen')
  assert.ok(screens.length, 'A screen must be available')
  if (!isWayland) assert.ok(screens.every(s => s.devicePath && s.width), 'Physical identity must be present')
  const chosen = screens.slice(0, 2)
  const settings = await invoke('settings:get')
  await invoke('settings:save', {
    ...settings,
    sessions: chosen.map((s, i) => ({ id: `test-${i}`, name: `Pantalla ${i + 1}`, source: sourceRef(s), autoArm: true })),
    hotkeys: [
      ...chosen.map((s, i) => ({ id: `key-${i}`, accelerator: i ? 'F9' : 'F8', action: 'clip', durationSec: 10, sessionId: `test-${i}`, pinned: true, target: sourceRef(s), isDefault: !i })),
      { id: 'shot', accelerator: 'F7', action: 'shot', durationSec: 0, sessionId: 'test-0' },
    ],
  })
  await page.reload()
  await page.locator('aside').getByText(/^escritorio$/i).waitFor()
  if (!isWayland) {
    const capture = await waitFor(async () => {
      const health = await invoke('native:status')
      return health.length === chosen.length && health.every(h => h.status === 'recording' && h.bufferedSeconds > 3) && health
    }, 'The native recorder did not start')
    assert.deepEqual(capture.map(h => h.source.devicePath).sort(), chosen.map(s => s.devicePath).sort())
    console.log('PASS native capture armed on', capture.length, 'X11 monitor(s)')
  } else {
    await waitFor(async () => /Grabando/.test(await page.locator('body').innerText()), 'The portal capture did not start')
    console.log('PASS portal capture armed')
  }
  await waitFor(async () => { const s = await invoke('audio-apps:status'); return s.recording && s.applications }, 'Application audio did not start')
  // The whole 10 s clip must postdate the application capture.
  await pause(11500)

  if (!isWayland) {
    execFileSync('xdotool', ['keydown', 'w']); await pause(300); execFileSync('xdotool', ['keyup', 'w', 'click', '1'])
    await pause(500)
    key('F8')
  } else spawnSync(executable, [...appArgs, '--clip'], { env: env(), timeout: 15000 })
  const [clip] = await waitFor(async () => { const list = await invoke('clips:list'); return list.length && list }, 'The clip was not saved')
  const file = path.join(clipsDir, clip.fileName), video = probe(file)
  if (!isWayland) assert.equal(video.size, `${chosen[0].width}x${chosen[0].height}`)
  assert.ok(video.duration > 4 && video.duration <= 11.5, `Unexpected duration ${video.duration}`)
  assert.ok(tone(file, 440) > -25, `System sound is missing (${tone(file, 440)} dB)`)
  console.log('PASS', isWayland ? '--clip' : 'global F8', 'saved', video.size, `${video.duration}s ${(video.frames / video.duration).toFixed(1)} fps with system sound`)
  if (!isWayland) assert.ok(video.frames / video.duration > 55, 'Capture must hold its frame rate')
  assert.equal(clip.audioWarning, null)
  assert.ok(clip.audioApps.length >= 1)
  assert.ok(tone(path.join(clipsDir, clip.audioApps[0].file), 440) > -25)
  console.log('PASS isolated application track:', clip.audioApps.map(a => a.name).join(', '))
  const track = JSON.parse(await fs.readFile(path.join(clipsDir, clip.inputsFile), 'utf8'))
  if (!isWayland) {
    assert.ok(track.frames.some(f => f.state.keys.includes(87)), 'The W key is missing from the input track')
    assert.ok(track.frames.some(f => f.state.mouse.buttons.includes(0)), 'The click is missing from the input track')
    assert.deepEqual(track.frames.at(-1).state.keys.filter(k => k === 87), [])
    console.log('PASS input track holds keyboard and mouse')
  }

  if (isWayland) spawnSync(executable, [...appArgs, '--shot'], { env: env(), timeout: 15000 })
  else key('F7')
  const [shot] = await waitFor(async () => { const list = await invoke('shots:list'); return list.length && list }, 'The screenshot was not saved')
  assert.equal(`${shot.width}x${shot.height}`, video.size)
  console.log('PASS screenshot', `${shot.width}x${shot.height}`)

  if (!isWayland) {
    if (chosen[1]) {
      key('F9')
      const second = await waitFor(async () => (await invoke('clips:list')).find(c => c.source.sessionName === 'Pantalla 2'), 'The second monitor was not saved')
      assert.equal(probe(path.join(clipsDir, second.fileName)).size, `${chosen[1].width}x${chosen[1].height}`)
      console.log('PASS F9 saves the second monitor')
    }
    assert.equal(await invoke('clips:copy-file', clip.id), true)
    const copied = execFileSync('xclip', ['-selection', 'clipboard', '-o', '-t', 'text/uri-list'], { encoding: 'utf8', timeout: 5000 })
    assert.match(copied, /^file:\/\/\/.*\.mp4/)
    console.log('PASS the clip is copied as a file')
    const before = (await invoke('native:status')).find(h => h.sessionId === 'test-0').generation
    await invoke('test:kill-native', 'test-0')
    await waitFor(async () => { const h = (await invoke('native:status')).find(h => h.sessionId === 'test-0'); return h.status === 'recording' && h.generation > before }, 'Capture did not recover')
    console.log('PASS capture recovers after ffmpeg dies')
  }

  spawnSync(executable, [...appArgs, '--quit'], { env: env(), timeout: 15000 })
  await waitFor(() => child.exitCode !== null, '--quit did not close Clipper')
  const ring = await fs.readdir(path.join(profile, 'clipper-ring')).catch(() => [])
  assert.deepEqual(ring, [], 'Temporary video was left behind')
  const survivors = () => spawnSync('pgrep', ['-f', `user-data-dir=${profile}`], { encoding: 'utf8' }).stdout.trim()
  await waitFor(() => !survivors(), 'Clipper left processes running', 5000)
  console.log('PASS --quit closes and cleans up')
}
main().catch(async error => {
  console.error(error)
  console.error(log.split('\n').filter(line => !/ERROR:|^$/.test(line)).slice(-15).join('\n'))
  console.error((await fs.readFile(path.join(profile, 'clipper.log'), 'utf8').catch(() => '')).slice(-3500))
  if (page) console.error((await page.locator('body').innerText().catch(() => '')).slice(0, 800))
  process.exitCode = 1
}).finally(async () => {
  for (const c of children) c.kill()
  if (child && child.exitCode === null) {
    spawnSync(executable, [...appArgs, '--quit'], { env: env(), timeout: 15000 })
    await waitFor(() => child.exitCode !== null, 'timeout', 8000).catch(() => child.kill('SIGKILL'))
  }
  if (profile) await fs.rm(profile, { recursive: true, force: true, maxRetries: 3 })
  if (browser) await browser.close().catch(() => {})
  process.exit()
})
