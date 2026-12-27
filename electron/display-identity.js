let cached = null
// Desktop Duplication can exhaust the IDs available to Chromium while several
// screens are recording. Never carry this mapping across topology changes.
const displayIds = new Map()
function invalidate() { cached = null; displayIds.clear() }
function displayFor(source, displays) {
  const current = displays.find(d => String(d.id) === String(source.display_id))
  if (current) {
    for (const [key, id] of displayIds) if (id === current.id && key !== source.id) displayIds.delete(key)
    displayIds.set(source.id, current.id)
    return current
  }
  if (source.display_id) return null
  return displays.find(d => d.id === displayIds.get(source.id)) ?? null
}
function read() {
  if (process.platform !== 'win32' && process.platform !== 'linux') return []
  if (!cached?.length) cached = require('./clipper_core.node').monitors()
  return cached
}
function forDisplay(display, monitors, screen) {
  if (!display) return null
  const width = Math.round(display.size.width * display.scaleFactor), height = Math.round(display.size.height * display.scaleFactor)
  const sized = monitors.filter(m => m.width === width && m.height === height)
  if (sized.length === 1) return sized[0]
  if (!sized.length) return null
  const rect = process.platform === 'win32' ? screen.dipToScreenRect(null, display.bounds) : display.nativeOrigin || display.bounds
  const positioned = sized.filter(m => m.x === rect.x && m.y === rect.y)
  return positioned.length === 1 ? positioned[0] : null
}
module.exports = { read, invalidate, forDisplay, displayFor }
