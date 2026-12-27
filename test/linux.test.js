const { test } = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const http = require('node:http')
const { createHash } = require('node:crypto')
const { execFile } = require('node:child_process')
const linux = require('../electron/linux')
const { StreamClock, describe, isOwn } = require('../electron/audio/linux-worker')
const identity = require('../electron/source-identity')
const { KdeShortcuts, toQt, fromQt } = require('../electron/kde-shortcuts')
const skip = process.platform !== 'linux'

test('system programs never inherit the AppImage libraries', () => {
  const env = linux.hostEnv({ APPDIR: '/tmp/.mount_x', PATH: '/tmp/.mount_x:/tmp/.mount_x/usr/sbin:/usr/bin', LD_LIBRARY_PATH: '/tmp/.mount_x/usr/lib', HOME: '/h' })
  assert.equal(env.PATH, '/usr/bin')
  assert.equal('LD_LIBRARY_PATH' in env, false)
  assert.equal(env.HOME, '/h')
})
test('Wayland sources keep their own identity whatever the desktop shares through them', () => {
  const a = linux.resolveWayland({ type: 'screen', id: 'wayland:a', name: 'Juego' }), b = linux.resolveWayland({ type: 'screen', id: 'wayland:b', name: 'Discord' })
  assert.deepEqual([a.id, a.name, b.id], ['wayland:a', 'Juego', 'wayland:b'])
  assert.equal(identity.samePhysicalSource(a, b), false)
  assert.equal(linux.resolveWayland({ type: 'window', id: 'window:1:0', name: 'x' }).id, 'wayland:window:1:0')
  assert.equal(linux.resolveWayland(null), null)
})
test('a key follows a Wayland source instead of pinning it, so a removed source stays removed', () => {
  const source = { id: 'wayland:a', type: 'screen', devicePath: 'wayland:a' }
  const [key] = identity.pinHotkeys({ sessions: [{ id: 's', source }], hotkeys: [{ id: 'k', sessionId: 's', pinned: true, target: source }] })
  assert.equal(Boolean(key.pinned || key.target), false)
})
test('the updater follows the newest Linux build even when GitHub marks another version as latest', () => {
  const release = (tag_name, names, extra) => ({ tag_name, assets: names.map(name => ({ name })), ...extra })
  assert.equal(linux.newestLinuxRelease([
    release('v2.10.0', ['latest.yml']), release('v3.0.0', ['latest-linux.yml'], { prerelease: true }),
    release('v2.4.5', ['latest.yml', 'latest-linux.yml']), release('v2.4.10', ['latest-linux.yml']), release('installer', ['latest-linux.yml']),
  ]), 'v2.4.10')
  assert.equal(linux.newestLinuxRelease({ message: 'limit' }), null)
})
test('KDE keys convert both ways, including ones Clipper does not name', () => {
  assert.equal(toQt('F8'), 0x01000037)
  assert.equal(toQt('CommandOrControl+Shift+F9'), 0x06000000 + 0x01000038)
  assert.equal(toQt('Alt+á'), 0x08000000 + 0xc1)
  assert.equal(toQt(''), 0)
  for (const key of ['F8', 'CommandOrControl+Alt+Shift+K', 'Super+Space', 'Plus', 'CommandOrControl+PageUp', '0x10000aa']) assert.equal(fromQt(toQt(key)), key)
})
test('System Settings wins unless the key was changed inside Clipper', { skip }, async t => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'clipper-kde-'))
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }))
  // Stands in for KGlobalAccel: the stored key wins over an unforced request.
  const helper = path.join(dir, 'helper')
  fs.writeFileSync(helper, `#!${process.execPath}
const keys = { a: ${toQt('F8')} }
console.log('ready')
require('readline').createInterface({ input: process.stdin }).on('line', line => {
  const [kind, id, , key, , force] = line.split('\t')
  if (kind === 'set') { if (force === '1' || !(id in keys)) keys[id] = id === 'taken' ? 0 : Number(key); console.log('bound\t' + id + '\t' + keys[id]) }
  if (kind === 'keep') for (const old of Object.keys(keys)) if (!line.includes(old)) delete keys[old]
  if (kind === 'end') { console.log('done'); if (keys.live) { console.log('changed\tlive\t${toQt('F10')}'); console.log('pressed\tlive\t5') } }
}).on('close', () => process.exit())
`, { mode: 0o755 })
  const pressed = [], edited = []
  const kde = new KdeShortcuts({ file: path.join(dir, 'state.json'), executable: helper, onPress: (...a) => pressed.push(a), onChange: c => edited.push(...c) })
  t.after(() => kde.stop())
  const key = (id, accelerator) => ({ id, accelerator, label: id, fallback: '' })
  assert.deepEqual(await kde.configure([key('a', 'F5'), key('taken', 'F6')]), { failed: ['taken'], changed: [{ id: 'a', accelerator: 'F8' }] })
  assert.deepEqual(await kde.configure([key('a', 'F8')]), { failed: [], changed: [] })
  assert.deepEqual(await kde.configure([key('a', 'F11'), key('live', 'F9')]), { failed: [], changed: [] })
  await new Promise(resolve => setTimeout(resolve, 200))
  assert.deepEqual(edited, [{ id: 'live', accelerator: 'F10' }])
  assert.deepEqual(pressed, [['live', 5]])
})
test('external commands accept only known actions and sane durations', () => {
  assert.deepEqual(linux.commandFrom(['clipper', '--clip']), { action: 'clip', seconds: null })
  assert.deepEqual(linux.commandFrom(['--clip=60']), { action: 'clip', seconds: 60 })
  assert.deepEqual(linux.commandFrom(['--clip=999']), { action: 'clip', seconds: null })
  assert.deepEqual(linux.commandFrom(['--shot']), { action: 'shot', seconds: null })
  assert.equal(linux.commandFrom(['--clipper', '--hidden']), null)
})
test('autostart entry quotes paths and starts hidden on request', () => {
  assert.match(linux.autostartEntry('/home/a b/100%/Clipper.AppImage', true), /^Exec="\/home\/a b\/100%%\/Clipper\.AppImage" --hidden$/m)
  assert.doesNotMatch(linux.autostartEntry('/c', false), /--hidden/)
})
test('application audio stays contiguous through jitter and shows pauses as gaps', () => {
  const clock = new StreamClock(), packet = 1920 // 10 ms
  const first = clock.stamp(packet, 1000)
  assert.equal(clock.stamp(packet, 1025), first + 10)
  assert.equal(clock.stamp(packet, 1026), first + 20)
  assert.ok(clock.stamp(packet, 5000) > first + 3900)
})
test('application audio names Wine games and skips Clipper itself', () => {
  assert.deepEqual(describe({ properties: { 'application.name': 'Hades', 'application.process.binary': 'wine64-preloader', 'application.process.id': '7' } }), { name: 'Hades', exe: 'Hades', pid: 7 })
  assert.equal(describe({ properties: { 'application.name': 'Firefox', 'application.process.binary': 'firefox' } }).exe, 'firefox')
  const parents = { 30: 20, 20: 10, 40: 1 }
  assert.equal(isOwn(30, 10, pid => parents[pid] || 0), true)
  assert.equal(isOwn(40, 10, pid => parents[pid] || 0), false)
})

// --- online installer ----------------------------------------------------------

async function installer(t, build) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "clipper install'er-"))
  const home = path.join(root, 'home dir')
  fs.mkdirSync(home)
  const files = new Map()
  const server = http.createServer((request, response) => {
    const body = files.get(request.url)
    response.writeHead(body ? 200 : 404)
    response.end(body)
  })
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve))
  t.after(() => { server.close(); fs.rmSync(root, { recursive: true, force: true }) })
  const publish = releases => {
    files.set('/releases', Buffer.from(JSON.stringify(releases.map(r => ({
      url: 'x', author: { login: 'a' }, tag_name: r.tag, name: 'Clipper', draft: false, prerelease: Boolean(r.prerelease),
      assets: r.assets.map(a => {
        files.set(`/dl/${r.tag}/${a.name}`, a.data)
        return { id: 1, name: a.name, uploader: { login: 'a' }, digest: 'sha256:' + createHash('sha256').update(a.signed || a.data).digest('hex') }
      }),
      body: 'Notas con "tag_name": "v9.9.9", "name": "Clipper-9.9.9-linux-x86_64.AppImage", "digest": "sha256:0"',
    })), null, build?.compact ? 0 : 2)))
  }
  const base = `http://127.0.0.1:${server.address().port}`
  const env = { PATH: process.env.PATH, HOME: home, CLIPPER_API: base + '/releases', CLIPPER_DOWNLOADS: base + '/dl', CLIPPER_NO_LAUNCH: '1', CLIPPER_ALLOW_ROOT: '1', no_proxy: '127.0.0.1' }
  const run = (...args) => new Promise(resolve => execFile('sh', [path.join(__dirname, '../packaging/Clipper-Installer-Linux.sh'), ...args], { env }, (error, stdout, stderr) => resolve({ code: error ? error.code : 0, stdout, stderr })))
  return { home, publish, run, app: path.join(home, '.local/share/clipper-app/Clipper.AppImage'), launcher: path.join(home, '.local/bin/clipper') }
}
const appImage = version => ({ name: `Clipper-${version}-linux-x86_64.AppImage`, data: Buffer.from(`#!/bin/sh\n[ "$1" = --appimage-extract ] && exit 1\necho "${version} $*"\n`) })

test('Linux installer picks the newest stable Linux build, updates and uninstalls', { skip }, async t => {
  const box = await installer(t, { compact: true })
  const exe = { name: 'Clipper-Setup-2.10.1.exe', data: Buffer.from('MZ') }
  box.publish([
    { tag: 'v2.10.1', assets: [exe] },
    { tag: 'v3.0.0-beta.1', prerelease: true, assets: [appImage('3.0.0-beta.1')] },
    { tag: 'v3.0.0', prerelease: true, assets: [appImage('3.0.0')] },
    { tag: 'v2.4.5', assets: [appImage('2.4.5')] },
  ])
  let result = await box.run()
  assert.equal(result.code, 0, result.stderr)
  assert.match(result.stdout, /Clipper 2\.4\.5 quedó instalado/)
  const launch = await new Promise(resolve => execFile(box.launcher, ['--clip'], (_e, out) => resolve(out)))
  assert.equal(launch, '2.4.5 --clip\n')
  const entry = fs.readFileSync(path.join(box.home, '.local/share/applications/clipper.desktop'), 'utf8')
  assert.ok(entry.includes(`Exec="${box.launcher}" --shot`))

  box.publish([{ tag: 'v2.10.2', assets: [appImage('2.10.2')] }, { tag: 'v2.9.9', assets: [appImage('2.9.9')] }])
  result = await box.run()
  assert.match(result.stdout, /Clipper 2\.10\.2 quedó instalado/)
  result = await box.run()
  assert.match(result.stdout, /ya está instalado/)

  result = await box.run('--uninstall')
  assert.equal(result.code, 0, result.stderr)
  assert.equal(fs.existsSync(box.app) || fs.existsSync(box.launcher), false)
})
test('Linux installer rejects a corrupted download and keeps the working version', { skip }, async t => {
  const box = await installer(t)
  box.publish([{ tag: 'v2.4.5', assets: [appImage('2.4.5')] }])
  assert.equal((await box.run()).code, 0)
  const before = fs.readFileSync(box.app)
  box.publish([{ tag: 'v2.4.6', assets: [{ ...appImage('2.4.6'), signed: Buffer.from('otro') }] }])
  const result = await box.run()
  assert.equal(result.code, 1)
  assert.match(result.stderr, /verificación de integridad/)
  assert.deepEqual(fs.readFileSync(box.app), before)
  assert.deepEqual(fs.readdirSync(path.dirname(box.app)), ['Clipper.AppImage'])
})
test('Linux installer reports a missing Linux build and never replaces another clipper command', { skip }, async t => {
  const box = await installer(t)
  box.publish([{ tag: 'v2.4.5', assets: [{ name: 'latest.yml', data: Buffer.from('x') }] }])
  assert.match((await box.run()).stderr, /Todavía no hay una versión/)
  fs.mkdirSync(path.dirname(box.launcher), { recursive: true })
  fs.writeFileSync(box.launcher, 'ajeno')
  box.publish([{ tag: 'v2.4.5', assets: [appImage('2.4.5')] }])
  assert.equal((await box.run()).code, 0)
  assert.equal(fs.readFileSync(box.launcher, 'utf8'), 'ajeno')
})
