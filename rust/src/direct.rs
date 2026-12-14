//! The normal preview goes straight to a child HWND. For interactive maps
//! and custom audio the player falls back to the composited editor.
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::{
    core::{implement, w, Interface, BSTR},
    Win32::{
        Foundation::{HANDLE, HWND, RECT},
        Media::MediaFoundation::*,
        System::{Com::*, Threading::SetEvent},
        UI::WindowsAndMessaging::*,
    },
};
#[implement(IMFMediaEngineNotify)]
struct Callback(Arc<AtomicBool>);
impl IMFMediaEngineNotify_Impl for Callback_Impl {
    fn EventNotify(&self, event: u32, param: usize, _: u32) -> windows::core::Result<()> {
        if event == MF_MEDIA_ENGINE_EVENT_ERROR.0 as u32 {
            self.0.store(true, Ordering::Relaxed)
        }
        if event == MF_MEDIA_ENGINE_EVENT_NOTIFYSTABLESTATE.0 as u32 {
            unsafe { SetEvent(HANDLE(param as _))? }
        }
        Ok(())
    }
}
struct Surface(HWND);
impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
            let _ = MFShutdown();
        }
    }
}
pub struct Direct {
    engine: IMFMediaEngineEx,
    window: Surface,
    failed: Arc<AtomicBool>,
    rect: [i32; 4],
    pending: Option<(f64, bool, f64, f64)>,
    opened: Instant,
}
impl Drop for Direct {
    fn drop(&mut self) {
        unsafe {
            let _ = self.engine.Shutdown();
        }
    }
}
impl Direct {
    pub fn open(path: &Path, parent: HWND) -> Result<Self> {
        unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_NOPARENTNOTIFY,
                w!("STATIC"),
                None,
                WS_CHILD | WS_CLIPSIBLINGS | WS_DISABLED,
                0,
                0,
                1,
                1,
                Some(parent),
                None,
                None,
                None,
            )?;
            if let Err(e) = MFStartup(MF_VERSION, MFSTARTUP_FULL) {
                let _ = DestroyWindow(hwnd);
                return Err(e.into());
            }
            let window = Surface(hwnd);
            let fact: IMFMediaEngineClassFactory =
                CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)?;
            let mut a = None;
            MFCreateAttributes(&mut a, 2)?;
            let a = a.context("Media Engine")?;
            let failed = Arc::new(AtomicBool::new(false));
            let notify: IMFMediaEngineNotify = Callback(failed.clone()).into();
            a.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &notify)?;
            a.SetUINT64(&MF_MEDIA_ENGINE_PLAYBACK_HWND, hwnd.0 as u64)?;
            let engine: IMFMediaEngineEx = fact.CreateInstance(0, &a)?.cast()?;
            engine.SetSource(&BSTR::from(path.to_string_lossy().as_ref()))?;
            engine.Load()?;
            Ok(Self {
                window,
                engine,
                failed,
                rect: [0; 4],
                pending: None,
                opened: Instant::now(),
            })
        }
    }
    pub fn seek(&mut self, t: f64, playing: bool, rate: f64, volume: f64) {
        self.pending = Some((t, playing, rate, volume))
    }
    pub fn present(&mut self, rect: egui::Rect, ppp: f32) -> Result<Option<(f64, u64, u64)>> {
        unsafe {
            ensure!(
                !self.failed.load(Ordering::Relaxed),
                "Error de reproducción"
            );
            let r = [rect.min.x, rect.min.y, rect.width(), rect.height()]
                .map(|v| (v * ppp).round() as i32);
            if self.rect != r {
                let [x, y, w, h] = r;
                SetWindowPos(
                    self.window.0,
                    None,
                    x,
                    y,
                    w,
                    h,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                )?;
                let dest = RECT {
                    left: 0,
                    top: 0,
                    right: w,
                    bottom: h,
                };
                self.engine.UpdateVideoStream(None, Some(&dest), None)?;
                self.rect = r;
            }
            if self.engine.GetReadyState() < 1 {
                ensure!(
                    self.opened.elapsed().as_secs() < 3,
                    "Demora de reproducción"
                );
                return Ok(None);
            }
            if let Some((t, playing, rate, volume)) = self.pending.take() {
                self.engine.SetVolume(volume)?;
                self.engine.SetPlaybackRate(rate)?;
                if (t - self.engine.GetCurrentTime()).abs() > 0.001 {
                    self.engine.SetCurrentTime(t)?
                }
                if playing {
                    self.engine.Play()?
                } else {
                    self.engine.Pause()?
                }
            }
            let stat = |key| {
                self.engine
                    .GetStatistics(key)
                    .ok()
                    .and_then(|v| u64::try_from(&v).ok())
                    .unwrap_or(0)
            };
            Ok(Some((
                self.engine.GetCurrentTime(),
                stat(MF_MEDIA_ENGINE_STATISTIC_FRAMES_RENDERED),
                stat(MF_MEDIA_ENGINE_STATISTIC_FRAMES_DROPPED),
            )))
        }
    }
}
