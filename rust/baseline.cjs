// Run on Windows with an isolated Clipper 2.2.0 build. The optional --extended mode enables system and per-app audio only.
const {chromium}=require(process.env.CLIPPER_PLAYWRIGHT_MODULE||'playwright')
const fs=require('node:fs/promises'),path=require('node:path'),os=require('node:os'),{spawn,execFileSync}=require('node:child_process')
const layers=process.argv.includes('--extended')
const sleep=ms=>new Promise(r=>setTimeout(r,ms))
let profile,app,page,browser
const invoke=(channel,...args)=>page.evaluate(([channel,args])=>window.clipper.invoke(channel,...args),[channel,args])
const run=(phase,secs=16)=>new Promise((resolve,reject)=>{
 const p=spawn('python',[path.join(__dirname,'measure.py'),String(app.pid),String(secs),path.resolve('.test-artifacts','old-'+phase+'.json')],{windowsHide:true,stdio:'inherit'})
 p.on('exit',code=>code?reject(Error('sampler')):resolve())
})
async function main(){
 profile=await fs.mkdtemp(path.join(os.tmpdir(),'clipper-baseline-'))
 await fs.mkdir(path.resolve(".test-artifacts"),{recursive:true})
 const clipsDir=path.join(profile,'clips')
 await fs.mkdir(clipsDir)
 const fileName='Pattern.mp4'
 execFileSync(require('ffmpeg-static'),['-v','error','-f','lavfi','-i','testsrc2=size=1920x1080:rate=60:duration=22','-c:v','libx264','-preset','ultrafast','-threads','4','-b:v','12M','-pix_fmt','yuv420p',path.join(clipsDir,fileName)],{windowsHide:true})
 const fixture={id:'pattern',title:'Benchmark',createdAt:new Date().toISOString(),fileName,source:{type:'screen',name:'Test'},format:'mp4',durationSec:22,sizeBytes:(await fs.stat(path.join(clipsDir,fileName))).size}
 await fs.writeFile(path.join(clipsDir,'index.json'),JSON.stringify([fixture]))
 const settings={clipsDir,setupDone:true,soundCue:false,language:'es',fps:60,videoBitrateMbps:12,captureMic:false,captureSystemAudio:layers,captureAppAudio:layers,sessions:[{id:'dummy',autoArm:false,source:null}],hotkeys:[]}
 await fs.writeFile(path.join(profile,'settings.json'),JSON.stringify(settings))
 await fs.writeFile(path.join(profile,'migrations.json'),'["mic-on-1.3"]')
 app=spawn(process.env.CLIPPER_ELECTRON_PATH,['--hidden','--remote-debugging-port=0'],{env:{...process.env,CLIPPER_TEST_DATA:profile},windowsHide:true,stdio:['ignore','ignore','pipe']})
 let logs=''
 app.stderr.on('data',b=>logs+=b)
 for(let i=0;i<200&&!logs.includes('DevTools listening on ws:');i++)await sleep(100)
 browser=await chromium.connectOverCDP(/DevTools listening on (ws:\/\/\S+)/.exec(logs)[1])
 for(let i=0;i<120&&!page;i++){page=browser.contexts()[0].pages().find(p=>p.url().startsWith('app:'));await sleep(100)}
 await page.locator('aside').waitFor()
 await sleep(3500)
 if(!process.env.PLAY_ONLY&&!layers)await run('idle')
 const screens=(await invoke('sources:list')).filter(s=>s.type==='screen').sort((a,b)=>b.width-a.width).map(s=>({...s,thumbnail:null,appIcon:null}))
 for(const count of (process.env.PLAY_ONLY?[]:layers?[2]:[1,2])){
   const sessions=screens.slice(0,count).map((source,i)=>({id:'monitor'+i,name:'M'+i,source,autoArm:true}))
   const hotkeys=sessions.map((s,i)=>({id:s.id,accelerator:'Ctrl+Shift+F'+(17+i),action:'clip',durationSec:layers?120:30,sessionId:s.id,pinned:true,target:s.source}))
   await invoke('settings:save',{...settings,sessions,hotkeys})
   await page.reload()
   await page.locator('aside').waitFor()
   for(let i=0;i<80;i++){if((await invoke('native:status')).filter(h=>h.status==='recording').length===count)break;await sleep(250)}
   console.log('armed', (await invoke('native:status')).map(h=>[h.status,h.source?.width]))
   if(layers){await sleep(8000); await run('layers',30);return}
   await sleep(5000)
   await run('capture'+count,count===2?27:16)
   if(count===2){
     const stats=run('save',6)
     await sleep(900)
     const start=Date.now()
     await invoke('test:hotkey',hotkeys[0].accelerator)
     for(let i=0;i<120;i++){if((await invoke('clips:list')).length>1)break;await sleep(100)}
     console.log('save elapsed',Date.now()-start,(await invoke('clips:list')).map(c=>[c.durationSec,c.sizeBytes]))
     await stats
   }
 }
 if(!process.env.PLAY_ONLY)await page.getByRole('button',{name:'Parar',exact:true}).click()
 await sleep(3000)
 await page.getByRole('button',{name:'Benchmark',exact:true}).click()
 await page.waitForFunction(()=>document.querySelector('.clip-stage-video video')?.readyState>=2)
 await sleep(1300)
 await page.locator('.clip-stage-video video').evaluate(v=>{v.muted=true;return v.play()})
 await page.waitForFunction(()=>document.querySelector('.clip-stage-video video')?.currentTime>0)
 await run('play')
 console.log('playback',await page.locator('.clip-stage-video video').evaluate(v=>[v.currentTime,v.getVideoPlaybackQuality().totalVideoFrames,v.getVideoPlaybackQuality().droppedVideoFrames]))
}
main().catch(e=>{console.error(e);process.exitCode=1}).finally(async()=>{try{await invoke('test:quit')}catch{}await browser?.close().catch(()=>{});await sleep(1500);if(app?.exitCode===null)app.kill();if(profile)await fs.rm(profile,{recursive:true,force:true,maxRetries:5})})
