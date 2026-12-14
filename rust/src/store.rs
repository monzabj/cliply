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
fn input_default(base: &Path, value: &mut J) {
    if !value["rustInputs"].is_boolean() {
        let legacy = base.join("input-settings.json");
        value["rustInputs"] = json!(if legacy.exists() {
            read(&legacy)
                .ok()
                .and_then(|j| j["enabled"].as_bool())
                .unwrap_or(false)
        } else {
            true
        });
    }
}
#[cfg(test)]
#[test]
fn input_defaults_respect_both_settings_formats() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = json!({});
    input_default(dir.path(), &mut settings);
    assert_eq!(settings["rustInputs"], true);
    atomic(
        &dir.path().join("input-settings.json"),
        &json!({"enabled":false}),
    )
    .unwrap();
    let mut legacy = json!({});
    input_default(dir.path(), &mut legacy);
    assert_eq!(legacy["rustInputs"], false);
    atomic(
        &dir.path().join("input-settings.json"),
        &json!({"enabled":true}),
    )
    .unwrap();
    input_default(dir.path(), &mut legacy);
    assert_eq!(legacy["rustInputs"], false);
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
    input_default(&base, &mut value);
    if !value["clipsDir"].is_string() {
        value["clipsDir"] = json!(if std::env::var_os("CLIPPER_TEST_DATA").is_some() {
            base.join("clips")
        } else {
            PathBuf::from(std::env::var_os("USERPROFILE").unwrap()).join("Videos/Clipper")
        });
    }
    for (k,v) in json!({"captureSystemAudio":true,"captureAppAudio":true,"captureMic":true,"fps":60,"videoBitrateMbps":12,"sessions":[],"hotkeys":[],"language":"es","soundCue":true,"screenshotSound":true,"screenshotCopy":true,"hoverPlayback":true,"previewSound":true,"diskLimitGB":0}).as_object().unwrap(){if value[k].is_null(){value[k]=v.clone()}}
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
    all.sort_by_cached_key(|r| {
        std::cmp::Reverse(
            chrono::DateTime::parse_from_rfc3339(txt(r, "createdAt"))
                .ok()
                .map(|t| t.timestamp_millis()),
        )
    });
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
#[cfg(test)]
pub fn import(base: &Path, dir: &Path) -> Result<usize> {
    let scan = scan_medal(base, &[dir.to_owned()], true)?;
    import_medal(base, scan, false)
}
#[derive(Default)]
pub struct Scan {
    pub files: Vec<PathBuf>,
    pub bytes: u64,
    pub shots: usize,
    pub duplicates: usize,
}
pub fn scan_medal(base: &Path, roots: &[PathBuf], include_shots: bool) -> Result<Scan> {
    let mut scan = Scan::default();
    let base_path = base.canonicalize()?;
    let mut known = std::collections::HashSet::new();
    for r in list(base)? {
        known.insert(txt(&r, "importKey").to_owned());
    }
    let mut pending = roots.to_vec();
    let mut visited = std::collections::HashSet::new();
    while let Some(d) = pending.pop() {
        if !visited.insert(d.canonicalize()?) || d.canonicalize()?.starts_with(&base_path) {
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
            let shot = ext != "mp4" && ext != "webm";
            if shot && !include_shots {
                continue;
            }
            if !known.insert(import_key(&p)?) {
                scan.duplicates += 1;
                continue;
            }
            scan.bytes += p.metadata()?.len();
            scan.shots += shot as usize;
            scan.files.push(p);
        }
    }
    Ok(scan)
}
pub fn import_medal(base: &Path, scan: Scan, moving: bool) -> Result<usize> {
    let lock = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(base.join(".medal-import.lock"))?;
    lock.try_lock()
        .map_err(|_| anyhow::anyhow!("Ya hay una importación activa"))?;
    let mut known: std::collections::HashSet<_> = list(base)?
        .iter()
        .map(|r| txt(r, "importKey").to_owned())
        .collect();
    let mut n = 0;
    for p in scan.files {
        let d = p.parent().context("Origen inválido")?;
        let ext = p
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase();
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
        row["createdAt"] =
            json!(chrono::DateTime::<chrono::Utc>::from(p.metadata()?.modified()?).to_rfc3339());
        row["importKey"] = json!(key);
        known.insert(key);
        copy_new(&p, &dst)?;
        let _ = thumb(base, &mut row);
        commit(base, &row, false)?;
        if moving {
            use sha2::{Digest, Sha256};
            let digest = |p: &Path| -> Result<_> {
                let mut h = Sha256::new();
                std::io::copy(&mut fs::File::open(p)?, &mut h)?;
                Ok(h.finalize())
            };
            ensure!(
                digest(&p)? == digest(&dst)?,
                "No se pudo verificar la copia"
            );
            trash::delete(&p)?;
        }
        n += 1;
    }
    Ok(n)
}
pub fn login(c: &J) -> Result<()> {
    if std::env::var_os("CLIPPER_TEST_DATA").is_some() {
        return Ok(());
    }
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
        .create_subkey(r"Software\Microsoft\Windows\CurrentVersion\Run")?;
    let name = "electron.app.Clipper";
    if c["launchOnStartup"] == true {
        let hidden = if c["startMinimized"] == true {
            " --hidden"
        } else {
            ""
        };
        key.set_value(
            name,
            &format!("\"{}\"{}", std::env::current_exe()?.display(), hidden),
        )?;
    } else if let Err(err) = key.delete_value(name) {
        if err.kind() != std::io::ErrorKind::NotFound {
            return Err(err.into());
        }
    }
    Ok(())
}
pub fn clip_bytes(row: &J) -> u64 {
    [
        &row["sizeBytes"],
        &row["audioBytes"],
        &row["savedEdit"]["originalSize"],
    ]
    .into_iter()
    .filter_map(J::as_u64)
    .sum()
}
pub fn prune(base: &Path, limit: u64) -> Result<usize> {
    if limit == 0 {
        return Ok(0);
    }
    let clips: Vec<_> = list(base)?
        .into_iter()
        .filter(|r| r["kind"] != "shot" && r["recording"] != true && !r["storageDir"].is_string())
        .collect();
    let mut bytes: u64 = clips.iter().map(clip_bytes).sum();
    let mut n = 0;
    for row in clips.iter().skip(1).rev() {
        if bytes <= limit {
            break;
        }
        transfer(base, row, None, true)?;
        bytes = bytes.saturating_sub(clip_bytes(row));
        n += 1;
    }
    Ok(n)
}
