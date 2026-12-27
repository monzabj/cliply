const { test } = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs/promises')
const path = require('node:path')
const os = require('node:os')
const core = ['win32', 'linux'].includes(process.platform) && require('../electron/clipper_core.node')

test('native ring streams wrapped segments and rebases the selected keyframe', {skip: !core}, async t => {
  const dir = await fs.mkdtemp(path.join(os.tmpdir(), 'clipper-ring-test-'))
  t.after(() => fs.rm(dir, { recursive: true, force: true }))
  const out = path.join(dir, 'video.ts')
  await fs.writeFile(path.join(dir, 'list.csv'), 'seg002.ts,4,6\r\nseg003.ts,6,8\r\nseg000.ts,8,10\r\n')
  for (const [id, value] of [[3, 1], [0, 2], [1, 3]]) {
    await fs.writeFile(path.join(dir, 'seg00' + id + '.ts'), Buffer.alloc(300000, value))
  }
  assert.deepEqual(await core.cutRing(dir, out, 4, 1000, 11.25, 4),
    { vRel: 1, dur: 4.25, startWall: 8000 })
  const actual = await fs.readFile(out)
  assert.deepEqual(actual, Buffer.concat([1,2,3].map(i => Buffer.alloc(300000, i))))
  await fs.writeFile(path.join(dir, 'list.csv'), 'bad.ts,4,6')
  await assert.rejects(core.cutRing(dir, out, 4, 1000, 11.25, 4))
  await fs.unlink(path.join(dir, 'list.csv'))
  assert.deepEqual(await core.cutRing(dir, out, 4, 1000, 1, 30), {vRel: 0, dur: 1, startWall: 1000})
})

test('native stereo mixing preserves gaps, timestamps, overlaps and saturation', {skip: !core}, () => {
  const frame = (left, right) => {
    const data = Buffer.alloc(4)
    data.writeInt16LE(left, 0)
    data.writeInt16LE(right, 2)
    return data
  }
  const a = frame(30000, -30000), b = frame(4000, -4000), silence = frame(0,0)
  const tracks = [
    [{start: -1/48, data: Buffer.concat([silence, a, a])}, {start: 1/48, data:b}],
    [{start: 0, data: b}],
  ]
  assert.deepEqual(core.mixPcm(tracks, 0, 3), Buffer.concat([frame(32767,-32768), b, silence]))
})
