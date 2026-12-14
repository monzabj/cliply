use super::*;
use std::sync::Mutex;
static INDEX: Mutex<()> = Mutex::new(());
pub fn read(p: &Path) -> Result<J> {
    Ok(serde_json::from_slice(&fs::read(p)?)?)
}
pub fn atomic(p: &Path, v: &J) -> Result<()> {
    let d = p.parent().context("Carpeta inválida")?;
    fs::create_dir_all(d)?;
    let mut tmp = tempfile::NamedTempFile::new_in(d)?;
    serde_json::to_writer(&mut tmp, v)?;
    tmp.as_file().sync_all()?;
    tmp.persist(p)?;
    Ok(())
}
pub fn profile() -> PathBuf {
    if let Some(p) = std::env::var_os("CLIPPER_TEST_DATA") {
        return p.into();
    }
    PathBuf::from(std::env::var_os("APPDATA").unwrap()).join("Clipper")
}
pub fn cfg() -> Result<J> {
    let base = profile();
    let mut value = json!({});
    for f in ["settings.json", "rust-settings.json"] {
        let p = base.join(f);
        if p.exists() {
            value = read(&p)?;
        }
    }
    ensure!(value.is_object(), "Configuración dañada");
    if !value["clipsDir"].is_string() {
        value["clipsDir"] = json!(if std::env::var_os("CLIPPER_TEST_DATA").is_some() {
            base.join("clips")
        } else {
            PathBuf::from(std::env::var_os("USERPROFILE").unwrap()).join("Videos/Clipper")
        });
    }
    for (k,v) in json!({"captureSystemAudio":true,"captureAppAudio":true,"captureMic":true,"fps":60,"videoBitrateMbps":12,"sessions":[],"hotkeys":[],"language":"es","soundCue":true,"screenshotCopy":true,"previewSound":true,"diskLimitGB":0}).as_object().unwrap(){if value[k].is_null(){value[k]=v.clone()}}
    ensure!(
        value["sessions"].is_array() && value["hotkeys"].is_array(),
        "Configuración inválida"
    );
    Ok(value)
}
pub fn root(c: &J) -> PathBuf {
    PathBuf::from(txt(c, "clipsDir"))
}
pub fn folder(base: &Path, row: &J) -> PathBuf {
    if row["kind"] == "shot" {
        base.join("Capturas")
    } else {
        row["storageDir"]
            .as_str()
            .map(PathBuf::from)
            .unwrap_or_else(|| base.into())
    }
}
pub fn safe(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && s != ".."
        && !s.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|', '\0'])
        && !s.ends_with(['.', ' '])
}
pub fn file(base: &Path, row: &J, key: &str) -> Result<PathBuf> {
    let n = txt(row, key);
    ensure!(safe(n), "Nombre inválido");
    Ok(folder(base, row).join(n))
}
pub fn original(base: &Path, row: &J) -> Result<PathBuf> {
    let p = file(base, row, "fileName")?;
    let id = txt(row, "id");
    ensure!(safe(id), "Identificador inválido");
    Ok(p.parent().unwrap().join(".originals").join(format!(
        "{id}.{}",
        p.extension().unwrap_or_default().to_string_lossy()
    )))
}
pub fn unique(dir: &Path, name: &str, ext: &str) -> PathBuf {
    let name: String = name
        .chars()
        .map(|c| {
            if c.is_control() || "\\/:*?\"<>|".contains(c) {
                '_'
            } else {
                c
            }
        })
        .take(130)
        .collect();
    let name = name.trim_matches([' ', '.']);
    let name = if name.is_empty() { "Clip" } else { name };
    let mut p = dir.join(format!("{name}.{ext}"));
    let mut i = 1;
    while p.exists() {
        i += 1;
        p = dir.join(format!("{name}_{i}.{ext}"))
    }
    p
}
fn index(dir: &Path) -> Result<Vec<J>> {
    let p = dir.join("index.json");
    if !p.try_exists()? {
        return Ok(vec![]);
    }
    let rows: Vec<J> = serde_json::from_slice(&fs::read(p)?)?;
    ensure!(
        rows.iter()
            .all(|r| r["id"].is_string() && safe(txt(r, "fileName"))),
        "Índice inválido"
    );
    Ok(rows)
}
pub fn list(base: &Path) -> Result<Vec<J>> {
    let mut all = index(base)?;
    for mut row in index(&base.join("Capturas"))? {
        row["kind"] = json!("shot");
        all.push(row)
    }
    all.sort_by(|a, b| txt(b, "createdAt").cmp(txt(a, "createdAt")));
    Ok(all)
}
pub fn commit(base: &Path, row: &J, remove: bool) -> Result<()> {
    let _guard = INDEX.lock().unwrap();
    let shot = row["kind"] == "shot";
    let dir = if shot {
        base.join("Capturas")
    } else {
        base.to_path_buf()
    };
    let mut rows = index(&dir)?;
    let mut updated = row.clone();
    if shot {
        updated.as_object_mut().unwrap().remove("kind");
    }
    if let Some(i) = rows.iter().position(|r| r["id"] == row["id"]) {
        if remove {
            rows.remove(i);
        } else {
            rows[i] = updated;
        }
    } else if !remove {
        rows.push(updated)
    }
    let idx = dir.join("index.json");
    if idx.exists() && !dir.join("index.before-rust.json").exists() {
        fs::copy(&idx, dir.join("index.before-rust.json"))?;
    }
    atomic(&idx, &json!(rows))
}
pub fn media(path: &Path, dur: f64, source: &J) -> Result<J> {
    let now = chrono::Local::now();
    let ext = path.extension().unwrap_or_default().to_string_lossy();
    let mut row = json!({"id":format!("rust-{}-{}",std::process::id(),now.timestamp_nanos_opt().unwrap()),"title":path.file_stem().unwrap().to_string_lossy(),"fileName":path.file_name().unwrap().to_string_lossy(),"createdAt":now.to_rfc3339(),"format":ext,"durationSec":dur,"source":{"type":source["type"],"name":source["name"],"app":source["app"]},"sizeBytes":path.metadata()?.len(),"mix":{"game":1,"mic":1,"apps":{}}});
    if matches!(ext.as_ref(), "png" | "jpg" | "jpeg") {
        row["kind"] = json!("shot");
        let (w, h) = image::image_dimensions(path)?;
        row["width"] = json!(w);
        row["height"] = json!(h)
    }
    Ok(row)
}
pub fn thumb(base: &Path, row: &mut J) -> Result<PathBuf> {
    let d = base.join(".thumbs");
    fs::create_dir_all(&d)?;
    let key = format!("{}.jpg", txt(row, "id"));
    ensure!(safe(&key), "Identificador inválido");
    let p = d.join(&key);
    ff_run(
        ff().arg("-i")
            .arg(file(base, row, "fileName")?)
            .args(["-frames:v", "1", "-vf", "scale=360:-2"])
            .arg(&p),
    )?;
    row["thumbnail"] = json!(key);
    Ok(p)
}
pub fn medialist(base: &Path, r: &J) -> Result<Vec<PathBuf>> {
    let mut out = vec![file(base, r, "fileName")?];
    for k in ["inputsFile", "micFile", "markerFile"] {
        if r[k].is_string() {
            out.push(file(base, r, k)?)
        }
    }
    for a in items(&r["audioApps"]) {
        ensure!(safe(txt(a, "file")), "Pista inválida");
        out.push(folder(base, r).join(txt(a, "file")))
    }
    if r["savedEdit"].is_object() {
        out.push(original(base, r)?)
    }
    Ok(out)
}
pub fn transfer(base: &Path, r: &J, to: Option<&Path>, remove: bool) -> Result<()> {
    let paths = medialist(base, r)?;
    if let Some(d) = to {
        ensure!(
            !d.canonicalize()?.starts_with(base.canonicalize()?),
            "Elegí otra carpeta"
        );
        let mut targets = vec![];
        for p in &paths {
            let sub = if p.parent().unwrap().ends_with(".originals") {
                d.join(".originals")
            } else {
                d.to_path_buf()
            };
            let q = sub.join(p.file_name().unwrap());
            ensure!(!q.exists(), "Ya existe {}", q.display());
            targets.push(q);
        }
        for (src, dst) in paths.iter().zip(targets) {
            copy_new(src, &dst)?;
        }
    }
    if remove {
        trash::delete_all(&paths)?;
        commit(base, r, true)?;
    }
    Ok(())
}
pub fn copy_new(src: &Path, dst: &Path) -> Result<()> {
    let d = dst.parent().unwrap();
    fs::create_dir_all(d)?;
    let mut tmp = tempfile::NamedTempFile::new_in(d)?;
    std::io::copy(&mut fs::File::open(src)?, &mut tmp)?;
    tmp.persist_noclobber(dst)?;
    Ok(())
}
// Match the 2.2 Medal importer, including its two-chunk threshold.
pub fn import_key(path: &Path) -> Result<String> {
    use sha1::{Digest, Sha1};
    use std::io::{Seek, SeekFrom};
    const CHUNK: usize = 256 * 1024;
    let mut src = fs::File::open(path)?;
    let size = src.metadata()?.len();
    let mut hash = Sha1::new();
    hash.update(size.to_string());
    let mut bytes = vec![0; size.min(CHUNK as u64) as usize];
    src.read_exact(&mut bytes)?;
    hash.update(&bytes);
    if size > 2 * CHUNK as u64 {
        src.seek(SeekFrom::End(-(CHUNK as i64)))?;
        src.read_exact(&mut bytes)?;
        hash.update(bytes)
    }
    Ok(format!("{:x}", hash.finalize()))
}
pub fn import(base: &Path, dir: &Path) -> Result<usize> {
    let mut known = std::collections::HashSet::new();
    for r in list(base)? {
        known.insert(txt(&r, "importKey").to_owned());
    }
    let mut pending = vec![dir.canonicalize()?];
    let mut visited = std::collections::HashSet::new();
    let mut n = 0;
    while let Some(d) = pending.pop() {
        if !visited.insert(d.canonicalize()?) || d.canonicalize()? == base.canonicalize()? {
            continue;
        }
        for e in fs::read_dir(&d)? {
            let e = e?;
            let p = e.path();
            let typ = e.file_type()?;
            if typ.is_dir()
                && !["Thumbnails", "Previews", "Temp", "thumbs"]
                    .contains(&e.file_name().to_string_lossy().as_ref())
                && !e.file_name().to_string_lossy().starts_with('.')
            {
                pending.push(p.clone())
            }
            if !typ.is_file() {
                continue;
            }
            let ext = p
                .extension()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase();
            if !matches!(ext.as_str(), "mp4" | "webm" | "png" | "jpg" | "jpeg")
                || p.to_string_lossy().ends_with(".filmreel.jpg")
            {
                continue;
            }
            let key = import_key(&p)?;
            if known.contains(&key) {
                continue;
            }
            let shot = ext != "mp4" && ext != "webm";
            let target = if shot {
                base.join("Capturas")
            } else {
                base.to_path_buf()
            };
            let dst = unique(&target, &p.file_stem().unwrap().to_string_lossy(), &ext);
            let dur = if shot { 0. } else { probe(&p)?.0 };
            let mut row = media(
                &p,
                dur,
                &json!({"name":"Medal","type":"screen","app":d.file_name().unwrap_or_default().to_string_lossy()}),
            )?;
            row["fileName"] = json!(dst.file_name().unwrap().to_string_lossy());
            row["createdAt"] = json!(chrono::DateTime::<chrono::Utc>::from(
                p.metadata()?.modified()?
            )
            .to_rfc3339());
            row["importKey"] = json!(key);
            known.insert(key);
            copy_new(&p, &dst)?;
            let _ = thumb(base, &mut row);
            commit(base, &row, false)?;
            n += 1;
        }
    }
    Ok(n)
}
