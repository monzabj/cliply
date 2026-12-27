// Clipper's shortcuts as part of KDE's own. They show up in System Settings >
// Shortcuts > Clipper, and a key changed on either side is kept on both.
const { spawn } = require('node:child_process')
const { createInterface } = require('node:readline')
const fs = require('node:fs')
const path = require('node:path')
const linux = require('./linux')
const log = require('./log')

const MODIFIERS = [['CommandOrControl', 0x04000000], ['Alt', 0x08000000], ['Shift', 0x02000000], ['Super', 0x10000000]]
const ALIASES = { ctrl: 0x04000000, control: 0x04000000, meta: 0x10000000 }
// Electron accelerator names and their Qt::Key codes.
const NAMED = {
  Esc: 0x01000000, Tab: 0x01000001, Backspace: 0x01000003, Return: 0x01000004, Enter: 0x01000005, Insert: 0x01000006,
  Delete: 0x01000007, Pause: 0x01000008, PrintScreen: 0x01000009, Home: 0x01000010, End: 0x01000011, Left: 0x01000012,
  Up: 0x01000013, Right: 0x01000014, Down: 0x01000015, PageUp: 0x01000016, PageDown: 0x01000017, Capslock: 0x01000024,
  Numlock: 0x01000025, Scrolllock: 0x01000026, Space: 0x20, Plus: 0x2b, VolumeDown: 0x01000070, VolumeMute: 0x01000071,
  VolumeUp: 0x01000072, MediaPlayPause: 0x01000080, MediaStop: 0x01000081, MediaPreviousTrack: 0x01000082, MediaNextTrack: 0x01000083,
}
const F1 = 0x01000030
const MODIFIER_MASK = 0x1e000000

/** Qt key of an accelerator, or 0 when it has none or cannot be expressed. */
function toQt(accelerator) {
  let key = 0, modifiers = 0
  for (const part of String(accelerator || '').split('+').filter(Boolean)) {
    const modifier = MODIFIERS.find(([name]) => name.toLowerCase() === part.toLowerCase())?.[1] ?? ALIASES[part.toLowerCase()]
    if (modifier) { modifiers |= modifier; continue }
    const f = /^F(\d{1,2})$/i.exec(part), raw = /^0x([0-9a-f]+)$/i.exec(part)
    const name = Object.keys(NAMED).find(item => item.toLowerCase() === part.toLowerCase())
    if (f) key = F1 + Number(f[1]) - 1
    else if (raw) key = parseInt(raw[1], 16)
    else if (name) key = NAMED[name]
    else if ([...part].length === 1) key = part.toUpperCase().codePointAt(0)
  }
  return key ? key | modifiers : 0
}
/** Accelerator text for a Qt key; unknown keys keep their code so they survive. */
function fromQt(code) {
  const key = code & ~MODIFIER_MASK
  if (!key) return ''
  const name = Object.keys(NAMED).find(item => NAMED[item] === key)
    ?? (key >= F1 && key < F1 + 35 ? `F${key - F1 + 1}` : key < 0x01000000 ? String.fromCodePoint(key) : `0x${key.toString(16)}`)
  return [...MODIFIERS.filter(([, bit]) => code & bit).map(([label]) => label), name].join('+')
}
const same = (a, b) => toQt(a) === toQt(b)

const available = () => linux.isLinux && /(^|:)KDE(:|$)/i.test(process.env.XDG_CURRENT_DESKTOP || '')

class KdeShortcuts {
  /** `file` remembers what both sides agreed on, to tell who changed a key. */
  constructor({ file, onPress, onChange, executable }) {
    this.file = file
    this.onPress = onPress
    this.onChange = onChange
    this.executable = executable || path.join(__dirname, 'input', 'ClipperShortcuts').replace('app.asar', 'app.asar.unpacked')
    this.child = null
    this.wanted = []
    this.paused = false
    this.waiting = null
    this.queue = Promise.resolve()
    try { this.agreed = JSON.parse(fs.readFileSync(file, 'utf8')) } catch { this.agreed = {} }
  }

  save() {
    try { fs.writeFileSync(this.file, JSON.stringify(this.agreed)) }
    catch (error) { log.write('hotkey', `no se pudieron recordar los atajos de KDE: ${error.message}`) }
  }

  start() {
    if (this.child) return
    const child = spawn(this.executable, [], { env: linux.hostEnv(), stdio: ['pipe', 'pipe', 'pipe'] })
    this.child = child
    child.stdin.on('error', () => {})
    child.stderr.setEncoding('utf8')
    child.stderr.on('data', text => log.write('hotkey', 'KDE: ' + text.trim()))
    createInterface({ input: child.stdout }).on('line', line => { if (this.child === child) this.receive(line.split('\t')) })
    const ended = reason => {
      if (this.child !== child) return
      this.child = null
      this.waiting?.reject(Error(reason))
      this.waiting = null
      if (this.stopped) return
      log.write('hotkey', `KDE: ${reason}`)
      if (!this.started) return
      this.retry = setTimeout(() => { if (!this.stopped && !this.paused) void this.configure(this.wanted).catch(() => {}) }, 3000)
      this.retry.unref?.()
    }
    child.on('error', error => ended(error.message))
    child.on('exit', code => ended(`el servicio de atajos terminó (${code})`))
  }

  receive([kind, id, value]) {
    if (kind === 'pressed') { if (!this.paused && this.agreed[id] !== undefined) this.onPress(id, Number(value)) }
    else if (kind === 'bound') this.waiting?.bound.set(id, Number(value))
    else if (kind === 'done') { this.started = true; this.waiting?.resolve(this.waiting.bound); this.waiting = null }
    else if (kind === 'changed' && !this.waiting && !this.paused) {
      const accelerator = fromQt(Number(value))
      if (this.agreed[id] === undefined || same(this.agreed[id], accelerator)) return
      this.agreed[id] = accelerator
      this.save()
      this.onChange([{ id, accelerator }])
    }
  }

  /** Applies the full list. Resolves with keys KDE refused and keys KDE had changed. */
  configure(bindings) {
    const run = () => this.apply(bindings)
    const result = this.queue.then(run, run)
    this.queue = result.catch(() => {})
    return result
  }

  async apply(bindings) {
    if (this.stopped) return { failed: [], changed: [] }
    clearTimeout(this.retry)
    this.wanted = bindings
    this.paused = false
    this.start()
    const clean = text => String(text).replace(/[\t\r\n]+/g, ' ')
    const lines = [['keep', ...bindings.map(item => item.id)].join('\t')]
    for (const id of Object.keys(this.agreed)) if (!bindings.some(item => item.id === id)) delete this.agreed[id]
    for (const item of bindings) {
      // Someone chose this key inside Clipper since both sides last agreed, so
      // it wins. Otherwise System Settings has the last word.
      item.forced = this.agreed[item.id] !== undefined && !same(this.agreed[item.id], item.accelerator)
      lines.push(`set\t${item.id}\t${clean(item.label)}\t${toQt(item.accelerator)}\t${toQt(item.fallback)}\t${item.forced ? 1 : 0}`)
    }
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => { this.waiting = null; this.child?.kill(); reject(Error('KDE no respondió')) }, 8000)
      this.waiting = {
        bound: new Map(),
        // Settled right here: an edit announced next must find the agreed keys.
        resolve: bound => { clearTimeout(timer); resolve(this.settle(bindings, bound)) },
        reject: error => { clearTimeout(timer); reject(error) },
      }
      this.child.stdin.write([...lines, 'end', ''].join('\n'))
    })
  }

  settle(bindings, bound) {
    const failed = [], changed = []
    for (const { id, accelerator, forced } of bindings) {
      const actual = fromQt(bound.get(id) || 0)
      const fresh = this.agreed[id] === undefined
      if (same(actual, accelerator)) this.agreed[id] = accelerator || ''
      else if (!actual && (forced || fresh)) failed.push(id)
      else { this.agreed[id] = actual; changed.push({ id, accelerator: actual }) }
    }
    this.save()
    return { failed, changed }
  }

  /** Frees the keys while a new one is being typed in Clipper. */
  pause() {
    this.paused = true
    this.child?.stdin.write('pause\n')
  }

  stop() {
    this.stopped = true
    clearTimeout(this.retry)
    const child = this.child
    this.child = null
    // End of input lets the helper release the keys before leaving.
    child?.stdin.end()
  }
}

module.exports = { KdeShortcuts, available, toQt, fromQt }
