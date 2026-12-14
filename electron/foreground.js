const { execFile } = require('node:child_process')
let lastPid = 0
let lastName = null

function queryWindows() {
  const answer = require('./clipper_core.node').foreground(lastPid)
  if (answer == null) return null
  if (!answer) return lastName
  const separator = answer.indexOf(':')
  lastPid = Number(answer.slice(0, separator))
  lastName = answer.slice(separator + 1).trim() || null
  return lastName
}

function execOnce(cmd, args) {
  return new Promise((resolve) => {
    execFile(cmd, args, { timeout: 4000, windowsHide: true }, (err, stdout) => {
      resolve(err ? null : stdout.toString().trim())
    })
  })
}

/**
 * Best-effort name of the game / app in the foreground. Returns null when it
 * cannot be determined (or when Clipper itself is focused) so callers can fall
 * back to the source name.
 */
async function getForegroundWindow() {
  try {
    if (process.platform === 'win32') {
      const out = await queryWindows()
      return out && !/clipper/i.test(out) ? out : null
    }
    if (process.platform === 'darwin') {
      return execOnce('osascript', [
        '-e',
        'tell application "System Events" to get name of first application process whose frontmost is true',
      ])
    }
    const out = await execOnce('xdotool', ['getactivewindow', 'getwindowname'])
    return out || null
  } catch {
    return null
  }
}

module.exports = { getForegroundWindow }
