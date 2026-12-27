// Application audio on PulseAudio and PipeWire. Emits the same messages as
// AudioWorker.exe, but reads each playback stream through its own monitor.
const { spawn, execFile } = require('node:child_process')
const { EventEmitter } = require('node:events')
const fs = require('node:fs')
const linux = require('../linux')

const FRAME = 4, RATE = 48000, LATENCY_MS = 30, MAX_STREAMS = 24
// A stream that starts while its capture is still opening loses these few
// milliseconds at most; longer than this is reported as an incomplete track.
const GAP_MS = 400
const DRIFT_MS = 80

const supported = () => Boolean(linux.findProgram('pactl') && linux.findProgram('parec'))

/** Whether `pid` is this process or one of its children (Clipper's own player). */
function isOwn(pid, own = process.pid, parentOf = readParent) {
  for (let i = 0; i < 32 && pid > 1; i++) {
    if (pid === own) return true
    pid = parentOf(pid)
  }
  return false
}
function readParent(pid) {
  try { return Number(/^PPid:\s*(\d+)/m.exec(fs.readFileSync(`/proc/${pid}/status`, 'utf8'))[1]) } catch { return 0 }
}

function describe(input) {
  const p = input.properties || {}
  const exe = String(p['application.process.binary'] || p['application.name'] || p['node.name'] || '')
  // Proton games all play through the same Wine binary; their name tells them apart.
  const wine = /^wine(64)?(-preloader)?$/i.test(exe)
  const name = String(p['application.name'] || p['media.name'] || exe || 'Aplicación')
  return { name, exe: wine ? name : exe || name, pid: Number(p['application.process.id']) || 0 }
}

/** Gives every packet a time on the wall clock without accumulating jitter. */
class StreamClock {
  constructor() { this.next = null }
  stamp(bytes, now) {
    const duration = bytes / FRAME / RATE * 1000
    const measured = now - duration - LATENCY_MS
    // Paused streams deliver nothing, so silence shows up as a jump forward.
    if (this.next === null || Math.abs(measured - this.next) > DRIFT_MS) this.next = measured
    const start = this.next
    this.next += duration
    return start
  }
}

function peakOf(pcm) {
  let peak = 0
  for (let i = 0; i + 1 < pcm.length; i += 2) peak = Math.max(peak, Math.abs(pcm.readInt16LE(i)))
  return peak
}

class LinuxAudioWorker extends EventEmitter {
  constructor(onMessage) {
    super()
    this.onMessage = onMessage
    this.streams = new Map()
    this.ignored = new Set()
    this.stopped = false
    this.scanning = false
    this.rescan = false
    this.env = { ...linux.hostEnv(), LC_ALL: 'C.UTF-8' }
    this.subscription = spawn(linux.findProgram('pactl'), ['subscribe'], { env: this.env, stdio: ['ignore', 'pipe', 'ignore'] })
    this.subscription.stdout.on('data', data => { if (/sink-input/.test(String(data))) this.scan() })
    this.subscription.on('error', error => this.fail(error.message))
    this.subscription.on('exit', code => this.fail(`el servidor de audio cerró la conexión (${code})`))
    this.scan(true)
  }

  fail(message) {
    if (this.stopped) return
    this.kill()
    this.emit('error', Error(message))
  }

  scan(first = false) {
    if (this.stopped) return
    if (this.scanning) { this.rescan = true; return }
    this.scanning = true
    const seen = Date.now()
    execFile(linux.findProgram('pactl'), ['--format=json', 'list', 'sink-inputs'], { env: this.env, timeout: 5000, maxBuffer: 8 * 1024 * 1024 }, (error, stdout) => {
      this.scanning = false
      if (this.stopped) return
      let inputs
      try { if (error) throw error; inputs = JSON.parse(stdout || '[]') }
      catch (e) { this.fail(`No se pudieron listar las aplicaciones: ${e.message}`); return }
      if (first) this.onMessage({ type: 'ready' }, Buffer.alloc(0))
      const alive = new Set(inputs.map(input => input.index))
      for (const index of this.ignored) if (!alive.has(index)) this.ignored.delete(index)
      for (const [index, stream] of this.streams) if (!alive.has(index)) { stream.child.kill(); this.streams.delete(index) }
      for (const input of inputs) {
        if (!this.streams.has(input.index) && !this.ignored.has(input.index)) this.capture(input, seen, first)
      }
      if (this.rescan) { this.rescan = false; this.scan() }
    })
  }

  capture(input, seen, first) {
    const { name, exe, pid } = describe(input)
    if (pid && isOwn(pid)) { this.ignored.add(input.index); return }
    if (this.streams.size >= MAX_STREAMS) {
      this.ignored.add(input.index)
      this.onMessage({ type: 'error', name, error: 'Demasiadas aplicaciones con audio' }, Buffer.alloc(0))
      return
    }
    const id = `${pid}-${input.index}`
    const child = spawn(linux.findProgram('parec'), [`--monitor-stream=${input.index}`, '--raw', '--format=s16le',
      `--rate=${RATE}`, '--channels=2', `--latency-msec=${LATENCY_MS}`, '--client-name=Clipper', '--stream-name=Clipper'],
    { env: this.env, stdio: ['ignore', 'pipe', 'pipe'] })
    const stream = { child }
    this.streams.set(input.index, stream)
    const clock = new StreamClock()
    let rest = Buffer.alloc(0), started = false, stderr = ''
    child.stdout.on('data', data => {
      if (this.stopped) return
      const now = Date.now()
      if (!started) {
        started = true
        if (first || now - seen > GAP_MS) this.onMessage({ type: 'coverage-gap', name, start: seen, end: now }, Buffer.alloc(0))
      }
      const all = rest.length ? Buffer.concat([rest, data]) : data
      const usable = all.length - all.length % FRAME
      rest = Buffer.from(all.subarray(usable))
      if (!usable) return
      const pcm = Buffer.from(all.subarray(0, usable))
      const startWall = clock.stamp(usable, now), peak = peakOf(pcm)
      if (peak > 3) this.onMessage({ type: 'pcm', id, name, exe, startWall, peak: peak / 32768 }, pcm)
    })
    child.stderr.on('data', data => { stderr = (stderr + data).slice(-500) })
    const ended = reason => {
      if (this.stopped || this.streams.get(input.index) !== stream) return
      this.streams.delete(input.index)
      // The application may simply have closed; only a stream that is still
      // playing without its capture leaves a hole in the clip.
      this.ignored.add(input.index)
      execFile(linux.findProgram('pactl'), ['list', 'short', 'sink-inputs'], { env: this.env, timeout: 5000 }, (error, stdout) => {
        if (!this.stopped && !error && new RegExp(`^${input.index}\\t`, 'm').test(stdout)) {
          this.onMessage({ type: 'error', name, error: reason }, Buffer.alloc(0))
        }
      })
    }
    child.on('error', error => ended(error.message))
    child.on('exit', code => ended(stderr.trim() || `parec terminó (${code})`))
  }

  kill() {
    this.stopped = true
    this.subscription.kill()
    for (const { child } of this.streams.values()) child.kill()
    this.streams.clear()
  }
}

module.exports = { LinuxAudioWorker, StreamClock, supported, describe, isOwn }
