//! The user's cloud Plugins as entries of the studio's plugin lists: each recorded copy, and each preset (a mapped
//! plugin's knobs, a fitted Autotune), by name. Filled as the cloud library is listed; read by the menus.

use std::cell::RefCell;
use std::path::PathBuf;

use crate::song::{ModuleInstance, plugin::intern};

/// What an entry adds.
#[derive(Clone, Debug)]
pub enum Kind {
    /// This module, as it is.
    Preset(Box<ModuleInstance>),
    /// A SoundFont Player that plays this recorded instrument, once its files are here.
    Copy(PathBuf),
}

#[derive(Clone, Debug)]
pub struct Plugin {
    pub uid: &'static str,
    pub name: &'static str,
    pub instrument: bool,
    pub kind: Kind,
}

// The app's thread's: the cloud library is listed there and the menus are drawn there.
thread_local! {
    static LIST: RefCell<Vec<Plugin>> = const { RefCell::new(Vec::new()) };
    /// Recorded copies added to a song whose files are still to come: channel id, instance id, path.
    static PENDING: RefCell<Vec<(i32, i32, PathBuf)>> = const { RefCell::new(Vec::new()) };
}

/// `source`'s plugin `folder`, as it is named in the lists.
pub fn title(source: &str, folder: &str) -> String {
    match source == folder || source.is_empty() {
        true => folder.to_owned(),
        false => format!("{source}: {folder}"),
    }
}

/// Lists an entry, in place of one of the same `path`.
pub fn register(path: &str, name: &str, instrument: bool, kind: Kind) {
    let uid = intern(&format!("cloud:{path}"));
    let name = intern(name);
    LIST.with_borrow_mut(|list| {
        list.retain(|p| p.uid != uid);
        list.push(Plugin {
            uid,
            name,
            instrument,
            kind,
        });
    });
}

/// Every entry, by name.
pub fn list() -> Vec<Plugin> {
    let mut list = LIST.with_borrow(Vec::clone);
    list.sort_by_key(|p| p.name);
    list
}

/// The modules of the presets listed that `wanted` takes.
pub fn presets(wanted: impl Fn(&ModuleInstance) -> bool) -> Vec<ModuleInstance> {
    LIST.with_borrow(|list| {
        (list.iter())
            .filter_map(|p| match &p.kind {
                Kind::Preset(module) if wanted(module) => Some((**module).clone()),
                _ => None,
            })
            .collect()
    })
}

pub fn get(uid: &str) -> Option<Plugin> {
    LIST.with_borrow(|list| list.iter().find(|p| p.uid == uid).cloned())
}

pub fn wait(channel: i32, instance: i32, path: PathBuf) {
    PENDING.with_borrow_mut(|pending| pending.push((channel, instance, path)));
}

/// The first waiting copy `ready` says is here, taken off the list.
pub fn take_ready(mut ready: impl FnMut(&std::path::Path) -> bool) -> Option<(i32, i32, PathBuf)> {
    PENDING.with_borrow_mut(|pending| {
        let at = pending.iter().position(|(_, _, path)| ready(path))?;
        Some(pending.remove(at))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::modules_browser::{InsertAt, ModuleOrdering, Row, Takes, add_plugin, rows};
    use honeydew_audio::mapped::MAPPED;

    #[test]
    fn a_cloud_plugin_is_listed_by_name_and_replaces_an_instrument() {
        let mut preset = ModuleInstance::new(MAPPED, 9);
        preset.file.custom_data = Some(b"KNOB{}".to_vec());
        let name = title("Cloud Test", "Glass");
        let kind = Kind::Preset(Box::new(preset));
        register("cloud-test/glass.flmpst", &name, true, kind);
        let listed = rows("cloud test", ModuleOrdering::Category, Takes::Instruments);
        assert!(
            listed
                .iter()
                .any(|r| matches!(r, Row::Item(e) if e.name() == name))
        );
        let uid = list().into_iter().find(|p| p.name == name).unwrap().uid;
        let mut rack = crate::song::Rack::default();
        let old = rack.add(1);
        let new = add_plugin(&mut rack, 1, uid, InsertAt::Replace(old)).unwrap();
        assert_eq!(rack.modules.len(), 1);
        let module = rack.get_mut(new).unwrap();
        assert_eq!(
            (module.type_id, module.file.custom_data.is_some()),
            (MAPPED, true)
        );
    }
}
