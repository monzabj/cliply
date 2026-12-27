// Remembers, per source, the permission the desktop gave to record it.
const fs = require('node:fs')
const linux = require('./linux')
const log = require('./log')

class PortalMemory {
  constructor(file, core) {
    this.file = file
    this.core = core
    try { this.tokens = JSON.parse(fs.readFileSync(file, 'utf8')) || {} } catch { this.tokens = {} }
    // A token works once and every capture brings the next one, so it is
    // stored soon after it arrives rather than on exit.
    this.timer = setInterval(() => this.collect(), 1000)
    this.timer.unref?.()
  }

  /** Call right before the desktop is asked for `source`. */
  expect(source) {
    this.collect()
    const known = source && source !== 'wayland:ask'
    this.core.expectPortalSource(known ? source : undefined, known ? this.tokens[source] : undefined)
  }

  collect() {
    const fresh = this.core.takePortalTokens()
    if (!fresh.length) return
    for (const { source, token } of fresh) this.tokens[source] = token
    this.save()
  }

  /** The next capture of `source` opens the dialog again. */
  forget(source) {
    this.collect()
    if (!(source in this.tokens)) return
    delete this.tokens[source]
    this.save()
  }

  /** Drops permissions of sources that no longer exist. */
  keepOnly(sources) {
    this.collect()
    const stale = Object.keys(this.tokens).filter(source => !sources.includes(source))
    if (!stale.length) return
    for (const source of stale) delete this.tokens[source]
    this.save()
  }

  save() {
    const tmp = `${this.file}.tmp`
    try {
      fs.writeFileSync(tmp, JSON.stringify(this.tokens), { mode: 0o600 })
      fs.renameSync(tmp, this.file)
    } catch (error) { log.write('captura', `no se pudo recordar el permiso: ${error.message}`) }
  }
}

/** Null where the desktop picks nothing or its permission cannot be kept. */
function createPortalMemory(file) {
  if (!linux.isWayland) return null
  try {
    const core = require('./clipper_core.node')
    if (core.installPortalMemory()) return new PortalMemory(file, core)
    log.write('captura', 'el permiso para compartir pantalla no se puede recordar en este sistema')
  } catch (error) { log.write('captura', `permiso para compartir: ${error.message}`) }
  return null
}

module.exports = { PortalMemory, createPortalMemory }
