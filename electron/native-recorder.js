const { desktopCapturer } = require('electron')
const { spawn, execFile } = require('node:child_process')
const path = require('node:path')
const fs = require('node:fs/promises')
const { readdirSync } = require('node:fs')
const os = require('node:os')
const log = require('./log')
const ffmpeg = require('./ffmpeg')
const linux = require('./linux')

/**
 * Screen recording outside Chromium.
 *
 * Chromium's screen capture tops out around 30–40 fps on a lot of machines:
 * when DXGI Desktop Duplication cannot open an output (virtual displays such as
 * Parsec's, HDR, some multi-GPU setups) it falls back to GDI, and either way it
 * throttles itself to half a CPU core. ffmpeg's ddagrab reads the same desktop
 * on the GPU and hands frames straight to the hardware encoder — measured a
 * flat 60 fps (worst gap 17 ms) on a display where Chromium managed 31.
 *
 * Each armed screen runs one ffmpeg that never stops: it writes a ring of short
 * MPEG-TS segments to a temp folder. A clip is the last few segments joined
 * byte for byte — one continuous encoder stream, so there are no seams and no
 * frames lost to restarting an encoder on every keypress.
 *
 * On Linux the same ring reads an X11 screen with x11grab. Wayland does not let
 * programs read the screen directly, so there the desktop portal is used through
 * Chromium instead.
 */

const SEGMENT_SEC = 2
// Keyframes on a fixed half-second grid, so a clip can open on an exact
// keyframe without re-encoding and the audio can be cut to the same instant.
const KEYFRAME_SEC = 0.5
const INTERRUPTIONS_WINDOW_MS = 45000
const INTERRUPTIONS_BEFORE_FALLBACK = 3

const RING_ROOT = path.join(process.env.CLIPPER_TEST_DATA || (linux.isLinux ? linux.cacheDir() : os.tmpdir()), 'clipper-ring')
async function removeRingDir(dir) {
  const absolute = path.resolve(dir)
  if (!absolute.startsWith(path.resolve(RING_ROOT) + path.sep)) throw new Error('directorio de captura inválido')
  await fs.rm(absolute, { recursive: true, force: true })
}

function runCapture(args, timeout = 15000, binary = ffmpeg.binary()) {
  return new Promise((resolve) => {
    execFile(
      binary,
      ['-hide_banner', ...args],
      { env: binary === ffmpeg.binary() ? linux.mediaEnv() : linux.hostEnv(), windowsHide: true, timeout, maxBuffer: 8 * 1024 * 1024, encoding: 'buffer' },
      (err, stdout, stderr) => resolve({ ok: !err, stdout, stderr: String(stderr || '') }),
    )
  })
}

// --- outputs -------------------------------------------------------------------

let outputsCache = null
let resolveDisplay = null
function setDisplayResolver(fn) { resolveDisplay = fn }

/** DXGI outputs ddagrab can open, in its own index order, with their sizes. */
async function listOutputs() {
  if (outputsCache) return outputsCache
  const found = require('./clipper_core.node').monitors()
    .filter(m => Number.isInteger(m.outputIdx))
    .map(m => ({ idx: m.outputIdx, width: m.width, height: m.height, devicePath: m.devicePath, x: m.x, y: m.y }))
  // Keep probing as a fallback for drivers that do not expose an HMONITOR.
  if (!found.length && !linux.isLinux) for (let idx = 0; idx < 8; idx++) {
    const r = await runCapture(
      ['-loglevel', 'verbose', '-f', 'lavfi', '-i', `ddagrab=output_idx=${idx}:framerate=1`, '-frames:v', '1', '-f', 'null', '-'],
      10000,
    )
    const m = /Opened dxgi output (\d+) with dimensions (\d+)x(\d+)/.exec(r.stderr)
    if (!m) break
    found.push({ idx, width: Number(m[2]), height: Number(m[3]) })
  }
  if (found.length) outputsCache = found
  log.write('nativo', `salidas ${linux.isLinux ? 'X11' : 'DXGI'}: ${found.map((o) => `#${o.idx} ${o.width}x${o.height}`).join(', ') || 'ninguna'}`)
  return found
}

function invalidateOutputs() {
  outputsCache = null
  mapCache.clear()
}

/** ffmpeg input that reads one output at a fixed rate. */
async function screenInput(idx, fps) {
  if (!linux.isLinux) return ['-f', 'lavfi', '-i', `ddagrab=output_idx=${idx}:framerate=${fps}:draw_mouse=1`]
  const output = (await listOutputs()).find(o => o.idx === idx)
  if (!output) throw new Error('la pantalla ya no está conectada')
  // H.264 needs even dimensions.
  const size = `${output.width & ~1}x${output.height & ~1}`
  return ['-thread_queue_size', '64', '-f', 'x11grab', '-framerate', String(fps), '-draw_mouse', '1', '-video_size', size,
    '-grab_x', String(output.x), '-grab_y', String(output.y), '-i', process.env.DISPLAY || ':0']
}

/** Tiny grayscale fingerprint of what an output is showing right now. */
async function outputFingerprint(idx) {
  const r = await runCapture([
    '-loglevel', 'error', ...(await screenInput(idx, 5)),
    '-frames:v', '1', '-vf', (linux.isLinux ? '' : 'hwdownload,format=bgra,') + 'scale=32:18,format=gray', '-f', 'rawvideo', '-',
  ])
  return r.ok ? r.stdout : null
}

function thumbFingerprint(img) {
  const small = img.resize({ width: 32, height: 18, quality: 'good' }).toBitmap() // BGRA
  const out = Buffer.alloc(32 * 18)
  for (let i = 0; i < out.length; i++) {
    const b = small[i * 4], g = small[i * 4 + 1], r = small[i * 4 + 2]
    out[i] = Math.round(0.299 * r + 0.587 * g + 0.114 * b)
  }
  return out
}

const mapCache = new Map()
function selectFingerprint(scores) {
  const sorted = [...scores].sort((a, b) => a.difference - b.difference)
  if (!sorted.length || sorted[0].difference > 45) return null
  if (sorted[1] && sorted[1].difference - sorted[0].difference < 2) return null
  return sorted[0].idx
}

/**
 * Finds the ddagrab output that shows a given Electron display. Size decides it
 * almost always; two identical monitors are told apart by comparing what each
 * one is showing against Electron's own thumbnail of the display.
 */
async function outputForDisplay(displayId, width, height, devicePath) {
  const key = `${devicePath}|${displayId}|${width}x${height}`
  if (mapCache.has(key)) return mapCache.get(key)

  const outputs = await listOutputs()
  if (devicePath && outputs.some(o => o.devicePath)) {
    const matches = outputs.filter(o => o.devicePath?.toLowerCase() === devicePath.toLowerCase())
    return matches.length === 1 ? matches[0].idx : null
  }
  const same = outputs.filter((o) => o.width === width && o.height === height)
  let picked = null
  if (same.length === 1) picked = same[0].idx
  else if (same.length > 1) {
    const sources = await desktopCapturer.getSources({ types: ['screen'], thumbnailSize: { width: 320, height: 180 } })
    const src = sources.find((s) => String(s.display_id) === String(displayId))
    if (src && !src.thumbnail.isEmpty()) {
      const want = thumbFingerprint(src.thumbnail)
      const scores = []
      for (const o of same) {
        const fp = await outputFingerprint(o.idx)
        if (!fp) continue
        let diff = 0
        for (let i = 0; i < want.length; i++) diff += Math.abs(want[i] - fp[i])
        scores.push({ idx: o.idx, difference: diff / want.length })
      }
      picked = selectFingerprint(scores)
    }
    // Ambiguous pictures (or no thumbnail) must use Chromium instead of
    // silently taking the first output.
    if (picked === null) return null
  }
  if (picked !== null) mapCache.set(key, picked)
  return picked
}

// --- encoder -------------------------------------------------------------------

/** Ordered by preference; each entry knows its own flags. */
const ENCODERS = [
  {
    name: 'h264_nvenc',
    label: 'H.264 · NVIDIA',
    args: (b, g) => ['-c:v', 'h264_nvenc', '-preset', 'p4', '-tune', 'hq', '-profile:v', 'high', '-rc', 'cbr',
      '-b:v', b, '-maxrate', b, '-bufsize', b, '-g', g, '-bf', '0', '-no-scenecut', '1'],
  },
  {
    name: 'h264_amf',
    label: 'H.264 · AMD',
    args: (b, g) => ['-c:v', 'h264_amf', '-quality', 'balanced', '-profile:v', 'high', '-rc', 'cbr',
      '-b:v', b, '-maxrate', b, '-bufsize', b, '-g', g, '-bf', '0'],
  },
  {
    name: 'h264_qsv',
    label: 'H.264 · Intel',
    filter: 'hwmap=derive_device=qsv,format=qsv',
    args: (b, g) => ['-c:v', 'h264_qsv', '-preset', 'faster', '-profile:v', 'high', '-b:v', b, '-maxrate', b, '-g', g, '-bf', '0'],
  },
  {
    name: 'libx264',
    label: 'H.264 · CPU',
    filter: 'hwdownload,format=bgra',
    args: (b, g) => ['-c:v', 'libx264', '-preset', 'veryfast', '-tune', 'zerolatency', '-pix_fmt', 'yuv420p',
      '-b:v', b, '-maxrate', b, '-bufsize', b, '-g', g, '-bf', '0'],
  },
]

/**
 * The bundled Linux ffmpeg is a static build without GPU drivers. When the
 * distribution's own ffmpeg can use the GPU it takes over the recording;
 * everything else keeps using the bundled one.
 */
function linuxEncoders() {
  const system = linux.findProgram('ffmpeg')
  const list = []
  if (system) {
    list.push({ ...ENCODERS[0], binary: system })
    let nodes = []
    try { nodes = readdirSync('/dev/dri').filter(name => name.startsWith('renderD')).sort() } catch {}
    for (const node of nodes) list.push({
      name: 'h264_vaapi', label: 'H.264 · VAAPI', binary: system,
      input: ['-vaapi_device', `/dev/dri/${node}`], filter: 'format=nv12,hwupload',
      args: (b, g) => ['-c:v', 'h264_vaapi', '-profile:v', 'high', '-b:v', b, '-maxrate', b, '-g', g, '-bf', '0'],
    })
  }
  const cpu = ENCODERS.find(enc => enc.name === 'libx264')
  list.push({ ...cpu, filter: undefined })
  return list
}

let encoderCache = null

/** First encoder that actually takes frames from ddagrab on this machine. */
async function pickEncoder() {
  if (encoderCache) return encoderCache
  const first = linux.isLinux ? (await listOutputs())[0]?.idx ?? 0 : 0
  for (const enc of linux.isLinux ? linuxEncoders() : ENCODERS) {
    const r = await runCapture([
      '-loglevel', 'error', ...(enc.input || []), ...(await screenInput(first, 30)),
      ...(enc.filter ? ['-vf', enc.filter] : []),
      '-frames:v', '5', ...enc.args('4M', '30'), '-f', 'null', '-',
    ], 15000, enc.binary)
    if (r.ok) {
      encoderCache = enc
      log.write('nativo', `encoder: ${enc.name}`)
      return enc
    }
  }
  encoderCache = false
  log.write('nativo', 'ningún encoder funcionó con la captura nativa; queda la captura de Chromium')
  return false
}

// --- rings ---------------------------------------------------------------------

/** @type {Map<string, Ring>} */
const rings = new Map()

class Ring {
  constructor(sessionId, opts) {
    this.sessionId = sessionId
    this.opts = opts
    this.gen = 0
    this.proc = null
    this.dir = null
    this.offset = null // wall ms at stream time 0
    this.lastOutTime = 0 // seconds of stream written
    this.stopping = false
    this.restarts = 0
    this.restartTimer = null
    this.startPromise = null
    this.lastFrameAt = 0
    this.lastError = null
    this.source = null
    this.previous = null
    this.readers = new Map()
    this.interruptions = []
    this.watchdog = setInterval(() => {
      this.expirePrevious()
      if (!this.stopping && !this.startPromise && this.proc && Date.now() - this.lastFrameAt > 5000) {
        this.recover('sin frames recientes', true)
      }
    }, 2000)
    this.watchdog.unref?.()
  }

  get wrap() {
    return Math.ceil((this.opts.maxSeconds + 6) / SEGMENT_SEC) + 2
  }

  start() {
    if (this.startPromise) return this.startPromise
    this.startPromise = this.launch().finally(() => { this.startPromise = null })
    return this.startPromise
  }

  scheduleRestart(delay) {
    if (this.stopping || this.restartTimer) return
    const wait = delay ?? Math.min(10000, 500 * ++this.restarts)
    this.restartTimer = setTimeout(() => {
      this.restartTimer = null
      if (this.stopping) return
      void this.start().catch(err => {
        invalidateOutputs()
        this.lastError = err.message
        log.write('nativo', `${this.sessionId}: recuperando (${err.message})`)
        this.scheduleRestart()
      })
    }, wait)
    this.restartTimer.unref?.()
  }

  async discard(dir) {
    if (!dir || dir === this.dir || dir === this.previous?.dir || this.readers.has(dir)) return
    await removeRingDir(dir).catch(() => {})
  }

  retainedSeconds(buffer, time) {
    if (!buffer || time <= buffer.offset) return 0
    const end = Math.min((time - buffer.offset) / 1000, buffer.lastOutTime)
    const start = Math.max(0, buffer.lastOutTime - this.opts.maxSeconds, (time - buffer.offset) / 1000 - this.opts.maxSeconds)
    return Math.max(0, end - start)
  }

  expirePrevious() {
    if (!this.previous || this.retainedSeconds(this.previous, Date.now()) > 0) return
    const { dir } = this.previous
    this.previous = null
    void this.discard(dir)
  }

  noteInterruption(now) {
    this.interruptions = this.interruptions.filter(time => now - time < INTERRUPTIONS_WINDOW_MS)
    this.interruptions.push(now)
  }

  seal(interrupted = false) {
    const now = Date.now()
    if (this.dir && this.offset !== null && this.lastOutTime >= KEYFRAME_SEC) {
      const previous = this.previous
      const buffer = { dir: this.dir, offset: this.offset, lastOutTime: this.lastOutTime }
      if (this.retainedSeconds(buffer, now) >= this.retainedSeconds(previous, now)) {
        this.previous = buffer
        void this.discard(previous?.dir)
      }
      if (interrupted) this.noteInterruption(now)
    }
    this.offset = null
    this.lastOutTime = 0
    this.lastFrameAt = 0
  }

  recover(reason = 'cambio de pantalla', interrupted = false) {
    if (this.stopping || this.startPromise) return
    invalidateOutputs()
    this.lastError = reason
    const proc = this.proc
    this.proc = null
    this.seal(interrupted)
    try { proc?.kill() } catch {}
    if (this.restartTimer) clearTimeout(this.restartTimer)
    this.restartTimer = null
    this.scheduleRestart(0)
  }

  status() {
    const now = Date.now()
    const healthy = Boolean(this.proc && this.offset !== null && this.lastOutTime > 0 && now - this.lastFrameAt <= 5000)
    const bufferedSeconds = healthy ? Math.min(this.opts.maxSeconds, this.lastOutTime) : 0
    return { sessionId: this.sessionId, status: healthy ? 'recording' : 'recovering', bufferedSeconds,
      bufferedBytes: bufferedSeconds * this.opts.bitrateMbps * 1000000 / 8,
      retainedSeconds: this.retainedSeconds(this.previous, now),
      unstable: this.interruptions.filter(time => now - time < INTERRUPTIONS_WINDOW_MS).length >= INTERRUPTIONS_BEFORE_FALLBACK,
      error: healthy ? null : this.lastError, generation: this.gen, source: this.source }
  }

  async launch() {
    if (this.stopping) throw new Error('captura detenida')
    this.gen++
    this.offset = null
    this.lastOutTime = 0
    this.lastFrameAt = 0
    const previousDir = this.dir
    this.dir = path.join(RING_ROOT, `${this.sessionId}-${process.pid}-${this.gen}`)
    await removeRingDir(this.dir)
    await fs.mkdir(this.dir, { recursive: true })
    if (previousDir !== this.dir) await this.discard(previousDir)
    if (resolveDisplay) {
      this.source = await resolveDisplay(this.opts.sourceRef || { type: 'screen', displayId: this.opts.displayId, width: this.opts.width, height: this.opts.height })
      if (!this.source) throw new Error('la pantalla configurada no está disponible')
      const { displayId, width, height } = this.source
      this.opts.outputIdx = await outputForDisplay(displayId, width, height, this.source.devicePath)
      if (this.opts.outputIdx === null) throw new Error('no se pudo identificar la salida de la pantalla')
    }
    if (this.stopping) throw new Error('captura detenida')
    const { outputIdx, fps, bitrateMbps, encoder } = this.opts
    const b = `${bitrateMbps}M`
    const g = String(Math.round(fps * KEYFRAME_SEC))
    const args = [
      '-hide_banner', '-loglevel', 'error', '-nostats', '-progress', 'pipe:1', '-stats_period', '0.25',
      ...(encoder.input || []), ...(await screenInput(outputIdx, fps)),
      // x11grab skips ticks under load; the fps filter keeps the keyframe grid exact.
      ...(encoder.filter || linux.isLinux ? ['-vf', [linux.isLinux && `fps=${fps}`, encoder.filter].filter(Boolean).join(',')] : []),
      ...encoder.args(b, g),
      '-force_key_frames', `expr:gte(t,n_forced*${KEYFRAME_SEC})`,
      '-flush_packets', '1',
      '-f', 'segment', '-segment_time', String(SEGMENT_SEC), '-segment_format', 'mpegts',
      // Without this a quiet picture stays in ffmpeg's buffer and misses the clip.
      ...(linux.isLinux ? ['-segment_format_options', 'flush_packets=1'] : []),
      '-segment_wrap', String(this.wrap), '-segment_list', path.join(this.dir, 'list.csv'),
      '-segment_list_type', 'csv', '-segment_list_size', String(this.wrap), '-reset_timestamps', '0',
      path.join(this.dir, 'seg%03d.ts'),
    ]

    const proc = spawn(encoder.binary || ffmpeg.binary(), args, { env: encoder.binary ? linux.hostEnv() : linux.mediaEnv(), windowsHide: true, stdio: ['pipe', 'pipe', 'pipe'] })
    this.proc = proc
    let err = ''
    let buf = ''
    proc.stdout.on('data', (d) => {
      if (this.proc !== proc || this.stopping) return
      buf += d
      let nl
      while ((nl = buf.indexOf('\n')) >= 0) {
        const line = buf.slice(0, nl).trim()
        buf = buf.slice(nl + 1)
        const m = /^out_time_us=(\d+)/.exec(line)
        if (!m) continue
        const t = Number(m[1]) / 1e6
        if (t <= 0 || t <= this.lastOutTime) continue
        this.lastOutTime = t
        this.lastFrameAt = Date.now()
        // Smallest wall-minus-stream seen is the closest to the true offset: any
        // delay in reporting only ever makes the estimate later, never earlier.
        const est = Date.now() - t * 1000
        if (this.offset === null || est < this.offset) this.offset = est
      }
    })
    proc.stderr.on('data', (d) => {
      err = (err + d).slice(-2000)
    })
    const onExit = code => {
      if (this.proc !== proc) return
      this.proc = null
      if (this.stopping) return
      this.seal(true)
      this.lastError = err.trim().split('\n').pop() || `ffmpeg terminó (${code})`
      log.write('nativo', `${this.sessionId}: ${this.lastError}`)
      invalidateOutputs()
      this.scheduleRestart()
    }
    proc.on('exit', onExit)
    proc.on('error', error => { err = error.message; onExit(-1) })

    // Wait for the first frames so arming reports failure instead of a dead buffer.
    const deadline = Date.now() + 8000
    while (this.offset === null && this.proc === proc && Date.now() < deadline) {
      await new Promise((r) => setTimeout(r, 100))
    }
    if (this.offset === null) {
      const why = err.trim().split('\n').pop() || 'sin frames'
      // A failed attempt must not cancel the recording's lifetime. Later
      // retries can succeed after Windows unlocks / the driver wakes up.
      if (this.proc === proc) this.proc = null
      try { proc.kill() } catch {}
      throw new Error(`ffmpeg no arrancó: ${why}`)
    }
    this.restarts = 0
    this.lastError = null
    log.write('nativo', `${this.sessionId}: grabando salida #${outputIdx} a ${fps} fps con ${encoder.name}`)
  }

  async stop() {
    this.stopping = true
    clearInterval(this.watchdog)
    if (this.restartTimer) clearTimeout(this.restartTimer)
    this.restartTimer = null
    const proc = this.proc
    this.proc = null
    if (proc) {
      try { proc.stdin.write('q\n') } catch {}
      await new Promise((r) => {
        const t = setTimeout(() => { try { proc.kill() } catch {}; r() }, 2000)
        proc.once('exit', () => { clearTimeout(t); r() })
      })
    }
    // A launch still probing the display observes stopping before spawning.
    await this.startPromise?.catch(() => {})
    const dirs = new Set([this.dir, this.previous?.dir])
    this.dir = null
    this.previous = null
    await Promise.all([...dirs].map(dir => this.discard(dir)))
  }

  /**
   * Copies the slice covering [endWall - durationSec, endWall] into `outTs`.
   * Returns where the clip opens inside that file and on the wall clock.
   */
  async cut(endWall, durationSec, outTs) {
    if (this.status().status === 'recording' && endWall > this.offset) {
      const generation = this.gen
      // Wait for progress from this generation to cover the key press.
      const deadline = Date.now() + 800
      while (generation === this.gen && this.proc && this.offset !== null &&
        this.offset + this.lastOutTime * 1000 < endWall && Date.now() < deadline) {
        await new Promise(resolve => setTimeout(resolve, 40))
      }
      if (generation === this.gen && this.status().status === 'recording') {
        return this.cutBuffer(this, endWall, durationSec, outTs)
      }
    }

    // A DXGI restart creates a new stream. Save the real footage from the
    // previous stream while it is still recent, without joining resets or gaps.
    if (!this.stopping && this.retainedSeconds(this.previous, endWall) > 0) {
      return this.cutBuffer(this.previous, endWall, durationSec, outTs, true)
    }
    if (this.status().status !== 'recording') this.recover('buffer no disponible')
    throw new Error('CAPTURE_RECOVERING: todavía no hay video disponible para el momento de la pulsación')
  }

  async cutBuffer(buffer, endWall, durationSec, outTs, interrupted = false) {
    const { dir, offset, lastOutTime } = buffer
    const press = (endWall - offset) / 1000
    const end = Math.min(press, lastOutTime)
    const duration = Math.min(end, durationSec - (press - end))
    if (duration < .1) throw new Error('CAPTURE_RECOVERING: el video guardado en memoria es anterior a este clip')
    this.readers.set(dir, (this.readers.get(dir) || 0) + 1)
    try {
      const core = require('./clipper_core.node')
      const slice = await core.cutRing(dir, outTs, this.wrap, offset, end, duration)
      return interrupted ? { ...slice, interrupted: true } : slice
    } finally {
      const remaining = this.readers.get(dir) - 1
      if (remaining) this.readers.set(dir, remaining)
      else this.readers.delete(dir)
      await this.discard(dir)
    }
  }
}

// --- public --------------------------------------------------------------------

async function available() {
  if (process.platform !== 'win32' && !linux.isLinux) return false
  if (linux.isWayland) return false
  // Escape hatch for diagnosing: forces the Chromium capture path.
  if (process.env.CLIPPER_NO_NATIVE === '1') return false
  const outputs = await listOutputs().catch(() => [])
  if (!outputs.length) return false
  return Boolean(await pickEncoder())
}

async function start(sessionId, { displayId, width, height, fps, bitrateMbps, maxSeconds, sourceRef }) {
  await stop(sessionId)
  const encoder = await pickEncoder()
  if (!encoder) throw new Error('sin encoder')
  const outputIdx = await outputForDisplay(displayId, width, height, sourceRef?.devicePath)
  if (outputIdx === null) throw new Error(`no encontré la pantalla de ${width}x${height}`)
  const ring = new Ring(sessionId, { outputIdx, displayId, width, height, sourceRef, fps, bitrateMbps, maxSeconds, encoder })
  rings.set(sessionId, ring)
  try {
    await ring.start()
  } catch (err) {
    rings.delete(sessionId)
    await ring.stop()
    throw err
  }
  return { encoder: encoder.label, outputIdx }
}

async function stop(sessionId) {
  const ring = rings.get(sessionId)
  if (!ring) return
  rings.delete(sessionId)
  await ring.stop()
}

async function stopAll() {
  await Promise.all([...rings.keys()].map((id) => stop(id)))
}

function isRunning(sessionId) {
  return rings.get(sessionId)?.status().status === 'recording'
}

async function cut(sessionId, endWall, durationSec, outTs) {
  const ring = rings.get(sessionId)
  if (!ring) throw new Error('la sesión no está grabando')
  return ring.cut(endWall, durationSec, outTs)
}

/** Leftovers from a crash: rings are only ever valid for the process that wrote them. */
async function cleanStale() {
  const entries = await fs.readdir(RING_ROOT).catch(() => [])
  for (const e of entries) {
    if (!e.includes(`-${process.pid}-`)) await removeRingDir(path.join(RING_ROOT, e)).catch(() => {})
  }
}

function statuses() { return [...rings.values()].map(ring => ring.status()) }
function recoverAll(reason) { invalidateOutputs(); for (const ring of rings.values()) ring.recover(reason) }
function requestRecovery(ids) { for (const id of Array.isArray(ids) ? ids : [...rings.keys()]) rings.get(id)?.recover('recuperación solicitada') }
function killForTest(sessionId) { rings.get(sessionId)?.proc?.kill() }

module.exports = { Ring, selectFingerprint, requestRecovery, statuses, recoverAll, setDisplayResolver, killForTest, available, start, stop, stopAll, isRunning, cut, cleanStale, invalidateOutputs, pickEncoder }
