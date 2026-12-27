//! Lets the desktop remember what was shared with Clipper.
//!
//! Chromium asks the ScreenCast portal for a permission that ends with the
//! process (persist_mode 1) and keeps the restore token to itself. Both travel
//! through two GDBus functions that the executable imports, so this module
//! redirects those imports, inside this process only, to ask for a lasting
//! permission (persist_mode 2) and to keep one token per Clipper source. If
//! anything does not match, nothing is changed and the desktop simply asks again.
use napi_derive::napi;
use std::{
    collections::HashMap,
    ffi::{c_char, c_int, c_void, CStr, CString},
    ptr,
    sync::{Mutex, OnceLock},
};

type Ptr = *mut c_void;
type Str = *const c_char;
type ProxyCall = unsafe extern "C" fn(Ptr, Str, Ptr, c_int, c_int, Ptr, Ptr, Ptr);
type SignalCallback = unsafe extern "C" fn(Ptr, Str, Str, Str, Str, Ptr, Ptr);
type Subscribe = unsafe extern "C" fn(
    Ptr, Str, Str, Str, Str, Str, c_int, Option<SignalCallback>, Ptr, Ptr,
) -> u32;

struct Gio {
    call: ProxyCall,
    subscribe: Subscribe,
    unsubscribe: unsafe extern "C" fn(Ptr, u32),
    interface: unsafe extern "C" fn(Ptr) -> Str,
    child: unsafe extern "C" fn(Ptr, usize) -> Ptr,
    children: unsafe extern "C" fn(Ptr) -> usize,
    type_string: unsafe extern "C" fn(Ptr) -> Str,
    lookup: unsafe extern "C" fn(Ptr, Str, Ptr) -> Ptr,
    string: unsafe extern "C" fn(Ptr, *mut usize) -> Str,
    unref: unsafe extern "C" fn(Ptr),
    ref_sink: unsafe extern "C" fn(Ptr) -> Ptr,
    dict_new: unsafe extern "C" fn(Ptr) -> Ptr,
    dict_insert: unsafe extern "C" fn(Ptr, Str, Ptr),
    dict_end: unsafe extern "C" fn(Ptr) -> Ptr,
    dict_unref: unsafe extern "C" fn(Ptr),
    new_uint32: unsafe extern "C" fn(u32) -> Ptr,
    new_string: unsafe extern "C" fn(Str) -> Ptr,
    new_tuple: unsafe extern "C" fn(*const Ptr, usize) -> Ptr,
}

#[derive(Default)]
struct State {
    /// Source about to be requested, with the token saved for it.
    next: Option<(String, Option<String>)>,
    sessions: HashMap<String, String>,
    requests: HashMap<String, String>,
    /// Which source each token handed to Chromium belongs to.
    owners: HashMap<String, String>,
    fresh: HashMap<String, String>,
}

static GIO: OnceLock<Gio> = OnceLock::new();
static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with_state<T>(action: impl FnOnce(&mut State) -> T) -> T {
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    action(state.get_or_insert_with(State::default))
}

unsafe fn text(value: Str) -> String {
    if value.is_null() {
        String::new()
    } else {
        CStr::from_ptr(value).to_string_lossy().into_owned()
    }
}

impl Gio {
    unsafe fn load() -> Option<Self> {
        macro_rules! symbol {
            ($name:literal) => {{
                let found = libc::dlsym(libc::RTLD_DEFAULT, $name.as_ptr());
                if found.is_null() {
                    return None;
                }
                std::mem::transmute(found)
            }};
        }
        Some(Self {
            call: symbol!(c"g_dbus_proxy_call"),
            subscribe: symbol!(c"g_dbus_connection_signal_subscribe"),
            unsubscribe: symbol!(c"g_dbus_connection_signal_unsubscribe"),
            interface: symbol!(c"g_dbus_proxy_get_interface_name"),
            child: symbol!(c"g_variant_get_child_value"),
            children: symbol!(c"g_variant_n_children"),
            type_string: symbol!(c"g_variant_get_type_string"),
            lookup: symbol!(c"g_variant_lookup_value"),
            string: symbol!(c"g_variant_get_string"),
            unref: symbol!(c"g_variant_unref"),
            ref_sink: symbol!(c"g_variant_ref_sink"),
            dict_new: symbol!(c"g_variant_dict_new"),
            dict_insert: symbol!(c"g_variant_dict_insert_value"),
            dict_end: symbol!(c"g_variant_dict_end"),
            dict_unref: symbol!(c"g_variant_dict_unref"),
            new_uint32: symbol!(c"g_variant_new_uint32"),
            new_string: symbol!(c"g_variant_new_string"),
            new_tuple: symbol!(c"g_variant_new_tuple"),
        })
    }

    unsafe fn child_text(&self, value: Ptr, index: usize) -> String {
        let child = (self.child)(value, index);
        let result = text((self.string)(child, ptr::null_mut()));
        (self.unref)(child);
        result
    }

    unsafe fn option(&self, options: Ptr, key: &CStr) -> Option<String> {
        let value = (self.lookup)(options, key.as_ptr(), ptr::null_mut());
        if value.is_null() {
            return None;
        }
        let found = (text((self.type_string)(value)) == "s")
            .then(|| text((self.string)(value, ptr::null_mut())));
        (self.unref)(value);
        found
    }

    /// Same request, asking the desktop to keep the permission.
    unsafe fn lasting(&self, parameters: Ptr) -> Option<Ptr> {
        if text((self.type_string)(parameters)) != "(oa{sv})" {
            return None;
        }
        let options = (self.child)(parameters, 1);
        let mode = (self.lookup)(options, c"persist_mode".as_ptr(), ptr::null_mut());
        if mode.is_null() {
            // This desktop's portal is too old to remember anything.
            (self.unref)(options);
            return None;
        }
        (self.unref)(mode);
        let given = self.option(options, c"restore_token");
        let session = self.child_text(parameters, 0);
        let (source, saved) = with_state(|state| {
            let source = match &given {
                Some(token) => state.owners.get(token).cloned().map(|s| (s, None)),
                None => state.next.take(),
            }?;
            state.sessions.insert(session, source.0.clone());
            Some(source)
        })
        .map_or((None, None), |(source, saved)| (Some(source), saved));
        if source.is_none() {
            (self.unref)(options);
            return None;
        }
        let dict = (self.dict_new)(options);
        (self.dict_insert)(dict, c"persist_mode".as_ptr(), (self.new_uint32)(2));
        if let Some(token) = saved.and_then(|t| CString::new(t).ok()) {
            (self.dict_insert)(dict, c"restore_token".as_ptr(), (self.new_string)(token.as_ptr()));
        }
        let members = [(self.child)(parameters, 0), (self.dict_end)(dict)];
        let result = (self.new_tuple)(members.as_ptr(), 2);
        (self.unref)(members[0]);
        (self.dict_unref)(dict);
        (self.unref)(options);
        Some(result)
    }

    /// Links the coming answer to its source through the request's own token.
    unsafe fn note_start(&self, parameters: Ptr) {
        if text((self.type_string)(parameters)) != "(osa{sv})" {
            return;
        }
        let options = (self.child)(parameters, 2);
        let request = self.option(options, c"handle_token");
        (self.unref)(options);
        let session = self.child_text(parameters, 0);
        with_state(|state| {
            if let (Some(source), Some(request)) = (state.sessions.remove(&session), request) {
                state.requests.insert(request, source);
            }
        });
    }
}

unsafe extern "C" fn proxy_call(
    proxy: Ptr, method: Str, parameters: Ptr, flags: c_int, timeout: c_int,
    cancellable: Ptr, callback: Ptr, data: Ptr,
) {
    let Some(gio) = GIO.get() else { return };
    let mut sent = parameters;
    if !parameters.is_null()
        && text((gio.interface)(proxy)) == "org.freedesktop.portal.ScreenCast"
    {
        match text(method).as_str() {
            "SelectSources" => {
                if let Some(replacement) = gio.lasting(parameters) {
                    // The original was handed over to be consumed by the call.
                    (gio.unref)((gio.ref_sink)(parameters));
                    sent = replacement;
                }
            }
            "Start" => gio.note_start(parameters),
            _ => {}
        }
    }
    (gio.call)(proxy, method, sent, flags, timeout, cancellable, callback, data)
}

unsafe extern "C" fn on_response(
    connection: Ptr, _: Str, path: Str, _: Str, _: Str, parameters: Ptr, data: Ptr,
) {
    let Some(gio) = GIO.get() else { return };
    let id = Box::from_raw(data as *mut u32);
    (gio.unsubscribe)(connection, *id);
    let path = text(path);
    let Some(source) = with_state(|s| s.requests.remove(path.rsplit('/').next().unwrap_or("")))
    else {
        return;
    };
    if (gio.children)(parameters) != 2 {
        return;
    }
    let results = (gio.child)(parameters, 1);
    if let Some(token) = gio.option(results, c"restore_token").filter(|t| !t.is_empty()) {
        with_state(|state| {
            state.owners.insert(token.clone(), source.clone());
            state.fresh.insert(source, token);
        });
    }
    (gio.unref)(results);
}

unsafe extern "C" fn subscribe(
    connection: Ptr, sender: Str, interface: Str, member: Str, path: Str, arg0: Str,
    flags: c_int, callback: Option<SignalCallback>, data: Ptr, free: Ptr,
) -> u32 {
    let Some(gio) = GIO.get() else { return 0 };
    if !path.is_null() && text(member) == "Response"
        && text(interface) == "org.freedesktop.portal.Request"
    {
        // Subscribed first, so the token is known before Chromium reuses it.
        let id = Box::into_raw(Box::new(0u32));
        *id = (gio.subscribe)(
            connection, sender, interface, member, path, arg0, flags,
            Some(on_response), id.cast(), ptr::null_mut(),
        );
    }
    (gio.subscribe)(connection, sender, interface, member, path, arg0, flags, callback, data, free)
}

/// Points the executable's own import slots for `targets` at new functions.
unsafe fn redirect(targets: &[(&CStr, *const c_void)]) -> bool {
    struct Search<'a> {
        targets: &'a [(&'a CStr, *const c_void)],
        slots: Vec<(*mut *const c_void, *const c_void)>,
        found: Vec<bool>,
    }
    unsafe extern "C" fn visit(info: *mut libc::dl_phdr_info, _: usize, data: Ptr) -> c_int {
        let info = &*info;
        let search = &mut *(data as *mut Search);
        let base = info.dlpi_addr as usize;
        let headers = std::slice::from_raw_parts(info.dlpi_phdr, info.dlpi_phnum as usize);
        let Some(dynamic) = headers.iter().find(|h| h.p_type == libc::PT_DYNAMIC) else {
            return 1;
        };
        let mut entry = (base + dynamic.p_vaddr as usize) as *const [usize; 2];
        // DT_PLTRELSZ, DT_STRTAB, DT_SYMTAB, DT_RELA, DT_RELASZ, DT_JMPREL
        let mut value = [0usize; 24];
        while (*entry)[0] != 0 {
            if (*entry)[0] < value.len() {
                value[(*entry)[0]] = (*entry)[1];
            }
            entry = entry.add(1);
        }
        // glibc relocates these addresses in place; others leave offsets.
        let at = |address: usize| if address < base { address + base } else { address };
        let (strings, symbols) = (at(value[5]), at(value[6]));
        for (table, size) in [(at(value[7]), value[8]), (at(value[23]), value[2])] {
            for i in 0..size / size_of::<libc::Elf64_Rela>() {
                let rela = &*(table as *const libc::Elf64_Rela).add(i);
                // R_X86_64_64, GLOB_DAT and JUMP_SLOT hold a symbol's address.
                if !matches!(rela.r_info as u32, 1 | 6 | 7) {
                    continue;
                }
                let symbol = &*(symbols as *const libc::Elf64_Sym).add((rela.r_info >> 32) as usize);
                let name = CStr::from_ptr((strings + symbol.st_name as usize) as Str);
                if let Some(n) = search.targets.iter().position(|(t, _)| *t == name) {
                    search.slots.push(((base + rela.r_offset as usize) as _, search.targets[n].1));
                    search.found[n] = true;
                }
            }
        }
        1 // Only the executable itself, which is always listed first.
    }
    let mut search = Search { targets, slots: Vec::new(), found: vec![false; targets.len()] };
    libc::dl_iterate_phdr(Some(visit), (&mut search as *mut Search).cast());
    if search.found.contains(&false) {
        return false;
    }
    let page = libc::sysconf(libc::_SC_PAGESIZE) as usize;
    for (slot, _) in &search.slots {
        let start = *slot as usize & !(page - 1);
        if libc::mprotect(start as Ptr, page, libc::PROT_READ | libc::PROT_WRITE) != 0 {
            return false;
        }
    }
    for (slot, function) in &search.slots {
        ptr::write_volatile(*slot, *function);
    }
    for (slot, _) in &search.slots {
        libc::mprotect((*slot as usize & !(page - 1)) as Ptr, page, libc::PROT_READ);
    }
    true
}

#[napi]
pub fn install_portal_memory() -> bool {
    static INSTALLED: OnceLock<bool> = OnceLock::new();
    *INSTALLED.get_or_init(|| unsafe {
        let Some(gio) = Gio::load() else { return false };
        let _ = GIO.set(gio);
        redirect(&[
            (c"g_dbus_proxy_call", proxy_call as *const c_void),
            (c"g_dbus_connection_signal_subscribe", subscribe as *const c_void),
        ])
    })
}

/// Names the source that the next portal dialog is for. Without one, the
/// request goes through untouched and nothing is remembered.
#[napi]
pub fn expect_portal_source(source: Option<String>, token: Option<String>) {
    with_state(|state| state.next = source.map(|s| (s, token)));
}

#[napi(object)]
pub struct PortalToken {
    pub source: String,
    pub token: String,
}

/// Tokens received since the last call. Each one works a single time.
#[napi]
pub fn take_portal_tokens() -> Vec<PortalToken> {
    with_state(|state| state.fresh.drain().map(|(source, token)| PortalToken { source, token }).collect())
}
