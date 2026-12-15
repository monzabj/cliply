const { execFileSync } = require('node:child_process')
const { copyFileSync } = require('node:fs')
const path = require('node:path')

if (process.platform === 'win32') {
  const cwd = path.resolve(__dirname, '../native')
  execFileSync('cargo', ['build', '--locked', '--release'], { cwd, stdio: 'inherit', windowsHide: true })
  copyFileSync(path.join(cwd, 'target/release/clipper_core.dll'), path.join(cwd, '../electron/clipper_core.node'))
  copyFileSync(path.join(cwd, 'target/release/ClipperHotkeys.exe'), path.join(cwd, '../electron/input/ClipperHotkeys.exe'))
}
