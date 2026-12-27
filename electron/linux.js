const { execFile } = require('node:child_process')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')

const isLinux = process.platform === 'linux'
const isWayland = isLinux && (Boolean(process.env.WAYLAND_DISPLAY) || process.env.XDG_SESSION_TYPE === 'wayland')

/**
 * The AppImage launcher prepends its own folders to these variables. Programs
 * that belong to the system must not load Clipper's libraries.
 */
function hostEnv(env = process.env) {
  const result = { ...env }
  const root = env.APPDIR
  if (!root) return result
  for (const name of ['PATH', 'LD_LIBRARY_PATH', 'XDG_DATA_DIRS', 'GSETTINGS_SCHEMA_DIR']) {
    if (!result[name]) continue
    const kept = result[name].split(':').filter(part => part && part !== root && !part.startsWith(root + '/'))
    if (kept.length) result[name] = kept.join(':')
    else delete result[name]
  }
  return result
}

/**
 * Environment for the bundled ffmpeg. It is a static build, and on recent
 * distributions it crashes while loading the system's text converters, which it
 * tries for every MPEG-TS file. An empty path makes it continue without them.
 */
function mediaEnv() {
  return isLinux ? { ...hostEnv(), GCONV_PATH: '/nonexistent' } : undefined
}

const programs = new Map()
/** Absolute path of a program installed on the system, or null. */
function findProgram(name) {
  if (programs.has(name)) return programs.get(name)
  let found = null
  for (const dir of (hostEnv().PATH || '/usr/local/bin:/usr/bin:/bin').split(':')) {
    const file = path.join(dir, name)
    try { fs.accessSync(file, fs.constants.X_OK); found = file; break } catch {}
  }
  if (found) programs.set(name, found)
  return found
}

// --- Wayland sources ----------------------------------------------------------

// A Wayland application cannot list screens or windows: the desktop's own
// dialog shows them and hands back only the one the person picked. A source is
// therefore just an identity; what it shows is chosen each time it starts.
function waylandSource(id, name) {
  return {
    id, name, type: 'screen', displayId: null, width: null, height: null,
    devicePath: id, displayLabel: null, thumbnail: null, appIcon: null,
  }
}
const waylandSources = es => [waylandSource('wayland:ask', es ? 'Elegir al empezar' : 'Choose when it starts')]
/** References saved under X11 keep working as sources of their own. */
function resolveWayland(ref) {
  if (!ref) return null
  const id = String(ref.id || '').startsWith('wayland:') ? ref.id : `wayland:${ref.devicePath || ref.id}`
  return waylandSource(id, ref.name)
}

// --- updates --------------------------------------------------------------------

/**
 * Linux-only versions are not marked as GitHub's latest release, because the
 * Windows installer and updater follow that mark. Picks the newest stable
 * version that carries a Linux package.
 */
function newestLinuxRelease(releases) {
  const number = tag => tag.slice(1).split('.').map(Number)
  return (Array.isArray(releases) ? releases : [])
    .filter(r => !r.draft && !r.prerelease && /^v\d+\.\d+\.\d+$/.test(r.tag_name) && r.assets?.some(a => a.name === 'latest-linux.yml'))
    .map(r => r.tag_name)
    .sort((a, b) => { const x = number(a), y = number(b); return y[0] - x[0] || y[1] - x[1] || y[2] - x[2] })[0] || null
}

// --- global shortcuts -----------------------------------------------------------

/**
 * On Wayland Electron reports every shortcut as registered even when the
 * desktop offers no way to register one, so ask the desktop directly.
 */
function shortcutsPortal() {
  return new Promise(resolve => {
    const gdbus = findProgram('gdbus')
    if (!gdbus) return resolve(null)
    execFile(gdbus, ['call', '--session', '--dest', 'org.freedesktop.portal.Desktop',
      '--object-path', '/org/freedesktop/portal/desktop', '--method', 'org.freedesktop.DBus.Properties.Get',
      'org.freedesktop.portal.GlobalShortcuts', 'version'], { env: hostEnv(), timeout: 4000 }, error => resolve(!error))
  })
}

/** `clipper --clip`, `--shot` and `--quit`, for shortcuts defined in the desktop settings. */
function commandFrom(argv) {
  for (const arg of Array.isArray(argv) ? argv : []) {
    const match = /^--(clip|shot|quit)(?:=(\d{1,3}))?$/.exec(arg)
    if (!match) continue
    const seconds = Number(match[2])
    return { action: match[1], seconds: match[1] === 'clip' && seconds >= 5 && seconds <= 300 ? seconds : null }
  }
  return null
}

// --- start with the session -------------------------------------------------------

/** Quotes one argument for the Exec key of a desktop entry. */
const execQuote = value => `"${value.replace(/(["\\`$])/g, '\\\\$1').replace(/%/g, '%%')}"`
const autostartFile = () => path.join(process.env.XDG_CONFIG_HOME || path.join(os.homedir(), '.config'), 'autostart', 'clipper.desktop')
function autostartEntry(executable, hidden) {
  return ['[Desktop Entry]', 'Type=Application', 'Name=Clipper', 'Icon=clipper',
    `Exec=${execQuote(executable)}${hidden ? ' --hidden' : ''}`, 'X-GNOME-Autostart-enabled=true', 'Terminal=false', ''].join('\n')
}
function applyAutostart(settings, executable) {
  const file = autostartFile()
  if (!settings.launchOnStartup) { fs.rmSync(file, { force: true }); return }
  const entry = autostartEntry(executable, settings.startMinimized)
  try { if (fs.readFileSync(file, 'utf8') === entry) return } catch {}
  fs.mkdirSync(path.dirname(file), { recursive: true })
  fs.writeFileSync(file, entry)
}

/** Rings can reach hundreds of MB, and /tmp is often RAM or shared by several users. */
function cacheDir() {
  return path.join(process.env.XDG_CACHE_HOME || path.join(os.homedir(), '.cache'), 'clipper')
}

module.exports = {
  isLinux, isWayland, hostEnv, mediaEnv, findProgram, waylandSources, resolveWayland, newestLinuxRelease, shortcutsPortal, commandFrom,
  autostartEntry, applyAutostart, cacheDir,
}
