#[cfg(feature = "node")]
use napi::{bindgen_prelude::AsyncTask, Env, Error, Result, Task};
#[cfg(feature = "node")]
use napi_derive::napi;
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::PathBuf,
};

#[cfg_attr(feature = "node", napi(object))]
pub struct Slice {
    pub v_rel: f64,
    pub dur: f64,
    pub start_wall: f64,
}

pub struct Cut {
    pub directory: PathBuf,
    pub destination: PathBuf,
    pub wrap: u32,
    pub offset: f64,
    pub end: f64,
    pub duration: f64,
}

#[cfg(feature = "node")]
impl Task for Cut {
    type Output = Slice;
    type JsValue = Slice;

    fn compute(&mut self) -> Result<Slice> {
        self.stream().map_err(|e| Error::from_reason(e.to_string()))
    }
    fn resolve(&mut self, _: Env, output: Slice) -> Result<Slice> {
        Ok(output)
    }
}
impl Cut {
    pub fn stream(&self) -> std::io::Result<Slice> {
        let vp9 = self.destination.extension().is_some_and(|x| x == "ivf");
        let csv = fs::read_to_string(self.directory.join("list.csv")).or_else(|error| {
            if error.kind() == std::io::ErrorKind::NotFound && self.end <= 2.0 {
                Ok(String::new())
            } else {
                Err(error)
            }
        })?;
        let want = (self.end - self.duration).max(0.0);
        let mut next = 0;
        let mut last_end = 0.0;
        let mut selected = Vec::new();
        let invalid = || std::io::Error::other("Índice de captura incompleto");
        for row in csv.lines().filter(|line| !line.is_empty()) {
            let mut fields = row.split(',');
            let name = fields.next().ok_or_else(invalid)?;
            let index: u32 = name
                .strip_prefix("seg")
                .and_then(|n| n.strip_suffix(if vp9 { ".ivf" } else { ".ts" }))
                .and_then(|n| n.parse().ok())
                .filter(|i| *i < self.wrap)
                .ok_or_else(invalid)?;
            let start: f64 = fields
                .next()
                .and_then(|n| n.parse().ok())
                .ok_or_else(invalid)?;
            let end: f64 = fields
                .next()
                .and_then(|n| n.parse().ok())
                .ok_or_else(invalid)?;
            if !start.is_finite() || !end.is_finite() || end <= start {
                return Err(invalid());
            }
            if end > want && start < self.end {
                selected.push((index, start))
            }
            last_end = end;
            next = (index + 1) % self.wrap;
        }
        if last_end < self.end {
            selected.push((next, last_end))
        }
        let first = selected.first().ok_or_else(invalid)?.1;
        // FFmpeg is configured with a keyframe every half second.
        let keyframe = ((want.max(first) * 2.0 + 1e-6).floor() / 2.0).max(first);
        if vp9 {
            return self.ivf(&selected, keyframe);
        }
        let mut output = File::create(&self.destination)?;
        let mut buffer = vec![0u8; 256 * 1024];
        for (index, _) in selected {
            let file = File::open(self.directory.join(format!("seg{index:03}.ts")))?;
            // Bound the read to a snapshot even while the encoder appends frames.
            let length = file.metadata()?.len();
            if length == 0 {
                return Err(invalid());
            }
            let mut input = file.take(length);
            while input.limit() > 0 {
                let n = input.read(&mut buffer)?;
                if n == 0 {
                    return Err(invalid());
                }
                output.write_all(&buffer[..n])?;
            }
        }
        Ok(Slice {
            v_rel: keyframe - first,
            dur: self.end - keyframe,
            start_wall: self.offset + keyframe * 1000.0,
        })
    }
    // IVF segments carry independent headers but share the clock of the encoder.
    // Write complete frames only, rebased at the first requested keyframe.
    fn ivf(&self, selected: &[(u32, f64)], key: f64) -> std::io::Result<Slice> {
        use std::io::{BufReader, BufWriter, Seek, SeekFrom};
        let invalid = || std::io::Error::other("Segmento VP9 incompleto");
        let mut dst = BufWriter::new(File::create(&self.destination)?);
        let mut first = None;
        let mut count = 0u64;
        let mut start = 0.;
        let mut end = 0.;
        let mut frame = Vec::new();
        for &(index, _) in selected {
            let file = File::open(self.directory.join(format!("seg{index:03}.ivf")))?;
            let length = file.metadata()?.len();
            let mut src = BufReader::new(file.take(length));
            let mut header = [0; 32];
            if src.read_exact(&mut header).is_err() {
                break;
            }
            if &header[..4] != b"DKIF" || &header[8..12] != b"VP90" {
                return Err(invalid());
            }
            let unit = u32::from_le_bytes(header[20..24].try_into().unwrap()) as f64
                / u32::from_le_bytes(header[16..20].try_into().unwrap()) as f64;
            if !unit.is_finite() || unit <= 0. {
                return Err(invalid());
            }
            let mut h = [0; 12];
            while src.read_exact(&mut h).is_ok() {
                let pts = u64::from_le_bytes(h[4..].try_into().unwrap());
                let t = pts as f64 * unit;
                if t >= self.end {
                    break;
                }
                let n = u32::from_le_bytes(h[..4].try_into().unwrap()) as usize;
                if n == 0 || n > 64 * 1024 * 1024 {
                    return Err(invalid());
                }
                frame.resize(n, 0);
                if src.read_exact(&mut frame).is_err() {
                    break;
                }
                if first.is_none() {
                    if t + unit * 0.51 < key || frame[0] & 4 != 0 {
                        continue;
                    }
                    dst.write_all(&header)?;
                    start = t;
                    first = Some(pts);
                }
                let rel = pts.checked_sub(first.unwrap()).ok_or_else(invalid)?;
                h[4..].copy_from_slice(&rel.to_le_bytes());
                dst.write_all(&h)?;
                dst.write_all(&frame)?;
                count += 1;
                end = t + unit;
            }
        }
        if count == 0 {
            return Err(invalid());
        }
        dst.seek(SeekFrom::Start(24))?;
        dst.write_all(&count.to_le_bytes())?;
        dst.flush()?;
        Ok(Slice {
            v_rel: 0.,
            dur: end - start,
            start_wall: self.offset + start * 1000.,
        })
    }
}

#[cfg(feature = "node")]
#[napi]
pub fn cut_ring(
    directory: String,
    destination: String,
    wrap: u32,
    offset: f64,
    end: f64,
    duration: f64,
) -> Result<AsyncTask<Cut>> {
    if wrap < 2
        || ![offset, end, duration].iter().all(|v| v.is_finite())
        || end <= 0.0
        || duration <= 0.0
    {
        return Err(Error::from_reason("Intervalo de captura inválido"));
    }
    Ok(AsyncTask::new(Cut {
        directory: directory.into(),
        destination: destination.into(),
        wrap,
        offset,
        end,
        duration,
    }))
}
