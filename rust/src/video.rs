//! Upload the decoded NV12 planes directly. The GPU scales the picture and
//! converts YUV to RGB. No per-pixel conversion or RGBA copy on the UI thread.
use super::*;
use eframe::{egui_glow::CallbackFn, glow::*};
const VERT: &str = r#"#version 330 core
out vec2 uv;
void main(){
 vec2 p = vec2((gl_VertexID<<1)&2,gl_VertexID&2);
 uv = vec2(p.x,1.0-p.y);
 gl_Position = vec4(p*2.0-1.0,0.,1.);
}"#;
const FRAG: &str = r#"#version 330 core
in vec2 uv;
out vec4 color;
uniform sampler2D luma;
uniform sampler2D chroma;
void main(){
 float y = (texture(luma,uv).r-16./255.)*(255./219.);
 vec2 c = (texture(chroma,uv).rg-vec2(128./255.))*(255./224.);
 color = vec4(y+1.5748*c.y,y-.187324*c.x-.468124*c.y,y+1.8556*c.x,1.);
}"#;
pub struct Pipeline {
    program: Program,
    vao: VertexArray,
    planes: [Texture; 2],
    last: std::sync::Mutex<std::sync::Weak<Vec<u8>>>,
}
impl Pipeline {
    // Called with the eframe context current, once per window.
    pub unsafe fn new(gl: &eframe::glow::Context) -> Result<Self> {
        let err = |e: String| anyhow::anyhow!(e);
        let program = gl.create_program().map_err(err)?;
        for (kind, code) in [(VERTEX_SHADER, VERT), (FRAGMENT_SHADER, FRAG)] {
            let shader = gl.create_shader(kind).map_err(err)?;
            gl.shader_source(shader, code);
            gl.compile_shader(shader);
            ensure!(
                gl.get_shader_compile_status(shader),
                "{}",
                gl.get_shader_info_log(shader)
            );
            gl.attach_shader(program, shader);
            gl.delete_shader(shader);
        }
        gl.link_program(program);
        ensure!(
            gl.get_program_link_status(program),
            "{}",
            gl.get_program_info_log(program)
        );
        gl.use_program(Some(program));
        for (i, name) in ["luma", "chroma"].iter().enumerate() {
            gl.uniform_1_i32(gl.get_uniform_location(program, name).as_ref(), i as i32);
        }
        gl.use_program(None);
        let vao = gl.create_vertex_array().map_err(err)?;
        let planes = [
            gl.create_texture().map_err(err)?,
            gl.create_texture().map_err(err)?,
        ];
        for p in planes {
            gl.bind_texture(TEXTURE_2D, Some(p));
            for k in [TEXTURE_MAG_FILTER, TEXTURE_MIN_FILTER] {
                gl.tex_parameter_i32(TEXTURE_2D, k, LINEAR as i32);
            }
            for k in [TEXTURE_WRAP_S, TEXTURE_WRAP_T] {
                gl.tex_parameter_i32(TEXTURE_2D, k, CLAMP_TO_EDGE as i32);
            }
        }
        gl.bind_texture(TEXTURE_2D, None);
        Ok(Self {
            program,
            vao,
            planes,
            last: Default::default(),
        })
    }
    pub fn draw(
        self: &Arc<Self>,
        ui: &egui::Ui,
        rect: egui::Rect,
        [w, h]: [usize; 2],
        frame: Arc<Vec<u8>>,
    ) {
        let gpu = self.clone();
        let cb = CallbackFn::new(move |_, p| unsafe {
            let gl = p.gl();
            gl.use_program(Some(gpu.program));
            gl.bind_vertex_array(Some(gpu.vao));
            gl.pixel_store_i32(UNPACK_ALIGNMENT, 1);
            let mut last = gpu.last.lock().unwrap();
            let changed = last.as_ptr() != Arc::as_ptr(&frame);
            if changed {
                *last = Arc::downgrade(&frame)
            }
            let (y, uv) = frame.split_at(w * h);
            for (i, bytes, m, format, internal) in [(0, y, 1, RED, R8), (1, uv, 2, RG, RG8)] {
                gl.active_texture(TEXTURE0 + i as u32);
                gl.bind_texture(TEXTURE_2D, Some(gpu.planes[i]));
                if changed {
                    gl.tex_image_2d(
                        TEXTURE_2D,
                        0,
                        internal as i32,
                        (w / m) as i32,
                        (h / m) as i32,
                        0,
                        format,
                        UNSIGNED_BYTE,
                        PixelUnpackData::Slice(Some(bytes)),
                    );
                }
            }
            gl.draw_arrays(TRIANGLES, 0, 3);
            gl.bind_texture(TEXTURE_2D, None);
            gl.active_texture(TEXTURE0);
            gl.bind_texture(TEXTURE_2D, None);
            gl.bind_vertex_array(None);
            gl.use_program(None);
        });
        ui.painter().add(egui::PaintCallback {
            rect,
            callback: Arc::new(cb),
        });
    }
    pub unsafe fn free(&self, gl: &eframe::glow::Context) {
        for t in self.planes {
            gl.delete_texture(t)
        }
        gl.delete_vertex_array(self.vao);
        gl.delete_program(self.program);
    }
}
// One COM apartment per decoder thread. The synchronous reader and its
// samples stay on that thread. The bounded channel applies back pressure.
pub fn decode(
    path: &Path,
    offset: f64,
    size: [usize; 2],
    play: bool,
    stop: &std::sync::atomic::AtomicBool,
    tx: &Sender<(f64, Vec<u8>)>,
) -> Result<()> {
    use windows::{
        core::{GUID, HSTRING},
        Win32::{
            Media::MediaFoundation::*,
            System::Com::{
                CoInitializeEx, CoUninitialize, StructuredStorage::PROPVARIANT,
                COINIT_MULTITHREADED,
            },
        },
    };
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { CoUninitialize() }
        }
    }
    struct Foundation;
    impl Drop for Foundation {
        fn drop(&mut self) {
            unsafe {
                let _ = MFShutdown();
            }
        }
    }
    let first = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    let [w, h] = size;
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let _com = Apartment;
        MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
        let _media = Foundation;
        let mut attr = None;
        MFCreateAttributes(&mut attr, 1)?;
        let attr = attr.ok_or_else(|| anyhow::anyhow!("Media Foundation"))?;
        attr.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), &attr)?;
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        reader.SetStreamSelection(first, true)?;
        let ty = MFCreateMediaType()?;
        ty.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        ty.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
        reader.SetCurrentMediaType(first, None, &ty)?;
        let fmt = reader.GetCurrentMediaType(first)?;
        ensure!(
            fmt.GetUINT64(&MF_MT_FRAME_SIZE)? == ((w as u64) << 32 | h as u64),
            "Dimensiones incompatibles"
        );
        if offset > 0. {
            reader.SetCurrentPosition(
                &GUID::zeroed(),
                &PROPVARIANT::from((offset * 10_000_000.) as i64),
            )?;
        }
        let mut decoded = false;
        while !stop.load(std::sync::atomic::Ordering::Relaxed) {
            let (mut flags, mut ts, mut frame) = (0, 0, None);
            reader.ReadSample(
                first,
                0,
                None,
                Some(&mut flags),
                Some(&mut ts),
                Some(&mut frame),
            )?;
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
            let t = ts as f64 / 10_000_000.;
            if t + 0.02 < offset {
                continue;
            }
            let Some(sample) = frame else { continue };
            let buf = sample.ConvertToContiguousBuffer()?;
            let mut ptr = std::ptr::null_mut();
            let mut length = 0;
            buf.Lock(&mut ptr, None, Some(&mut length))?;
            // NV12 decoders often pad height to a macroblock boundary (1088 for 1080p).
            let pitch = fmt.GetUINT32(&MF_MT_DEFAULT_STRIDE).unwrap_or(w as u32) as usize;
            let rows = (length as usize * 2 / 3) / pitch.max(1);
            let valid = pitch >= w
                && rows >= h
                && pitch * rows * 3 / 2 == length as usize
                && !ptr.is_null();
            let mut bytes = Vec::with_capacity(w * h * 3 / 2);
            if valid {
                let src = std::slice::from_raw_parts(ptr, length as usize);
                for (first, n) in [(0, h), (rows, h / 2)] {
                    if pitch == w {
                        bytes.extend_from_slice(&src[first * pitch..(first + n) * pitch])
                    } else {
                        for row in first..first + n {
                            bytes.extend_from_slice(&src[row * pitch..row * pitch + w])
                        }
                    }
                }
            }
            buf.Unlock()?;
            ensure!(
                valid,
                "Paso de imagen no compatible {pitch}x{rows} ({length})"
            );
            decoded = true;
            if tx.send((t, bytes)).is_err() || !play {
                break;
            }
        }
        ensure!(decoded, "No llegaron cuadros");
        Ok(())
    }
}
