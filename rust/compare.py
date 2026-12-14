"""Reproduce the Windows two-display test in an isolated profile. Does not change personal settings."""
import tempfile, subprocess, os, sys, pathlib, json, time, psutil
from measure import measure
P=pathlib.Path
root=P(__file__).resolve().parents[1]
out=root/'.test-artifacts'
out.mkdir(exist_ok=True)
exe=root/'rust/target/release/Clipper.exe'
ffmpeg=exe.with_name('ffmpeg.exe')
def wait(test, timeout=15):
    start=time.monotonic()
    while not test():
        if app.poll() is not None or time.monotonic()-start>timeout:
            log=d/'rust-error.log'
            raise RuntimeError(str((app.poll(),list(d.glob('*')),log.read_text() if log.exists() else 'timeout')))
        time.sleep(.05)
def stage(phase):
    (d/'step').write_text(phase)
    wait(lambda:(d/'done').exists() and (d/'done').read_text()==phase)
def sample(phase,secs):
    data=measure(app.pid,secs)
    (out/('new-'+phase+'.json')).write_text(json.dumps(data))
    print(phase,data['processes'],{k:v for k,v in data['mean'].items() if v>0},flush=True)
with tempfile.TemporaryDirectory(prefix='clipper-native-test-') as folder:
    d=P(folder)
    clips=d/'clips'
    clips.mkdir()
    cfg={'clipsDir':str(clips),'captureMic':False,'captureAppAudio':False,'captureSystemAudio':False,'rustInputs':False,'videoBitrateMbps':12,'fps':60,'sessions':[],'hotkeys':[]}
    for i,(w,h) in enumerate([(1920,1080),(1366,768)]):
        cfg['sessions'].append(dict(id=str(i),source=dict(type='screen',width=w,height=h),autoArm=False))
        cfg['hotkeys'].append(dict(id=str(i),sessionId=str(i),durationSec=30,action='clip',isDefault=i==0,accelerator='Ctrl+Shift+F'+str(17+i)))
    extended='--extended' in sys.argv
    if extended:
        cfg.update(captureSystemAudio=True,captureAppAudio=True)
        for key in cfg['hotkeys']: key['durationSec']=120
    (d/'settings.json').write_text(json.dumps(cfg))
    src=clips/'Pattern.mp4'
    subprocess.run([str(ffmpeg),'-v','error','-f','lavfi','-i','testsrc2=size=1920x1080:rate=60:duration=22','-c:v','libx264','-preset','ultrafast','-threads','4','-b:v','12M','-pix_fmt','yuv420p',str(src)],creationflags=0x08000000,check=True)
    index=clips/'index.json'
    index.write_text(json.dumps([dict(id='pattern',fileName=src.name,title='Benchmark',durationSec=22,sizeBytes=src.stat().st_size,createdAt='2026-12-14T00:00:00Z')]))
    app=subprocess.Popen([str(exe),'--bench'],env=dict(os.environ,CLIPPER_TEST_DATA=str(d)),creationflags=0x08000000)
    try:
        if '--play-only' in sys.argv:
            stage('play')
            time.sleep(1.4)
            sample('play-only',16)
            stage('exit')
            print('Presented, skipped, position', (d/'frames').read_text(),flush=True)
            app.wait(8)
            sys.exit(0)
        stage('idle')
        if extended:
            stage('two')
            time.sleep(8)
            sample('layers',30)
            stage('stop')
            stage('exit')
            app.wait(8)
            sys.exit(0)
        time.sleep(3.5)
        sample('idle',16)
        stage('one')
        time.sleep(5)
        sample('capture1',16)
        stage('two')
        time.sleep(5)
        sample('capture2',27)
        import threading
        def save():
            time.sleep(.9)
            start=time.monotonic()
            stage('save')
            wait(lambda:len(json.loads(index.read_text(encoding='utf-8')))>1)
            print('Saved',time.monotonic()-start,json.loads(index.read_text(encoding='utf-8'))[-1]['durationSec'],flush=True)
        t=threading.Thread(target=save)
        t.start()
        sample('save',6)
        t.join()
        assert len(json.loads(index.read_text(encoding='utf-8')))==2
        # Terminate only the first test encoder, then verify a fresh,
        # playable clip from this source, not merely a replacement PID.
        target=next(p for p in psutil.Process(app.pid).children()
                    if p.name().lower()=='ffmpeg.exe' and any('output_idx=0:' in arg for arg in p.cmdline()))
        start=time.monotonic()
        target.kill()
        target.wait(5)
        stage('one')
        recovered=time.monotonic()-start
        time.sleep(4)
        stage('save')
        wait(lambda:len(json.loads(index.read_text(encoding='utf-8')))==3)
        clip=json.loads(index.read_text(encoding='utf-8'))[-1]
        subprocess.run([str(ffmpeg),'-v','error','-xerror','-i',str(clips/clip['fileName']),'-f','null','-'],
                       check=True,creationflags=0x08000000)
        print('Recovery',recovered,clip['durationSec'],flush=True)
        stage('stop')
        time.sleep(3)
        stage('play')
        time.sleep(1.4)
        sample('play',16)
        stage('exit')
        print('Presented, skipped, position', (d/'frames').read_text(),flush=True)
        app.wait(8)
    finally:
        if app.poll() is None:
            (d/'step').write_text('exit')
            try: app.wait(6)
            except subprocess.TimeoutExpired: app.terminate(); app.wait()
        time.sleep(.5)
