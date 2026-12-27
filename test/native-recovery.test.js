const { test } = require('node:test')
const assert = require('node:assert/strict')
const vm = require('node:vm')
const fs = require('node:fs')
const path = require('node:path')
const { execFileSync } = require('node:child_process')
const os = require('node:os')
function loadRecorder(core) {
  let now = 10000
  const timers = []
  const context = {
    module: { exports: {} }, Buffer, process, Date: { now: () => now },
    setTimeout: (fn, delay) => { const timer = { fn, delay, active: true, unref() {} }; timers.push(timer); return timer },
    clearTimeout: timer => { if (timer) timer.active = false },
    setInterval: () => ({ unref() {} }), clearInterval() {},
    require: name => name === './clipper_core.node' && core ? core : name === 'electron' ? { desktopCapturer: {} } : name === './log' ? { write() {} } : name === './ffmpeg' ? {} : name === './linux' ? require('../electron/linux') : require(name),
  }
  vm.runInNewContext(fs.readFileSync(path.join(__dirname, '../electron/native-recorder.js'), 'utf8'), context)
  return { ...context.module.exports, timers, advance(ms) { now += ms }, async next() { const timer = timers.find(t => t.active); assert.ok(timer); timer.active = false; timer.fn(); await new Promise(setImmediate) } }
}
const opts = { maxSeconds: 30, bitrateMbps: 12 }
test('identical or uncertain native-output pictures never select the first monitor', () => {
  const api = loadRecorder()
  assert.equal(api.selectFingerprint([{ idx: 0, difference: 0 }, { idx: 1, difference: 0 }]), null)
  assert.equal(api.selectFingerprint([{ idx: 0, difference: 80 }, { idx: 1, difference: 90 }]), null)
  assert.equal(api.selectFingerprint([{ idx: 0, difference: 20 }, { idx: 1, difference: 2 }]), 1)
})
test('recovery keeps retrying when multiple launches fail, including after 20 tries', async () => {
  const api = loadRecorder(), ring = new api.Ring('monitor', opts)
  let attempts = 0
  ring.start = async () => { if (++attempts <= 25) throw Error('desktop locked') }
  ring.scheduleRestart()
  for (let i = 0; i < 26; i++) await api.next()
  assert.equal(attempts, 26)
  assert.equal(ring.stopping, false)
  assert.ok(api.timers.every(t => t.delay <= 10000))
  await ring.stop()
})
test('stop cancels a pending retry and never respawns a recorder', async () => {
  const api = loadRecorder(), ring = new api.Ring('monitor', opts)
  ring.start = async () => { throw Error('must not run') }
  ring.scheduleRestart(); await ring.stop()
  assert.equal(api.timers.filter(t => t.active).length, 0)
})
test('health and buffer reflect frames, then become unavailable when progress stalls', () => {
  const api = loadRecorder(), ring = new api.Ring('monitor', opts)
  ring.proc = {}; ring.offset = 5000; ring.lastOutTime = 4; ring.lastFrameAt = 10000
  assert.equal(ring.status().status, 'recording'); assert.equal(ring.status().bufferedSeconds, 4)
  api.advance(6000)
  assert.equal(ring.status().status, 'recovering'); assert.equal(ring.status().bufferedSeconds, 0)
})
test('a hotkey without a healthy buffer reports recovery instead of saving imaginary footage', async () => {
  const api = loadRecorder(), ring = new api.Ring('monitor', opts)
  await assert.rejects(ring.cut(10000, 30, 'unused.ts'), /CAPTURE_RECOVERING/)
  assert.ok(api.timers.some(t => t.active))
  await ring.stop()
})
test('a key pressed before a new buffer began cannot reset that healthy buffer', async () => {
  const api = loadRecorder(), ring = new api.Ring('monitor', opts)
  ring.proc = {}; ring.offset = 9500; ring.lastOutTime = .5; ring.lastFrameAt = 10000
  await assert.rejects(ring.cut(9400, 30, 'unused.ts'), /CAPTURE_RECOVERING/)
  assert.equal(ring.status().status, 'recording')
  assert.equal(api.timers.filter(t => t.active).length, 0)
})
test('capture interruption retains only real frames and cuts on the original clock', async () => {
  const calls = []
  const api = loadRecorder({ cutRing(...args) {
    calls.push(args)
    return { dur: args[5], startWall: args[3] + (args[4] - args[5]) * 1000, vRel: 0 }
  } })
  const ring = new api.Ring('retained', opts)
  ring.dir = 'original'
  ring.discard = async () => {}
  ring.offset = 2000
  ring.lastOutTime = 8
  ring.recover('DXGI access lost', true)
  assert.equal(ring.status().bufferedSeconds, 0)
  api.advance(2000)
  assert.equal(ring.status().retainedSeconds, 8)
  const clip = await ring.cut(12000, 6, 'clip.ts')
  assert.equal(clip.interrupted, true)
  assert.equal(clip.startWall, 6000)
  assert.deepEqual(calls, [['original', 'clip.ts', ring.wrap, 2000, 8, 4]])
  api.advance(30000)
  ring.expirePrevious()
  assert.equal(ring.status().retainedSeconds, 0)
  await assert.rejects(ring.cut(42000, 30, 'unused.ts'), /CAPTURE_RECOVERING/)
  await ring.stop()
})

test('repeated DXGI failures trigger fallback despite frames arriving after each restart', async () => {
  const api = loadRecorder(), ring = new api.Ring('monitor', opts)
  ring.discard = async () => {}
  for (let i = 0; i < 3; i++) {
    ring.dir = 'buffer-' + i
    ring.offset = 9000 + i * 1000
    ring.lastOutTime = 1
    ring.recover('DXGI access lost', true)
    api.advance(1000)
    assert.equal(ring.status().unstable, i === 2)
  }
  api.advance(45000)
  assert.equal(ring.status().unstable, false)
  await ring.stop()
})
test('FFmpeg decodes a native clip saved while the monitor is reconnecting', { skip: !['win32', 'linux'].includes(process.platform) }, async t => {
  const ffmpeg = require('ffmpeg-static')
  const core = require('../electron/clipper_core.node')
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'clipper-recovery-test-'))
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }))
  const run = args => execFileSync(ffmpeg, ['-hide_banner', '-v', 'error', ...args], { env: require('../electron/linux').mediaEnv(), windowsHide: true })
  run([
    '-f', 'lavfi', '-i', 'testsrc2=size=320x180:rate=30:duration=8',
    '-c:v', 'libx264', '-threads', '2', '-preset', 'ultrafast', '-g', '15',
    '-force_key_frames', 'expr:gte(t,n_forced*0.5)',
    '-f', 'segment', '-segment_time', '2', '-segment_list_type', 'csv',
    '-segment_list', path.join(dir, 'list.csv'), path.join(dir, 'seg%03d.ts'),
  ])
  const api = loadRecorder(core), ring = new api.Ring('recording', opts)
  ring.discard = async () => {}
  ring.dir = dir
  ring.offset = 2000
  ring.lastOutTime = 8
  ring.recover('DXGI access lost', true)
  const ts = path.join(dir, 'clip.ts')
  const result = await ring.cut(11000, 5, ts)
  assert.equal(result.interrupted, true)
  assert.equal(result.startWall, 6000)
  assert.equal(result.dur, 4)
  const mp4 = path.join(dir, 'clip.mp4')
  run(['-fflags', '+genpts', '-ss', String(result.vRel), '-t', String(result.dur), '-i', ts,
    '-map', '0:v', '-c:v', 'copy', '-movflags', '+faststart', mp4])
  run(['-xerror', '-i', mp4, '-f', 'null', '-'])
  await ring.stop()
})
