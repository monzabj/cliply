const { execFileSync } = require('node:child_process')
const { copyFileSync, chmodSync } = require('node:fs')
const path = require('node:path')

if (process.platform === 'win32') {
  const cwd = path.resolve(__dirname, '../native')
  execFileSync('cargo', ['build', '--locked', '--release'], { cwd, stdio: 'inherit', windowsHide: true })
  copyFileSync(path.join(cwd, 'target/release/clipper_core.dll'), path.join(cwd, '../electron/clipper_core.node'))
  copyFileSync(path.join(cwd, 'target/release/ClipperHotkeys.exe'), path.join(cwd, '../electron/input/ClipperHotkeys.exe'))
} else if (process.platform === 'linux') {
  const cwd = path.resolve(__dirname, '../native')
  const helpers = ['ClipperInput', 'ClipperShortcuts']
  const args = ['--locked', '--release', '--lib', ...helpers.flatMap(name => ['--bin', name])]
  // Releases link against an old glibc so one build runs on every current
  // distribution. Requires cargo-zigbuild; local builds do not need it.
  const glibc = process.env.CLIPPER_GLIBC
  const target = 'x86_64-unknown-linux-gnu'
  execFileSync('cargo', glibc ? ['zigbuild', ...args, '--target', `${target}.${glibc}`] : ['build', ...args], { cwd, stdio: 'inherit' })
  const out = path.join(cwd, 'target', ...(glibc ? [target] : []), 'release')
  copyFileSync(path.join(out, 'libclipper_core.so'), path.join(cwd, '../electron/clipper_core.node'))
  for (const name of helpers) {
    const file = path.join(cwd, '../electron/input', name)
    copyFileSync(path.join(out, name), file)
    chmodSync(file, 0o755)
  }
}
