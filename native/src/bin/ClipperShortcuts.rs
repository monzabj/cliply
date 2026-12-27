//! Registers Clipper's shortcuts in KGlobalAccel, the service behind
//! System Settings > Shortcuts in KDE Plasma.
//!
//! Reads tab separated commands from stdin:
//!   set <id> <name> <qt key> <default qt key> <force 0|1>
//!   keep <id>...     forget every other shortcut Clipper ever registered
//!   end              answers "done" once everything before it was applied
//!   pause            release the keys, keeping them in System Settings
//! Writes: ready, bound <id> <qt key>, done, pressed <id> <ms>, changed <id> <qt key>.

#[cfg(not(target_os = "linux"))]
fn main() {}

#[cfg(target_os = "linux")]
fn main() {
    if let Err(error) = linux::run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::{
        collections::BTreeMap,
        error::Error,
        io::{BufRead, Write},
        time::{SystemTime, UNIX_EPOCH},
    };
    use zbus::{
        blocking::{Connection, MessageIterator, Proxy},
        MatchRule,
    };

    const SERVICE: &str = "org.kde.kglobalaccel";
    const COMPONENT: &str = "clipper";
    const PRESENT: u32 = 2;
    const NO_AUTOLOADING: u32 = 4;
    const IS_DEFAULT: u32 = 8;
    /// D-Bus form of QKeySequence: up to four chords, zero when unused.

    type WireSequence = (Vec<i32>,);

    fn emit(line: &str) {
        let mut out = std::io::stdout().lock();
        if writeln!(out, "{line}").and_then(|_| out.flush()).is_err() {
            std::process::exit(0);
        }
    }

    fn sequence(key: i32) -> Vec<WireSequence> {
        
        if key == 0 {
            Vec::new()
        } else {
            vec![(vec![key, 0, 0, 0],)]
        }
    }

    fn first_key(keys: &[WireSequence]) -> i32 {
        keys.iter()
            .filter_map(|(chords,)| chords.first().copied())
            .find(|key| *key != 0)
            .unwrap_or(0)
    }

    fn action<'a>(id: &'a str, name: &'a str) -> [&'a str; 4] {
        [COMPONENT, id, "Clipper", name]
    }

    fn known_shortcuts(connection: &Connection, proxy: &Proxy) -> Vec<String> {
        let read = || -> zbus::Result<Vec<String>> {
            let path: zbus::zvariant::OwnedObjectPath = proxy.call("getComponent", &(COMPONENT,))?;
            Proxy::new(connection, SERVICE, path, "org.kde.kglobalaccel.Component")?
                .call("shortcutNames", &())
        };
        read().unwrap_or_default()
    }

    pub fn run() -> Result<(), Box<dyn Error>> {
        unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) };
        let connection = Connection::session()?;
        let proxy = Proxy::new(&connection, SERVICE, "/kglobalaccel", "org.kde.KGlobalAccel")?;
        // Starts the service when needed and proves that it answers.
        let _: Vec<zbus::zvariant::OwnedObjectPath> = proxy.call("allComponents", &())?;

        let presses = MessageIterator::for_match_rule(
            MatchRule::builder()
                .msg_type(zbus::message::Type::Signal)
                .interface("org.kde.kglobalaccel.Component")?
                .member("globalShortcutPressed")?
                .build(),
            &connection,
            Some(64),
        )?;
        std::thread::spawn(move || {
            for message in presses.flatten() {
                let body = message.body();
                let Ok((component, id, _)) = body.deserialize::<(String, String, i64)>() else {
                    continue;
                };
                if component == COMPONENT {
                    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
                    emit(&format!("pressed\t{id}\t{}", now.as_millis()));
                }
            }
        });

        // Both names exist: Plasma 5 and 6 announce edits with the second one.
        let changes = MessageIterator::for_match_rule(
            MatchRule::builder()
                .msg_type(zbus::message::Type::Signal)
                .interface("org.kde.KGlobalAccel")?
                .member("yourShortcutsChanged")?
                .build(),
            &connection,
            Some(64),
        )?;
        std::thread::spawn(move || {
            for message in changes.flatten() {
                let body = message.body();
                let Ok((id, keys)) = body.deserialize::<(Vec<String>, Vec<WireSequence>)>() else {
                    continue;
                };
                if id.len() >= 2 && id[0] == COMPONENT {
                    emit(&format!("changed\t{}\t{}", id[1], first_key(&keys)));
                }
            }
        });

        // When the service restarts it forgets who owns each key. Leaving makes
        // the parent start over with a clean registration.
        let owners = MessageIterator::for_match_rule(
            MatchRule::builder()
                .msg_type(zbus::message::Type::Signal)
                .sender("org.freedesktop.DBus")?
                .member("NameOwnerChanged")?
                .arg(0, SERVICE)?
                .build(),
            &connection,
            Some(8),
        )?;
        std::thread::spawn(move || {
            if owners.flatten().next().is_some() {
                eprintln!("KGlobalAccel se reinició");
                std::process::exit(3);
            }
        });

        emit("ready");
        let mut active: BTreeMap<String, String> = BTreeMap::new();
        let release = |active: &BTreeMap<String, String>| {
            for (id, name) in active {
                let _: Result<(), _> = proxy.call("setInactive", &(action(id, name).to_vec(),));
            }
        };
        for line in std::io::stdin().lock().lines() {
            let line = line?;
            let part: Vec<&str> = line.split('\t').collect();
            match part[..] {
                ["set", id, name, key, default, force] => {
                    let id_list = action(id, name).to_vec();
                    let (key, default) = (key.parse()?, default.parse()?);
                    let _: () = proxy.call("doRegister", &(&id_list,))?;
                    let _: Vec<WireSequence> = proxy.call(
                        "setShortcutKeys",
                        &(&id_list, sequence(default), IS_DEFAULT),
                    )?;
                    let flags = if force == "1" { PRESENT | NO_AUTOLOADING } else { PRESENT };
                    let bound: Vec<WireSequence> =
                        proxy.call("setShortcutKeys", &(&id_list, sequence(key), flags))?;
                    active.insert(id.into(), name.into());
                    emit(&format!("bound\t{id}\t{}", first_key(&bound)));
                }
                ["keep", ..] => {
                    // Asked of KDE instead of remembered: a leftover from a crash
                    // or a deleted profile would silently hold on to its key.
                    for id in known_shortcuts(&connection, &proxy) {
                        if !part[1..].contains(&id.as_str()) {
                            active.remove(&id);
                            let _: Result<bool, _> =
                                proxy.call("unregister", &(COMPONENT, id.as_str()));
                        }
                    }
                }
                ["pause"] => release(&active),
                ["end"] => emit("done"),
                _ => return Err(format!("orden desconocida: {line}").into()),
            }
        }
        release(&active);
        Ok(())
    }
}
