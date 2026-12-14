"""Run with Python + Pillow after a release build with ffmpeg.exe beside Clipper.exe.
Uses synthetic clips and isolated profiles. No screen capture, microphone or input history.
"""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

from PIL import Image

BIN = Path(__file__).resolve().parent / 'target' / 'release'


def check(width, height, small):
    with tempfile.TemporaryDirectory(prefix='clipper-viewer-') as folder:
        profile = Path(folder)
        clips = profile / 'clips'
        clips.mkdir()
        config = dict(language='es', layoutTest='editor', clipsDir=str(clips),
                      captureMic=False, captureSystemAudio=False, captureAppAudio=False,
                      rustInputs=False, sessions=[dict(id='test', autoArm=False,
                      source=dict(type='screen', width=1920, height=1080))], hotkeys=[])
        (profile / 'settings.json').write_text(json.dumps(config))
        video = clips / 'pattern.mp4'
        # A magenta outline makes cropping detectable even when the picture stays proportional.
        pattern = (f'color=black:size={width}x{height}:rate=15:duration=6,'
                   'drawbox=color=magenta:t=32')
        subprocess.run([BIN / 'ffmpeg.exe', '-v', 'error', '-f', 'lavfi', '-i', pattern,
                        '-c:v', 'libx264', '-preset', 'ultrafast', '-threads', '3', video],
                       creationflags=subprocess.CREATE_NO_WINDOW, check=True)
        row = dict(id='pattern', fileName=video.name, title='Pattern', durationSec=6,
                   sizeBytes=video.stat().st_size, createdAt='2026-12-14T00:00:00Z')
        (clips / 'index.json').write_text(json.dumps([row]))
        env = dict(os.environ, CLIPPER_TEST_DATA=folder, CLIPPER_TEST_SCREEN='1')
        env.pop('CLIPPER_TEST_SMALL', None)
        if small:
            env['CLIPPER_TEST_SMALL'] = '1'
        step = profile / 'step'
        step.write_text('play')
        app = subprocess.Popen([BIN / 'Clipper.exe', '--bench'], env=env,
                               creationflags=subprocess.CREATE_NO_WINDOW)
        try:
            image = profile / 'ui.png'
            timeout = time.monotonic() + 15
            while time.monotonic() < timeout and app.poll() is None:
                try:
                    with Image.open(image) as raw:
                        frame = raw.convert('RGB')
                    break
                except OSError:
                    time.sleep(.1)
            else:
                raise RuntimeError('No viewer frame')
        finally:
            step.write_text('exit')
            try:
                app.wait(6)
            except subprocess.TimeoutExpired:
                app.terminate()
                app.wait()
        # Exclude the timeline below the movie by selecting the longest vertical
        # run of rows that contain magenta.
        pixels = frame.load()
        lines = []
        for y in range(frame.height):
            xs = [x for x in range(frame.width) if pixels[x,y][0] > 170
                  and pixels[x,y][1] < 80 and pixels[x,y][2] > 170]
            if xs:
                if not lines or lines[-1][-1][0] != y-1:
                    lines.append([])
                lines[-1].append((y, xs))
        assert lines, 'Video absent'
        band = max(lines, key=len)
        left, right = min(xs[0] for _, xs in band), max(xs[-1] for _, xs in band)
        w, h = right-left+1, len(band)
        assert h > 80 and w > 40
        assert abs(w-width*h/height) < 4, (w,h,width,height)
        assert any(len(xs) > .9*w for _, xs in band[:5]), 'Top cropped'
        assert any(len(xs) > .9*w for _, xs in band[-5:]), 'Bottom cropped'
        center = band[h//2][1]
        assert center[0] <= left+2 and center[-1] >= right-2, 'Sides cropped'
        print(f'{width}x{height} in {frame.size} -> {w}x{h}', flush=True)


if __name__ == '__main__':
    for size in [(1920,1080), (1920,800), (720,1280)]:
        for compact in (False, True):
            check(*size, compact)
