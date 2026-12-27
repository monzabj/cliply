use napi_derive::napi;
use std::{
    collections::hash_map::DefaultHasher,
    error::Error,
    hash::{Hash, Hasher},
};
use x11rb::{
    connection::Connection,
    protocol::{
        randr::ConnectionExt as _,
        xproto::{AtomEnum, ConnectionExt as _, Window},
    },
    rust_connection::RustConnection,
};

type Outcome<T> = Result<T, Box<dyn Error>>;

#[napi(object)]
#[derive(Clone, Debug)]
pub struct Monitor {
    pub device_path: String,
    pub label: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub output_idx: Option<u32>,
}

/// Display name stored by the manufacturer (descriptor 0xFC).
fn edid_name(edid: &[u8]) -> Option<String> {
    (54..=108).step_by(18).find_map(|at| {
        let block = edid.get(at..at + 18)?;
        if block[..4] != [0, 0, 0, 0xfc] {
            return None;
        }
        let name = String::from_utf8_lossy(&block[5..]).trim().to_string();
        (!name.is_empty()).then_some(name)
    })
}

/// The connector tells two identical monitors apart; the EDID notices when a
/// different monitor was plugged into the same connector.
fn identity(connector: &str, edid: &[u8]) -> String {
    let mut hash = DefaultHasher::new();
    edid.hash(&mut hash);
    format!("x11:{connector}:{:016x}", hash.finish())
}

fn read_monitors() -> Outcome<Vec<Monitor>> {
    let (conn, screen) = RustConnection::connect(None)?;
    let root = conn.setup().roots[screen].root;
    let edid_atom = conn.intern_atom(false, b"EDID")?.reply()?.atom;
    let mut result = Vec::new();
    for (index, info) in conn
        .randr_get_monitors(root, true)?
        .reply()?
        .monitors
        .into_iter()
        .enumerate()
    {
        let connector =
            String::from_utf8_lossy(&conn.get_atom_name(info.name)?.reply()?.name).into_owned();
        let edid = info
            .outputs
            .first()
            .and_then(|&output| {
                conn.randr_get_output_property(output, edid_atom, AtomEnum::ANY, 0, 128, false, false)
                    .ok()?
                    .reply()
                    .ok()
            })
            .map(|property| property.data)
            .unwrap_or_default();
        result.push(Monitor {
            device_path: identity(&connector, &edid),
            label: edid_name(&edid).unwrap_or(connector),
            x: info.x.into(),
            y: info.y.into(),
            width: info.width.into(),
            height: info.height.into(),
            output_idx: Some(index as u32),
        });
    }
    Ok(result)
}

#[napi]
pub fn monitors() -> Vec<Monitor> {
    read_monitors().unwrap_or_default()
}

fn property(conn: &RustConnection, window: Window, name: &str) -> Outcome<Vec<u8>> {
    let atom = conn.intern_atom(false, name.as_bytes())?.reply()?.atom;
    let reply = conn
        .get_property(false, window, atom, AtomEnum::ANY, 0, 1024)?
        .reply()?;
    Ok(reply.value)
}

fn number(bytes: &[u8]) -> Option<u32> {
    Some(u32::from_ne_bytes(bytes.get(..4)?.try_into().ok()?))
}

/// Proton and Wine windows carry a technical class, so their title is the only
/// readable name. Native programs keep a changing title and a stable class.
fn readable_name(class: &str, title: &str) -> String {
    let lower = class.to_lowercase();
    let technical = lower.starts_with("steam_app_")
        || lower.starts_with("steam_proton")
        || lower.starts_with("wine")
        || lower.ends_with(".exe");
    if class.is_empty() || (technical && !title.is_empty()) {
        title.trim().to_string()
    } else {
        class.trim().to_string()
    }
}

fn read_foreground(last_pid: u32) -> Outcome<Option<String>> {
    let (conn, screen) = RustConnection::connect(None)?;
    let root = conn.setup().roots[screen].root;
    let Some(window) = number(&property(&conn, root, "_NET_ACTIVE_WINDOW")?).filter(|w| *w != 0)
    else {
        return Ok(None);
    };
    let pid = number(&property(&conn, window, "_NET_WM_PID").unwrap_or_default()).unwrap_or(0);
    if pid != 0 && pid == last_pid {
        return Ok(Some(String::new()));
    }
    let class = property(&conn, window, "WM_CLASS")?;
    let class = class.split(|b| *b == 0).nth(1).unwrap_or_default();
    let mut title = property(&conn, window, "_NET_WM_NAME")?;
    if title.is_empty() {
        title = property(&conn, window, "WM_NAME")?;
    }
    let name = readable_name(
        &String::from_utf8_lossy(class),
        &String::from_utf8_lossy(&title),
    );
    Ok((!name.is_empty()).then(|| format!("{pid}:{name}")))
}

#[napi]
pub fn foreground(last_pid: u32) -> Option<String> {
    read_foreground(last_pid).ok().flatten()
}
