const { app } = require('electron')
const path = require('node:path')
const fs = require('node:fs/promises')
const { existsSync } = require('node:fs')
const { setTimeout: delay } = require('node:timers/promises')
const { samePhysicalSource, pinHotkeys } = require('./source-identity')
const { originalPath } = require('./media-paths')
const mediaFiles = require('./media-files')
const clipBytes = clip => (clip.sizeBytes || 0) + (clip.audioBytes || 0) + (clip.savedEdit?.originalSize || 0)

const DEFAULT_SESSION_ID = 'main'

const DEFAULT_SETTINGS = {
  hotkeys: [
    { id: 'default-30', accelerator: 'F8', action: 'clip', durationSec: 30, sessionId: DEFAULT_SESSION_ID, isDefault: true },
    { id: 'default-shot', accelerator: 'F7', action: 'shot', durationSec: 0, sessionId: DEFAULT_SESSION_ID },
  ],
  sessions: [{ id: DEFAULT_SESSION_ID, name: 'Monitor 1', source: null, autoArm: true }],
  clipsDir: null,
  fps: 60,
  videoBitrateMbps: 12,
  codec: 'auto',
  captureSystemAudio: true,
  captureAppAudio: true,
  continuousName:'',continuousDir:null,continuousSource:null,continuousToggleKey:'',continuousMarkerKey:'',
  // On by default: without it a clip has one audio layer and the editor cannot
  // balance your voice against the game. The mic stays a separate file either way.
  captureMic: true,
  micDeviceId: null,
  language: 'auto',
  launchOnStartup: false,
  startMinimized: false,
  soundCue: true,
  soundCueVolume: 0.5,
  previewSound: true,
  screenshotSound: true,
  screenshotCopy: true,
  clipSoundFile: null,
  screenshotSoundFile: null,
  diskLimitGB: 0,
  setupDone: false,
  monitorSetup: 'single',
}

const settingsPath = () => {
  const profile = app.getPath('userData')
  const nativeSettings = path.join(profile, 'rust-settings.json')
  return existsSync(nativeSettings) ? nativeSettings : path.join(profile, 'settings.json')
}
const defaultClipsDir = () => path.join(app.getPath('videos'), 'Clipper')

async function readJson(file, fallback) {
  try {
    return JSON.parse(await fs.readFile(file, 'utf8'))
  } catch {
    return fallback
  }
}

// Only a genuinely missing file means an empty library. Never let transient
// I/O failures or a damaged index turn the next save into an overwrite.
async function readIndex(file) {
  try {
    const data = JSON.parse(await fs.readFile(file, 'utf8'))
    if (!Array.isArray(data)) throw new Error('Índice de biblioteca inválido')
    return data
  } catch (error) {
    if (error.code === 'ENOENT') return []
    throw error
  }
}

const fileQueues = new Map()
function serialFile(file, fn) {
  const job = (fileQueues.get(file) || Promise.resolve()).then(fn, fn)
  fileQueues.set(file, job.catch(() => {}))
  return job
}
function writeJson(file, data) { return serialFile(file, () => writeJsonUnlocked(file, data)) }
async function mutateJson(file, fn) {
  return serialFile(file, async () => {
    const next = fn(await readIndex(file))
    await writeJsonUnlocked(file, next)
  })
}
async function writeJsonUnlocked(file, data) {
  await fs.mkdir(path.dirname(file), { recursive: true })
  const tmp = `${file}.tmp`
  if (file === settingsPath()) await fs.copyFile(file, `${file}.bak`).catch(() => {})
  await fs.writeFile(tmp, JSON.stringify(data, null, 2))
  // Windows readers / antivirus can briefly hold a file without delete sharing.
  // Retry the atomic replacement, keeping the last good settings intact.
  for (let attempt = 0; ; attempt++) {
    try { await fs.rename(tmp, file); break }
    catch (error) {
      if (!['EPERM', 'EBUSY', 'EACCES'].includes(error.code) || attempt >= 5) throw error
      await delay(50 * (attempt + 1))
    }
  }
}

/**
 * Brings settings written by older versions up to the current shape:
 * a single implicit capture source becomes one named session, and every hotkey
 * gains the session it clips from.
 */
function migrate(saved) {
  const out = { ...DEFAULT_SETTINGS, ...saved }
  if (saved.setupDone === undefined && saved.sessions?.some(s => s.source)) out.setupDone = true
  if (saved.pruneEnabled === false) out.diskLimitGB = 0

  if (!Array.isArray(out.sessions) || !out.sessions.length) {
    out.sessions = [
      {
        id: DEFAULT_SESSION_ID,
        name: 'Monitor 1',
        source: saved.lastSourceId
          ? { id: saved.lastSourceId, name: 'Monitor 1', type: 'screen', displayId: null }
          : null,
        autoArm: Boolean(saved.autoArmOnLaunch),
      },
    ]
  }

  const firstSession = out.sessions[0]?.id ?? DEFAULT_SESSION_ID
  out.hotkeys = (Array.isArray(out.hotkeys) ? out.hotkeys : DEFAULT_SETTINGS.hotkeys).map((h) => ({
    ...h,
    sessionId: h.sessionId === undefined ? firstSession : h.sessionId,
    // Everything that existed before actions were a thing was a clip key.
    action: h.action || 'clip',
  }))

  // Give older installs the screenshot key they never had.
  if (!out.hotkeys.some((h) => h.action !== 'clip')) {
    const used = new Set(out.hotkeys.map((h) => h.accelerator))
    const free = ['F7', 'F6', 'F4', 'F2'].find((k) => !used.has(k))
    if (free) {
      out.hotkeys = [
        ...out.hotkeys,
        { id: 'default-shot', accelerator: free, action: 'shot', durationSec: 0, sessionId: firstSession },
      ]
    }
  }

  // Older setups named sessions "Monitor 1, 2…" by list order, which need not
  // match Windows' own numbering — "Monitor 1" could be recording "Pantalla 2".
  // Such placeholder names give way to the name of the screen actually recorded.
  out.sessions = out.sessions.map((sess) =>
    sess.source && sess.source.name && /^Monitor \d+$/.test(sess.name || '')
      ? { ...sess, name: sess.source.name }
      : sess,
  )

  // Two sessions on the same screen means that screen gets recorded twice. It
  // used to happen when an identifier drifted and the UI created a duplicate
  // instead of recognising the existing one; drop the extras on load.
  const seen = []
  out.sessions = out.sessions.filter((sess) => {
    const src = sess.source
    if (!src) return true
    const dup = seen.find(x => samePhysicalSource(x, src))
    if (dup) return false
    seen.push(src)
    return true
  })
  if (!out.sessions.length) out.sessions = [...DEFAULT_SETTINGS.sessions]

  // Hotkeys left pointing at a session that just went away.
  out.hotkeys = pinHotkeys(out)
  for (const h of out.hotkeys) {
    if (!h.pinned || !h.target || !h.sessionId || out.sessions.some(s => s.id === h.sessionId)) continue
    // A removed duplicate session must not be recreated by its pin. Keep all
    // shortcuts and durations, sharing the surviving physical screen's buffer.
    const existing = out.sessions.find(s => samePhysicalSource(s.source, h.target))
    if (existing) { h.sessionId = existing.id; continue }
    out.sessions.push({ id: h.sessionId, name: h.target.displayLabel || `${h.target.width}×${h.target.height}`, source: h.target, autoArm: true })
  }
  const alive = new Set(out.sessions.map((x) => x.id))
  out.hotkeys = out.hotkeys.map((h) =>
    !h.pinned && h.sessionId && !alive.has(h.sessionId) ? { ...h, sessionId: out.sessions[0].id } : h,
  )

  delete out.lastSourceId
  delete out.autoArmOnLaunch
  return out
}

/**
 * One-time changes to a user's saved choices, applied once and then never again
 * — so switching something back off afterwards sticks. Tracked in their own
 * file because the renderer rewrites settings.json wholesale.
 */
const migrationsPath = () => path.join(app.getPath('userData'), 'migrations.json')

async function runOnceMigrations(saved) {
  const done = new Set(await readJson(migrationsPath(), []))
  let changed = false

  // 1.3: the mic layer defaulted to off, so most installs never recorded one.
  if (!done.has('mic-on-1.3')) {
    done.add('mic-on-1.3')
    if (saved && Object.keys(saved).length && saved.captureMic === false) {
      saved.captureMic = true
      changed = true
    }
  }

  if (changed) await writeJson(settingsPath(), saved)
  await writeJson(migrationsPath(), [...done])
}

// Shared by concurrent callers, so the migrations run exactly once per launch.
let migrationsRan = null

async function getSettings() {
  if (!migrationsRan) {
    migrationsRan = readJson(settingsPath(), {})
      .then(runOnceMigrations)
      .catch(() => {})
  }
  await migrationsRan
  const saved = await readJson(settingsPath(), null) || await readJson(`${settingsPath()}.bak`, {})
  const merged = migrate(saved)
  return { ...merged, clipsDir: merged.clipsDir || defaultClipsDir() }
}

async function saveSettings(settings) {
  const file = settingsPath()
  await serialFile(file, async () => {
    const current = await readJson(file, {})
    const updated = { ...current, ...settings }
    if (settings.diskLimitGB !== migrate(current).diskLimitGB && Number.isFinite(settings.diskLimitGB)) {
      updated.pruneEnabled = settings.diskLimitGB > 0
    }
    settings = migrate(updated)
    if (typeof current.rustInputs === 'boolean') settings.rustInputs = current.rustInputs
    await writeJsonUnlocked(file, settings)
  })
  await ensureDirs()
  return settings
}

async function setInputEnabled(enabled) {
  const file = settingsPath()
  await serialFile(file, async () => {
    const current = await readJson(file, null) || await readJson(file + '.bak', {})
    await writeJsonUnlocked(file, { ...current, rustInputs: enabled })
  })
}

async function getClipsDir() {
  const { clipsDir } = await getSettings()
  return clipsDir
}

async function ensureDirs() {
  const dir = await getClipsDir()
  await fs.mkdir(path.join(dir, '.thumbs'), { recursive: true })
}

const indexPath = async () => path.join(await getClipsDir(), 'index.json')

async function listClips() {
  const clips = await readIndex(await indexPath())
  return clips.sort((a, b) => b.createdAt.localeCompare(a.createdAt))
}

async function getClip(id) {
  return (await listClips()).find((c) => c.id === id) || null
}

async function upsertClip(meta) {
  await mutateJson(await indexPath(), clips => {
    const idx = clips.findIndex(c => c.id === meta.id || (c.fileName === meta.fileName && (c.storageDir||'') === (meta.storageDir||'')))
    if (idx >= 0) clips[idx] = meta
    else clips.push(meta)
    return clips
  })
}
async function removeClip(id) {
  await mutateJson(await indexPath(), clips => clips.filter(c => c.id !== id))
}

// --- screenshots -------------------------------------------------------------

const shotsDir = async () => path.join(await getClipsDir(), 'Capturas')
const shotsIndexPath = async () => path.join(await shotsDir(), 'index.json')

async function listShots() {
  const shots = await readIndex(await shotsIndexPath())
  return shots.sort((a, b) => b.createdAt.localeCompare(a.createdAt))
}

async function getShot(id) {
  return (await listShots()).find((s) => s.id === id) || null
}

async function upsertShot(meta) {
  await mutateJson(await shotsIndexPath(), shots => {
    const idx = shots.findIndex(s => s.id === meta.id || s.fileName === meta.fileName)
    if (idx >= 0) shots[idx] = meta
    else shots.push(meta)
    return shots
  })
}
async function removeShot(id) {
  await mutateJson(await shotsIndexPath(), shots => shots.filter(s => s.id !== id))
}

async function diskUsage() {
  const [clips, shots] = await Promise.all([listClips(), listShots()])
  return (
    clips.reduce((acc, c) => acc + clipBytes(c), 0) +
    shots.reduce((acc, s) => acc + (s.sizeBytes || 0), 0)
  )
}

/**
 * Drops the oldest clips until the folder fits under the configured cap.
 * Returns how many were removed so the UI can say something.
 */
async function enforceDiskLimit() {
  const settings = await getSettings()
  const limitBytes = (settings.diskLimitGB || 0) * 1024 * 1024 * 1024
  if (!limitBytes) return 0

  const clipsDir = settings.clipsDir
  const clips = (await listClips()).filter(c=>!c.recording) // Continuous recordings are never auto-pruned.
  let total = clips.reduce((acc, c) => acc + clipBytes(c), 0)
  if (total <= limitBytes) return 0

  let removed = 0
  // Walk from the oldest end.
  for (let i = clips.length - 1; i >= 0 && total > limitBytes; i--) {
    const { id } = clips[i]
    try {
      await mediaFiles.edit(id, async () => {
        const clip = await getClip(id)
        if (!clip) return
        await fs.rm(path.join(clipsDir, clip.fileName), { force: true })
        const extras = [clip.micFile, clip.inputsFile, ...(clip.audioApps || []).map(track => track.file)]
          .filter(Boolean).map(file => path.join(clipsDir, file))
        if (clip.savedEdit) extras.push(originalPath(clip, clipsDir))
        for (const name of [clip.thumbnail, `${id}-strip.jpg`, `${id}-preview.mp4`].filter(Boolean))
          extras.push(path.join(clipsDir, '.thumbs', name))
        await Promise.all(extras.map(file => fs.rm(file, { force: true }).catch(() => {})))
        await removeClip(id)
        total -= clipBytes(clip)
        removed++
      })
    } catch {
      /* An active edit or locked file can be cleaned up on the next pass. */
    }
  }
  return removed
}

module.exports = {
  listShots,
  getShot,
  upsertShot,
  removeShot,
  getSettings,
  saveSettings,
  setInputEnabled,
  getClipsDir,
  ensureDirs,
  listClips,
  getClip,
  upsertClip,
  removeClip,
  diskUsage,
  enforceDiskLimit,
  DEFAULT_SETTINGS,
}
