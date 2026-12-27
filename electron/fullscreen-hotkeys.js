const { spawn } = require('node:child_process')
const { createInterface } = require('node:readline')
const path = require('node:path')
const log = require('./log')

const FIRST_FUNCTION_KEY = 0x70
let worker = null
let bindings = new Map()

function configure(hotkeys, onPress) {
  const linux = process.platform === 'linux'
  if (!linux && process.platform !== 'win32') return
  const next = new Map()
  for (const hotkey of hotkeys) {
    const match = /^F([1-9]|1[0-9]|2[0-4])$/i.exec(hotkey.accelerator)
    if (match && (!hotkey.action || hotkey.action === 'clip')) {
      next.set(FIRST_FUNCTION_KEY + Number(match[1]) - 1, hotkey)
    }
  }
  const restart = !worker || next.size !== bindings.size || [...next.keys()].some(key => !bindings.has(key))
  if (!restart) {
    bindings = next
    return
  }
  stop()
  if (!next.size) return
  bindings = next
  const executable = path.join(__dirname, 'input', linux ? 'ClipperInput' : 'ClipperHotkeys.exe').replace('app.asar', 'app.asar.unpacked')
  const child = spawn(executable, [...(linux ? ['hotkeys'] : []), String(process.pid), ...[...next.keys()].map(String)], {
    windowsHide: true,
    stdio: ['pipe', 'pipe', 'pipe'],
  })
  worker = child
  child.stdin.on('error', () => {})
  child.stderr.setEncoding('utf8')
  child.stderr.on('data', line => log.write('hotkey', 'Raw Input: ' + line.trim()))
  const lines = createInterface({ input: child.stdout })
  lines.on('line', line => {
    if (worker !== child) return
    if (line === 'ready') {
      log.write('hotkey', 'Raw Input listo para ' + [...bindings.values()].map(h => h.accelerator).join(', '))
      return
    }
    const match = /^(\d+) (\d+)$/.exec(line)
    if (!match) return
    const key = bindings.get(Number(match[1]))
    if (key) onPress(key, Number(match[2]))
  })
  child.on('error', error => {
    if (worker !== child) return
    log.write('hotkey', 'No arrancó Raw Input: ' + error.message)
    stop()
  })
  child.on('exit', code => {
    if (worker !== child) return
    log.write('hotkey', 'Raw Input terminó: ' + code)
    stop()
  })
}

function stop() {
  const old = worker
  worker = null
  bindings.clear()
  old?.stdin.end()
  old?.kill()
}

module.exports = { configure, stop }
