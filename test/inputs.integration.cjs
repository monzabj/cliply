// Opt-in desktop test: a temporary profile and generated clip keep the user's
// library, recording buffers and startup settings out of the test.
const { chromium } = require(process.env.CLIPPER_PLAYWRIGHT_MODULE || 'playwright')
const { spawn, execFileSync } = require('node:child_process')
const fs = require('node:fs/promises')
const path = require('node:path')
const os = require('node:os')
const assert = require('node:assert/strict')
const { createHash } = require('node:crypto')
const { neutral } = require('../electron/input/timeline')
const root = path.resolve(__dirname, '..'), artifacts = path.join(root, '.test-artifacts')
const pause = ms => new Promise(resolve => setTimeout(resolve, ms))
let child, browser, page, profile, logs = ''
async function invoke(channel, ...args) {
  return page.evaluate(([channel, args]) => window.clipper.invoke(channel, ...args), [channel, args])
}
async function main() {
  const errors = []
  profile = await fs.mkdtemp(path.join(os.tmpdir(), 'clipper-input-test-'))
  const clipsDir = path.join(profile, 'clips')
  await fs.mkdir(clipsDir); await fs.mkdir(artifacts, { recursive: true })
  await fs.writeFile(path.join(profile, 'settings.json'), JSON.stringify({
    setupDone: true, launchOnStartup: false, startMinimized: false, clipsDir,
    hotkeys: [], sessions: [{ id: 'main', name: 'Test', source: null, autoArm: false }],
    captureMic: false, captureSystemAudio: false, language: 'es',
  }))
  await fs.writeFile(path.join(profile, 'migrations.json'), '["mic-on-1.3"]')
  const executable = process.env.CLIPPER_ELECTRON_PATH || require('electron')
  child = spawn(executable, [root, '--remote-debugging-port=0', '--hidden'], {
    env: { ...process.env, CLIPPER_TEST_DATA: profile }, windowsHide: true,
    stdio: ['ignore', 'ignore', 'pipe'],
  })
  child.on('error', error => { logs += error.stack })
  child.stderr.on('data', data => { logs += data })
  let endpoint
  for (let i = 0; i < 120; i++) {
    endpoint = /DevTools listening on (ws:\/\/[^\s]+)/.exec(logs)?.[1]
    if (endpoint) break
    if (child.exitCode !== null) throw Error(`Electron exited: ${logs}`)
    await pause(250)
  }
  if (!endpoint) throw Error(`No debugging endpoint: ${logs}`)
  browser = await chromium.connectOverCDP(endpoint)
  for (let i = 0; i < 80; i++) {
    page = browser.contexts()[0].pages().find(p => p.url().startsWith('app:'))
    if (page) break
    await pause(250)
  }
  assert.ok(page, 'Electron renderer must load')
  page.on('pageerror', error => errors.push(error.message))
  await page.waitForSelector('.ci-settings')
  // Desktop mode is shown only once the provider has loaded settings/sources
  // and published its initial idle tray state.
  await page.locator('aside').getByText(/^escritorio$/i).waitFor()
  assert.equal((await invoke('inputs:status')).enabled, false)
  if (!process.env.CLIPPER_TEST_VIEWER_ONLY) {
    await invoke('inputs:enable', true); await invoke('tray:state', true, 'Input test')
    for (let i = 0; i < 50; i++) {
      // The provider initially publishes its idle tray state as it finishes
      // loading. This test arms directly, without a renderer-owned session.
      await invoke('tray:state', true, 'Input test')
      if ((await invoke('inputs:status')).recording) break
      await pause(100)
    }
    const recordingStatus = await invoke('inputs:status')
    assert.equal(recordingStatus.recording, true, JSON.stringify(recordingStatus))
    console.log('PASS opt-in, isolated worker and capture startup')
  }
  let saved
  if (process.env.CLIPPER_TEST_NATIVE === '1') {
    const source = (await invoke('sources:list')).find(s => s.type === 'screen')
    assert.equal(await invoke('native:available'), true)
    const started = await invoke('native:start', 'input-test', {
      displayId: source.displayId, width: source.width, height: source.height,
      fps: 30, bitrateMbps: 3, maxSeconds: 12,
    })
    assert.equal(started.ok, true, JSON.stringify(started))
    await pause(3500)
    saved = await invoke('native:save', {
      sessionId: 'input-test', endWall: Date.now(), durationSec: 3,
      source: { type: 'screen', name: 'Input test' },
    })
    await invoke('native:stop', 'input-test')
    const track = JSON.parse(await fs.readFile(path.join(clipsDir, saved.inputsFile)))
    assert.ok(track.frames.length > 1); assert.ok(track.durationMs >= 2900)
    console.log('PASS real native recording with a separate input track')
  } else {
    execFileSync(require('ffmpeg-static'), [
      '-y', '-hide_banner', '-loglevel', 'error', '-f', 'lavfi', '-i',
      'color=c=0x172131:s=640x360:d=3', '-f', 'lavfi', '-i', 'sine=frequency=440:duration=3',
      '-c:v', 'libx264', '-pix_fmt', 'yuv420p', '-c:a', 'aac', '-shortest',
      path.join(clipsDir, 'input-test.mp4'),
    ], { windowsHide: true })
    saved = {
      id: 'input-test', fileName: 'input-test.mp4', inputsFile: 'input-test.inputs.json',
      title: 'Input test', displayName: 'Input test', createdAt: new Date().toISOString(),
      durationSec: 3, source: { type: 'screen', name: 'Test' }, format: 'mp4',
      sizeBytes: (await fs.stat(path.join(clipsDir, 'input-test.mp4'))).size,
    }
    await fs.writeFile(path.join(clipsDir, 'index.json'), JSON.stringify([saved]))
  }
  const keyboard = neutral(); keyboard.keys = [87, 65, 160, 112, 97, 269, 49, 50, 53]
  keyboard.mouse = { buttons: [0,3,4], dx: 21, dy: -12, wheel: 120 }
  const controller = neutral()
  controller.pads = [{ id: 0, buttons: 4096 | 512 | 1 | 64, lt: 200, rt: 140, lx: .7, ly: .4, rx: -.3, ry: .5, kind: 'dualsense', extra: { guide: true, touchpad: true, mute: true } }]
  await fs.writeFile(path.join(clipsDir, saved.inputsFile), JSON.stringify({
    version: 1, durationMs: 3000, frames: [
      { t: 0, state: neutral() }, { t: 400, state: keyboard },
      { t: 1000, state: neutral() }, { t: 1500, state: controller }, { t: 2200, state: neutral() },
    ],
  }))
  await page.reload(); await page.waitForSelector('.ci-settings')
  await page.getByRole('button', { name: saved.title, exact: true }).click({ force: true })
  await page.waitForSelector('.ci-toggle:not([disabled])')
  assert.equal(await page.locator('.ci-overlay').isVisible(), false)
  const digest = async () => createHash('sha256').update(await fs.readFile(path.join(clipsDir, saved.fileName))).digest('hex')
  const before = await digest()
  await page.locator('.ci-toggle').click()
  assert.equal(await page.locator('.ci-canvas').isVisible(), true)
  assert.equal(await page.locator('.ci-canvas').getAttribute('data-mouse-buttons'),'0,1,2,3,4')
  const video = page.locator('.clip-stage-video video')
  await video.evaluate(v => { v.pause(); v.currentTime = .6 })
  await pause(150); await page.screenshot({ path: path.join(artifacts, 'keyboard-overlay.png') })
  for (const [width,height] of [[960,600],[1266,760],[1600,600],[970,1120]]) {
    await page.setViewportSize({width,height})
    await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve()))))
    const fits = await video.evaluate(v => {
      const r=v.getBoundingClientRect(), map=document.querySelector('.ci-overlay').getBoundingClientRect()
      const scale=Math.min(r.width/v.videoWidth,r.height/v.videoHeight)
      const x=r.x+(r.width-v.videoWidth*scale)/2,y=r.y+(r.height-v.videoHeight*scale)/2
      return getComputedStyle(v).objectFit==='contain' && r.height>=innerHeight*.4 &&
        r.y>=0 && r.bottom<=innerHeight && map.x>=x-1 && map.y>=y-1 &&
        map.right<=x+v.videoWidth*scale+1 && map.bottom<=y+v.videoHeight*scale+1
    })
    assert.ok(fits, 'Complete picture and inputs at '+width+'x'+height)
  }
  await page.setViewportSize({width:1280,height:800})
  await pause(250)
  console.log('PASS short, portrait, windowed and ultrawide viewer layouts')
  await page.getByLabel('Diseño de teclado').selectOption('full')
  await page.locator('[data-keyboard="full"]').waitFor()
  for (const code of keyboard.keys) assert.equal(await page.locator(`[data-key="${code}"]`).getAttribute('data-pressed'), 'true')
  assert.ok(await page.locator('[data-key]').count() >= 104)
  const customColor='#dd55ff'
  await page.getByLabel('Color de pulsación').evaluate((input,color)=>{input.value=color;input.dispatchEvent(new Event('input',{bubbles:true}))},customColor)
  assert.equal(await page.locator('[data-key="87"] rect').getAttribute('fill'),customColor)
  for(const layout of ['gaming','sixty','full']){
    await page.getByLabel('Diseño de teclado').selectOption(layout)
    await page.locator(`[data-keyboard="${layout}"]`).waitFor()
    for(const code of [49,50,53,87,65,160])assert.equal(await page.locator(`[data-key="${code}"]`).getAttribute('data-pressed'),'true')
    for(const code of [3,4]){const thumb=page.locator(`[data-mouse-button="${code}"]`);assert.equal(await thumb.getAttribute('data-pressed'),'true');assert.equal(await thumb.getAttribute('fill'),customColor)}
    if(layout==='sixty'){assert.equal(await page.locator('[data-key]').count(),61);assert.equal(await page.locator('[data-key="112"]').count(),0)}
    await page.getByLabel('Tamaño del mapa').fill(layout==='full'?'85':'75')
    await page.screenshot({path:path.join(artifacts,`keyboard-${layout}-color.png`)})
  }
  await page.getByLabel('Tamaño del mapa').fill('85')
  await page.screenshot({ path: path.join(artifacts, 'keyboard-full.png') })
  await video.evaluate(v => { v.currentTime = 1.8 })
  await page.getByLabel('Estilo de control').selectOption('xbox')
  await page.getByLabel('Tamaño del mapa').fill('45')
  await page.locator('[data-skin="xbox"]').waitFor()
  assert.equal(await page.locator('[data-trigger="lt"]').getAttribute('data-value'), '78')
  assert.equal(await page.locator('[data-trigger="rt"]').getAttribute('data-value'), '55')
  assert.equal(await page.locator('[data-skin="xbox"]').evaluate(svg=>svg.textContent.includes('%')),false,'No external textual trigger percentage')
  assert.equal(await page.locator('[data-trigger="lt"]').evaluate(n=>n.tagName),'path')
  assert.equal(await page.locator('[data-skin="xbox"] stop').first().getAttribute('stop-color'),customColor)
  const stickCenters = () => page.locator('[data-stick]').evaluateAll(nodes => ['left','right'].map(side => {const r=nodes.find(n=>n.dataset.stick===side).getBoundingClientRect();return {x:r.x+r.width/2,y:r.y+r.height/2} }))
  const xboxSticks = await stickCenters()
  await page.screenshot({ path: path.join(artifacts, 'controller-overlay.png') })
  assert.ok(xboxSticks[0].y < xboxSticks[1].y - 10, 'Xbox left stick sits above right stick')
  await pause(150); await page.screenshot({ path: path.join(artifacts, 'controller-overlay.png') })
  await page.getByLabel('Estilo de control').selectOption('ps')
  await page.locator('[data-skin="ps"]').waitFor()
  const psSticks = await stickCenters()
  assert.ok(Math.abs(psSticks[0].y-psSticks[1].y) < 10, 'DualSense sticks are symmetric')
  assert.equal(await page.locator('[data-skin="ps"] [id="path1875"]').getAttribute('data-pressed'), 'true')
  assert.equal(await page.locator('[data-skin="ps"]').evaluate(svg=>svg.textContent.includes('%')),false)
  assert.equal(await page.locator('[data-skin="ps"] [id="path1875"]').evaluate(n=>n.style.fill),'rgb(221, 85, 255)')
  await page.getByRole('button',{name:'Restablecer color menta'}).click()
  assert.equal(await page.getByLabel('Color de pulsación').inputValue(),'#8cf5b5')
  await page.getByLabel('Color de pulsación').evaluate((input,color)=>{input.value=color;input.dispatchEvent(new Event('input',{bubbles:true}))},customColor)
  await page.getByLabel('Posición del mapa').selectOption('right')
  await page.screenshot({ path: path.join(artifacts, 'controller-ps5.png') })
  await page.locator('.ci-edit').click()
  const overlay=page.locator('.ci-overlay'), start=await overlay.boundingBox()
  await page.mouse.move(start.x+start.width/2,start.y+start.height/2)
  await page.mouse.down();await page.mouse.move(start.x+start.width/2-70,start.y+start.height/2-25,{steps:5});await page.mouse.up()
  assert.equal(await page.getByLabel('Posición del mapa').inputValue(),'free')
  assert.ok((await overlay.boundingBox()).x < start.x-30)
  await overlay.press('ArrowLeft');await overlay.press('+')
  await page.getByLabel('Tamaño del mapa').fill('30')
  const moved=await overlay.boundingBox()
  const handle=await page.locator('.ci-resize').boundingBox()
  await page.mouse.move(handle.x+handle.width/2,handle.y+handle.height/2);await page.mouse.down();await page.mouse.move(handle.x+handle.width/2+35,handle.y+handle.height/2+25,{steps:5});await page.mouse.up()
  assert.ok((await overlay.boundingBox()).width>moved.width,'Drag handle resizes overlay')
  await overlay.press('Escape')
  assert.equal(await page.locator('.ci-edit').getAttribute('aria-pressed'),'false')
  await page.getByLabel('Tamaño del mapa').fill('100')
  const size=await overlay.boundingBox(),screen=await video.boundingBox()
  assert.ok(size.x>=screen.x&&size.y>=screen.y&&size.x+size.width<=screen.x+screen.width+1&&size.y+size.height<=screen.y+screen.height+1,'Maximum size stays inside picture')
  await page.getByLabel('Tamaño del mapa').fill('55')
  const stored=await overlay.boundingBox()
  await page.locator('.ci-toggle').click()
  assert.equal(await overlay.isVisible(), false)
  await page.reload();await page.waitForSelector('.ci-settings')
  await page.getByRole('button', { name: saved.title, exact: true }).click({ force: true })
  await page.waitForSelector('.ci-toggle:not([disabled])')
  assert.equal(await page.locator('.ci-overlay').isVisible(),false)
  assert.equal(await page.getByLabel('Estilo de control').inputValue(),'ps')
  assert.equal(await page.getByLabel('Posición del mapa').inputValue(),'free')
  assert.equal(await page.getByLabel('Tamaño del mapa').inputValue(),'55')
  assert.equal(await page.getByLabel('Color de pulsación').inputValue(),customColor)
  await page.locator('.ci-toggle').click();await page.getByLabel('Tipo de mapa').selectOption('pad')
  await page.waitForFunction(()=>document.querySelector('.clip-stage-video video')?.readyState>=2)
  await page.waitForFunction(({x,width})=>{const r=document.querySelector('.ci-overlay').getBoundingClientRect();return Math.abs(r.x-x)<2&&Math.abs(r.width-width)<2},stored)
  const reopened=await page.locator('.ci-overlay').boundingBox()
  assert.ok(Math.abs(reopened.x-stored.x)<2&&Math.abs(reopened.width-stored.width)<2,'Layout persists across reopening')
  await page.getByRole('button',{name:'Pantalla completa',exact:true}).click()
  await page.waitForFunction(()=>!!document.fullscreenElement)
  await pause(200)
  const fullOverlay=await page.locator('.ci-overlay').boundingBox(),fullVideo=await page.locator('.clip-stage-video video').boundingBox()
  assert.ok(fullOverlay.x>=fullVideo.x&&fullOverlay.y>=fullVideo.y&&fullOverlay.x+fullOverlay.width<=fullVideo.x+fullVideo.width+1&&fullOverlay.y+fullOverlay.height<=fullVideo.y+fullVideo.height+1,'Fullscreen keeps overlay within video')
  await page.evaluate(()=>document.exitFullscreen())
  assert.equal(before, await digest())
  console.log('PASS hidden overlay, toggle, keyboard/controller maps, seek and unchanged video')
  await page.getByLabel('Tipo de mapa').selectOption('kbm')
  await page.getByLabel('Posición del mapa').selectOption('free')
  await page.getByLabel('Diseño de teclado').selectOption('compact')
  await video.evaluate(v=>{v.pause();v.currentTime=.65})
  const expectedBounds = await video.evaluate(v=>{
    const video=v.getBoundingClientRect(),map=document.querySelector('.ci-overlay').getBoundingClientRect()
    if (getComputedStyle(v).objectFit !== 'contain') throw Error('The player must show the entire picture')
    const width=Math.min(video.width,video.height*v.videoWidth/v.videoHeight),height=width*v.videoHeight/v.videoWidth
    const x=(map.left-video.left-(video.width-width)/2)*640/width
    const y=(map.top-video.top-(video.height-height)/2)*360/height
    return {x,y,right:x+map.width*640/width,bottom:y+map.height*360/height}
  })
  const save = page.getByRole('button',{name:'Guardar cambios',exact:true})
  const savedFile = () => page.waitForFunction(() => {
    const v = document.querySelector('.clip-stage-video video')
    return v?.dataset.savedEdit === 'true' && v.readyState >= 2 && !v.currentSrc.includes('&edit=1')
  }, null, { timeout: 70000 })
  await save.click()
  await savedFile()
  const baked = path.join(clipsDir, saved.fileName)
  assert.notEqual(before, await digest(), 'Saving replaces the file at its original path')
  const extract = (file,t) => execFileSync(require('ffmpeg-static'), [
    '-hide_banner','-loglevel','error','-ss',String(t),'-i',file,'-vf','scale=640:360',
    '-frames:v','1','-pix_fmt','rgb24','-f','rawvideo','pipe:1',
  ],{windowsHide:true,maxBuffer:2*1024*1024})
  const highlightBounds = pixels => {
    let count=0,minX=640,minY=360,maxX=0,maxY=0
    for(let i=0;i<pixels.length;i+=3)if(pixels[i]>138&&pixels[i+1]<134&&pixels[i+2]>160&&pixels[i+2]>pixels[i+1]*1.5){
      const pixel=i/3,x=pixel%640,y=Math.floor(pixel/640)
      minX=Math.min(minX,x);minY=Math.min(minY,y);maxX=Math.max(maxX,x);maxY=Math.max(maxY,y);count++
    }
    return {count,minX,minY,maxX,maxY}
  }
  const freeHighlight=highlightBounds(extract(baked,.65))
  assert.ok(freeHighlight.count>60&&freeHighlight.minX>=expectedBounds.x-2&&freeHighlight.minY>=expectedBounds.y-2&&
    freeHighlight.maxX<=expectedBounds.right+2&&freeHighlight.maxY<=expectedBounds.bottom+2,
    JSON.stringify({freeHighlight,expectedBounds}))
  await page.getByRole('button',{name:'Editar original',exact:true}).click()
  await page.waitForSelector('.ci-save:not([disabled])')
  assert.equal(await page.locator('.ci-overlay').isVisible(), true)
  await page.getByLabel('Tipo de mapa').selectOption('auto')
  await page.getByLabel('Diseño de teclado').selectOption('full')
  await page.getByLabel('Posición del mapa').selectOption('right')
  await page.getByLabel('Tamaño del mapa').fill('45')
  for (let n=0;n<5;n++) await page.getByRole('slider',{name:'Inicio',exact:true}).press('ArrowRight')
  await save.click()
  await savedFile()
  const keyHighlight=highlightBounds(extract(baked,.15))
  const padHighlight=highlightBounds(extract(baked,1.25))
  assert.ok(keyHighlight.count>60&&keyHighlight.minX>335,JSON.stringify(keyHighlight))
  assert.ok(padHighlight.count>60&&padHighlight.minX>335,JSON.stringify(padHighlight))
  assert.ok(highlightBounds(extract(baked,.6)).count<20,'Highlight is absent between presses')
  assert.ok(Math.abs(await video.evaluate(v=>v.duration)-2.5)<.12,'Saving applies the selected trim')
  await page.getByRole('button',{name:'Restaurar original',exact:true}).click()
  await page.waitForSelector('video[data-saved-edit=false]')
  assert.equal(before,await digest(),'Restoring recovers the exact original file')
  const originalTrack = await invoke('inputs:read', saved.fileName)
  assert.deepEqual(originalTrack.frames[1].state.keys,keyboard.keys)
  assert.deepEqual(originalTrack.frames[3].state.pads,controller.pads)
  console.log('PASS save in place, re-edit with keyboard and PS5, and restore the original')
  await page.waitForSelector('.ci-save:not([disabled])')
  await page.getByRole('button',{name:'Computadora',exact:true}).click()
  await save.click()
  await savedFile()
  assert.equal(highlightBounds(extract(baked,.65)).count,0,'Hidden inputs do not appear in the saved file')
  const audio = execFileSync(require('ffmpeg-static'), [
    '-hide_banner','-loglevel','error','-i',baked,'-vn','-f','s16le','pipe:1',
  ],{windowsHide:true,maxBuffer:2*1024*1024})
  assert.ok(audio.length>0 && audio.every(byte=>byte===0),'Saved file uses the muted audio mix')
  await page.getByRole('button',{name:'Restaurar original',exact:true}).click()
  await page.waitForSelector('video[data-saved-edit=false]')
  assert.equal(before,await digest())
  const renamed = await invoke('clips:rename-file', saved.id, 'input-test-renamed')
  assert.equal(renamed.inputsFile, 'input-test-renamed.inputs.json')
  const trimmed = await invoke('clips:trim', { id: renamed.id, startSec: .5, endSec: 2.5, mode: 'new' })
  const cut = JSON.parse(await fs.readFile(path.join(clipsDir, trimmed.inputsFile)))
  assert.equal(cut.durationMs, 2000); assert.deepEqual(cut.frames[0].state.keys, keyboard.keys)
  assert.equal(cut.frames.find(f => f.state.pads.length).t, 1000)
  const overwritten = await invoke('clips:trim', { id: trimmed.id, startSec: .5, endSec: 1.5, mode: 'overwrite' })
  const cut2 = JSON.parse(await fs.readFile(path.join(clipsDir, overwritten.inputsFile)))
  assert.equal(cut2.durationMs, 1000); assert.equal(cut2.frames.find(f => f.state.pads.length).t, 500)
  await invoke('clips:delete', overwritten.id)
  await assert.rejects(fs.access(path.join(clipsDir, overwritten.inputsFile)))
  await invoke('inputs:enable', false)
  assert.equal((await invoke('inputs:status')).recording, false)
  assert.equal(JSON.parse(await fs.readFile(path.join(profile, 'input-settings.json'))).enabled, false)
  assert.deepEqual(errors, [])
  console.log('PASS sidecar rename, trims, deletion, persisted disable and no renderer errors')
}
main().catch(error => { console.error(error, logs.slice(-5000)); process.exitCode = 1 }).finally(async () => {
  try { if (page) await Promise.race([invoke('test:quit'), pause(3000)]) } catch {}
  if (child) { await pause(1000); child.kill() }
  if (browser) await browser.close().catch(() => {})
  if (profile) console.log('Isolated test profile:', profile)
})
