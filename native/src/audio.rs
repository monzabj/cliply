use napi::{bindgen_prelude::Buffer, Env, JsBuffer, Result};
use napi_derive::napi;

// Interleaved signed PCM16 stereo at 48 kHz, as supplied by AudioWorker.
const FRAME: usize = 4;

#[napi(object)]
pub struct Chunk {
    pub start: f64,
    pub data: Buffer,
}

// One destination per application, even when several of its processes play
// at once. Allocate through Node to keep the buffer inside Electron's heap.
#[napi]
pub fn mix_pcm(env: Env, tracks: Vec<Vec<Chunk>>, start: f64, frames: u32) -> Result<JsBuffer> {
    if !start.is_finite() || frames > 48000 * 3600 {
        return Err(napi::Error::from_reason("Intervalo de audio inválido"));
    }
    let mut result = env.create_buffer(frames as usize * FRAME)?;
    let pcm = result.as_mut();
    pcm.fill(0);
    for (index, chunks) in tracks.iter().enumerate() {
        // Later packets replace earlier ones within the same process if
        // their timestamps overlap by a few samples.
        let mut limit = frames as usize;
        for chunk in chunks.iter().rev() {
            let offset = ((chunk.start - start) * 48.0 + 0.5).floor();
            if !offset.is_finite() || offset >= limit as f64 {
                continue;
            }
            let first = offset.max(0.0) as usize;
            let skip = (-offset).max(0.0) as usize;
            let count = (chunk.data.len() / FRAME)
                .saturating_sub(skip)
                .min(limit - first);
            if count == 0 {
                continue;
            }
            let src = &chunk.data[skip * FRAME..(skip + count) * FRAME];
            let dst = &mut pcm[first * FRAME..(first + count) * FRAME];
            if index == 0 {
                dst.copy_from_slice(src);
            } else {
                for (a, b) in dst
                    .as_chunks_mut::<2>()
                    .0
                    .iter_mut()
                    .zip(src.as_chunks::<2>().0)
                {
                    let sum = i16::from_le_bytes(*a).saturating_add(i16::from_le_bytes(*b));
                    a.copy_from_slice(&sum.to_le_bytes());
                }
            }
            limit = first;
        }
    }
    Ok(result.into_raw())
}
