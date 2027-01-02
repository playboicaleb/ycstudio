// Honeydew (vendored addition), GPL-3.0-or-later.

//! The presets a CLAP plugin's file tells of (`preset-discovery`), and its loading of one (`preset-load`).

use std::ffi::{c_char, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::ptr;

use clap_sys::entry::clap_plugin_entry;
use clap_sys::ext::preset_load::{clap_plugin_preset_load, CLAP_EXT_PRESET_LOAD, CLAP_EXT_PRESET_LOAD_COMPAT};
use clap_sys::factory::preset_discovery::*;
use clap_sys::plugin::clap_plugin;
use clap_sys::universal_plugin_id::clap_universal_plugin_id;
use clap_sys::version::CLAP_VERSION;
use os_host::own_presets::{At, OwnPreset};

use crate::cstr;

/// More files than any plugin has presets.
const MOST: usize = 20_000;
/// Features that say nothing of what a preset sounds like.
const PLAIN: [&str; 8] = ["instrument", "synthesizer", "audio-effect", "note-effect", "stereo", "mono", "sampler", "factory"];

#[derive(Default)]
struct Told {
    /// Without the dot, in lower case; an empty one is any file.
    extensions: Vec<String>,
    /// The kind and the place.
    places: Vec<(u32, Option<String>)>,
}

unsafe extern "C" fn filetype(indexer: *const clap_preset_discovery_indexer, t: *const clap_preset_discovery_filetype) -> bool {
    unsafe {
        let told = &mut *((*indexer).indexer_data as *mut Told);
        told.extensions.push(cstr((*t).file_extension).trim_start_matches('.').to_lowercase());
    }
    true
}

unsafe extern "C" fn location(indexer: *const clap_preset_discovery_indexer, l: *const clap_preset_discovery_location) -> bool {
    unsafe {
        let told = &mut *((*indexer).indexer_data as *mut Told);
        told.places.push(((*l).kind, (!(*l).location.is_null()).then(|| cstr((*l).location))));
    }
    true
}

unsafe extern "C" fn soundpack(_: *const clap_preset_discovery_indexer, _: *const clap_preset_discovery_soundpack) -> bool {
    true
}

unsafe extern "C" fn no_extension(_: *const clap_preset_discovery_indexer, _: *const c_char) -> *const c_void {
    ptr::null()
}

/// What the plugin says of the presets of one place.
#[derive(Default)]
struct Said {
    name: String,
    key: Option<String>,
    features: Vec<String>,
    plugins: Vec<String>,
}

type Receiver = clap_preset_discovery_metadata_receiver;

unsafe fn last<'a>(r: *const Receiver) -> Option<&'a mut Said> {
    unsafe { &mut *((*r).receiver_data as *mut Vec<Said>) }.last_mut()
}

unsafe extern "C" fn on_error(_: *const Receiver, _: i32, _: *const c_char) {}
unsafe extern "C" fn begin(r: *const Receiver, name: *const c_char, key: *const c_char) -> bool {
    unsafe {
        let all = &mut *((*r).receiver_data as *mut Vec<Said>);
        all.push(Said { name: cstr(name), key: (!key.is_null()).then(|| cstr(key)), ..Said::default() });
        all.len() < MOST
    }
}
unsafe extern "C" fn plugin_id(r: *const Receiver, id: *const clap_universal_plugin_id) {
    unsafe {
        if let (Some(said), false) = (last(r), id.is_null()) {
            said.plugins.push(cstr((*id).id));
        }
    }
}
unsafe extern "C" fn text(_: *const Receiver, _: *const c_char) {}
unsafe extern "C" fn flags(_: *const Receiver, _: u32) {}
unsafe extern "C" fn timestamps(_: *const Receiver, _: u64, _: u64) {}
unsafe extern "C" fn extra(_: *const Receiver, _: *const c_char, _: *const c_char) {}
unsafe extern "C" fn feature(r: *const Receiver, f: *const c_char) {
    unsafe {
        if let Some(said) = last(r) {
            said.features.push(cstr(f));
        }
    }
}

/// The files under `root` with one of `extensions`.
fn files(root: &Path, extensions: &[String]) -> Vec<PathBuf> {
    let fits = |p: &Path| {
        let x = p.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
        extensions.is_empty() || extensions.iter().any(|e| e.is_empty() || *e == x)
    };
    if root.is_file() {
        return vec![root.to_owned()];
    }
    let (mut found, mut open) = (Vec::new(), vec![(root.to_owned(), 0)]);
    while let Some((folder, deep)) = open.pop() {
        for path in std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path()) {
            if path.is_dir() {
                if deep < 8 {
                    open.push((path, deep + 1));
                }
            } else if fits(&path) && found.len() < MOST {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

/// The presets `entry`'s file has for plugin `id`.
pub(crate) unsafe fn presets(entry: *const clap_plugin_entry, id: &str) -> Vec<OwnPreset> {
    let mut found = Vec::new();
    unsafe {
        let factory = |name: &CStr| (*entry).get_factory.map_or(ptr::null(), |f| f(name.as_ptr()));
        let mut factory_ = factory(CLAP_PRESET_DISCOVERY_FACTORY_ID);
        if factory_.is_null() {
            factory_ = factory(CLAP_PRESET_DISCOVERY_FACTORY_ID_COMPAT);
        }
        let Some(factory) = (factory_ as *const clap_preset_discovery_factory).as_ref() else { return found };
        let (Some(count), Some(descriptor), Some(create)) = (factory.count, factory.get_descriptor, factory.create) else { return found };
        for i in 0..count(factory) {
            let Some(d) = descriptor(factory, i).as_ref() else { continue };
            let mut told = Told::default();
            let indexer = clap_preset_discovery_indexer {
                clap_version: CLAP_VERSION,
                name: crate::HOST_NAME.as_ptr(),
                vendor: crate::HOST_URL.as_ptr(),
                url: crate::HOST_URL.as_ptr(),
                version: crate::HOST_VERSION.as_ptr(),
                indexer_data: &mut told as *mut Told as *mut c_void,
                declare_filetype: Some(filetype),
                declare_location: Some(location),
                declare_soundpack: Some(soundpack),
                get_extension: Some(no_extension),
            };
            let provider = create(factory, &indexer, d.id);
            let Some(p) = provider.as_ref() else { continue };
            if p.init.is_some_and(|init| init(provider)) {
                let Told { extensions, places } = std::mem::take(&mut told);
                for (kind, place) in places {
                    of_place(p, id, kind, place, &extensions, &mut found);
                }
            }
            if let Some(destroy) = p.destroy {
                destroy(provider);
            }
        }
    }
    found.truncate(MOST);
    found
}

unsafe fn of_place(p: &clap_preset_discovery_provider, id: &str, kind: u32, place: Option<String>, extensions: &[String], found: &mut Vec<OwnPreset>) {
    let Some(metadata) = p.get_metadata else { return };
    let root = place.as_deref().map(PathBuf::from).unwrap_or_default();
    let in_files = kind == CLAP_PRESET_DISCOVERY_LOCATION_FILE;
    let each: Vec<Option<PathBuf>> = if in_files { files(&root, extensions).into_iter().map(Some).collect() } else { vec![None] };
    for file in each {
        let place = file.as_ref().map(|f| f.to_string_lossy().into_owned());
        let c = place.as_ref().and_then(|p| CString::new(p.as_str()).ok());
        let mut said: Vec<Said> = Vec::new();
        let receiver = clap_preset_discovery_metadata_receiver {
            receiver_data: &mut said as *mut Vec<Said> as *mut c_void,
            on_error: Some(on_error),
            begin_preset: Some(begin),
            add_plugin_id: Some(plugin_id),
            set_soundpack_id: Some(text),
            set_flags: Some(flags),
            add_creator: Some(text),
            set_description: Some(text),
            set_timestamps: Some(timestamps),
            add_feature: Some(feature),
            add_extra_info: Some(extra),
        };
        if !unsafe { metadata(p, kind, c.as_ref().map_or(ptr::null(), |c| c.as_ptr()), &receiver) } {
            continue;
        }
        let folders: Vec<String> = (file.as_deref())
            .and_then(|f| f.parent()?.strip_prefix(&root).ok())
            .map(|f| f.iter().map(|p| p.to_string_lossy().into_owned()).collect())
            .unwrap_or_default();
        for s in std::mem::take(&mut said) {
            if !s.plugins.is_empty() && !s.plugins.iter().any(|p| p == id) {
                continue;
            }
            let tag = s.features.iter().find(|f| !PLAIN.contains(&f.as_str()));
            let category = if folders.is_empty() { tag.map(|t| vec![capital(t)]).unwrap_or_default() } else { folders.clone() };
            let stem = || file.as_deref().and_then(|f| f.file_stem()).unwrap_or_default().to_string_lossy().into_owned();
            let name = if s.name.trim().is_empty() { stem() } else { s.name.trim().to_owned() };
            if !name.is_empty() {
                found.push(OwnPreset { category, name, at: At::Place { kind, place: place.clone(), key: s.key } });
            }
        }
    }
}

fn capital(tag: &str) -> String {
    let mut c = tag.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// Has `plugin` load the preset at `at`.
pub(crate) unsafe fn load(plugin: *const clap_plugin, at: &At) -> bool {
    let At::Place { kind, place, key } = at else { return false };
    let text = |s: &Option<String>| s.as_ref().and_then(|s| CString::new(s.as_str()).ok());
    let (place, key) = (text(place), text(key));
    let ptr = |c: &Option<CString>| c.as_ref().map_or(ptr::null(), |c| c.as_ptr());
    unsafe {
        let ext = |name: &CStr| (*plugin).get_extension.map_or(ptr::null(), |g| g(plugin, name.as_ptr())) as *const clap_plugin_preset_load;
        let load = ext(CLAP_EXT_PRESET_LOAD).as_ref().or_else(|| ext(CLAP_EXT_PRESET_LOAD_COMPAT).as_ref());
        load.and_then(|l| l.from_location).is_some_and(|f| f(plugin, *kind, ptr(&place), ptr(&key)))
    }
}
