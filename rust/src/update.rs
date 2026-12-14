//! The legacy updater and this client consume the same stable NSIS installer.
use super::*;
use sha2::{Digest, Sha256};
const REPO: &str = "https://github.com/monzabj/cliply/releases/download";
fn get(url: &str, timeout: &str) -> Result<Command> {
    let bin =
        PathBuf::from(std::env::var_os("SystemRoot").context("Windows")?).join("System32/curl.exe");
    let mut c = Command::new(bin);
    c.creation_flags(0x08000000).args([
        "-q",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "-fsSL",
        "--connect-timeout",
        "12",
        "--max-time",
        timeout,
        url,
    ]);
    Ok(c)
}
pub struct Release {
    pub version: String,
    url: String,
    sha: String,
}
fn version(v: &str) -> Option<[u32; 3]> {
    v.split('.')
        .map(str::parse)
        .collect::<Result<Vec<_>, _>>()
        .ok()?
        .try_into()
        .ok()
}
fn parse(j: &J, current: &str) -> Result<Option<Release>> {
    ensure!(
        j["prerelease"] == false && j["draft"] == false,
        "Versión sin publicar"
    );
    let tag = txt(j, "tag_name");
    let v = tag.strip_prefix('v').context("Etiqueta no válida")?;
    if version(v).context("Versión no válida")? <= version(current).context("Versión local")? {
        return Ok(None);
    }
    let name = format!("Clipper-Setup-{v}.exe");
    let url = format!("{REPO}/{tag}/{name}");
    let a = items(&j["assets"])
        .iter()
        .find(|a| a["name"] == name && a["browser_download_url"] == url)
        .context("Instalador no disponible")?;
    let sha = txt(a, "digest")
        .strip_prefix("sha256:")
        .context("Sin huella SHA256")?
        .to_owned();
    ensure!(
        sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit()),
        "Huella inválida"
    );
    Ok(Some(Release {
        version: v.into(),
        url,
        sha,
    }))
}
pub fn check() -> Result<Option<Release>> {
    let out = get(
        "https://api.github.com/repos/monzabj/cliply/releases/latest",
        "25",
    )?
    .output()?;
    ensure!(out.status.success(), "No se pudo consultar GitHub");
    parse(
        &serde_json::from_slice(&out.stdout)?,
        env!("CARGO_PKG_VERSION"),
    )
}
pub struct Setup {
    pub version: String,
    path: tempfile::TempPath,
    sha: String,
}
fn verify(p: &Path, sha: &str) -> Result<()> {
    let mut digest = Sha256::new();
    std::io::copy(&mut fs::File::open(p)?, &mut digest)?;
    ensure!(
        format!("{:x}", digest.finalize()) == sha,
        "El instalador no coincide con la publicación"
    );
    Ok(())
}
impl Release {
    fn download(&self) -> Result<Setup> {
        let path = tempfile::Builder::new()
            .prefix("Clipper-Setup-")
            .suffix(".exe")
            .tempfile_in(profile())?
            .into_temp_path();
        ensure!(
            get(&self.url, "300")?
                .arg("-o")
                .arg(&path)
                .status()?
                .success(),
            "No se pudo descargar"
        );
        verify(&path, &self.sha)?;
        Ok(Setup {
            version: self.version.clone(),
            path,
            sha: self.sha.clone(),
        })
    }
}
pub enum State {
    Idle,
    Checking(Receiver<Result<Option<Release>>>),
    Current,
    Available(Release),
    Downloading(Receiver<Result<Setup>>),
    Ready(Setup),
    Error(String),
}
fn run<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Receiver<T> {
    let (tx, rx) = bounded(1);
    thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx
}
impl State {
    pub fn start() -> Self {
        if std::env::var_os("CLIPPER_TEST_DATA").is_none()
            && !env!("CARGO_PKG_VERSION").contains('-')
        {
            Self::Checking(run(check))
        } else {
            Self::Idle
        }
    }
    pub fn poll(&mut self) {
        match self {
            Self::Checking(r) => {
                if let Ok(res) = r.try_recv() {
                    *self = match res {
                        Ok(Some(v)) => Self::Available(v),
                        Ok(None) => Self::Current,
                        Err(e) => Self::Error(e.to_string()),
                    }
                }
            }
            Self::Downloading(r) => {
                if let Ok(res) = r.try_recv() {
                    *self = match res {
                        Ok(v) => Self::Ready(v),
                        Err(e) => Self::Error(e.to_string()),
                    }
                }
            }
            _ => {}
        }
    }
    pub fn show(&mut self, ui: &mut egui::Ui, idle: bool) -> bool {
        match self {
            Self::Ready(s) => {
                if ui
                    .add_enabled(
                        idle,
                        egui::Button::new(format!("Instalar {} y reiniciar", s.version)),
                    )
                    .on_disabled_hover_text("Terminá la grabación y los guardados")
                    .clicked()
                {
                    let result = verify(&s.path, &s.sha).and_then(|_| {
                        Ok(Command::new(&s.path)
                            .args(["--updated", "--force-run"])
                            .spawn()?)
                    });
                    match result {
                        Ok(_) => {
                            s.path.disable_cleanup(true);
                            return true;
                        }
                        Err(e) => *self = Self::Error(e.to_string()),
                    }
                }
            }
            Self::Available(v) => {
                if ui.button(format!("Descargar {}", v.version)).clicked() {
                    let Self::Available(v) = std::mem::replace(self, Self::Idle) else {
                        unreachable!()
                    };
                    *self = Self::Downloading(run(move || v.download()));
                }
            }
            Self::Checking(_) => {
                ui.label(tr("Buscando actualizaciones…", "Checking for updates…"));
            }
            Self::Downloading(_) => {
                ui.label(tr(
                    "Descargando y verificando…",
                    "Downloading and verifying…",
                ));
            }
            _ => {
                if let Self::Error(e) = self {
                    ui.label(e.as_str());
                }
                if matches!(self, Self::Current) {
                    ui.label(tr(
                        "Tenés la última versión.",
                        "You have the latest version.",
                    ));
                }
                if ui
                    .button(tr("Buscar actualizaciones", "Check for updates"))
                    .clicked()
                {
                    *self = Self::Checking(run(check))
                }
            }
        }
        false
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stable_only() {
        let mut j = json!({"draft":false,"prerelease":false,"tag_name":"v2.4.0","assets":[{"name":"Clipper-Setup-2.4.0.exe","browser_download_url":format!("{REPO}/v2.4.0/Clipper-Setup-2.4.0.exe"),"digest":format!("sha256:{}","a".repeat(64))}]});
        assert!(parse(&j, "2.3.0").unwrap().is_some());
        assert!(parse(&j, "2.4.0").unwrap().is_none());
        j["prerelease"] = json!(true);
        assert!(parse(&j, "2.3.0").is_err());
        j["prerelease"] = json!(false);
        j["assets"][0]["browser_download_url"] = json!("https://example.org/file");
        assert!(parse(&j, "2.3.0").is_err());
    }
}
