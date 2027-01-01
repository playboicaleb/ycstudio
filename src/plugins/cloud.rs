//! The user's cloud Plugins as entries of the studio's plugin lists: each recorded copy, and each preset (a mapped
//! plugin's knobs, a fitted Autotune), by name. Filled as the cloud library is listed; read by the menus.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::Arc;

use honeydew_audio::mapped::MAPPED;

use crate::project_files::CLOUD_PLUGINS;
use crate::song::ModuleInstance;
use crate::song::plugin::{PluginRef, intern};

/// What an entry adds.
#[derive(Clone, Debug)]
pub enum Kind {
    /// This module, as it is.
    Preset(Arc<ModuleInstance>),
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

/// The preset of a mapped plugin that is always there, as it was mapped.
pub const GENERAL: &str = "General";

impl Plugin {
    /// The plugin this is a preset of, when it was mapped ([`super::maps`]).
    fn mapped(&self) -> Option<(&str, &str)> {
        match &self.kind {
            Kind::Preset(module) if super::maps::has(module) || super::maps::shares(module) => {
                let plugin = module.file.plugin.as_deref()?;
                Some((&plugin.name, &module.file.preset_name))
            }
            // The Knobs name no plugin: the library's folder does (`<plugin>/<preset>/<file>`).
            Kind::Preset(module) if module.type_id == MAPPED => {
                let path = self
                    .uid
                    .strip_prefix("cloud:")?
                    .strip_prefix(CLOUD_PLUGINS)?;
                Some((path.split_once('/')?.0, &module.file.preset_name))
            }
            _ => None,
        }
    }

    /// Whether it is a preset with its map in it.
    pub fn whole(&self) -> bool {
        matches!(&self.kind, Kind::Preset(module) if super::maps::has(module))
    }

    /// Whether it is its plugin's [`GENERAL`].
    pub fn general(&self) -> bool {
        self.mapped().is_some_and(|(_, preset)| preset == GENERAL)
    }
}

/// The presets of the mapped plugin called `plugin`, by uid and name: [`GENERAL`], then the others by name.
pub fn for_module(module: &ModuleInstance) -> Vec<(&'static str, String)> {
    let Some(reference) = module
        .file
        .plugin
        .as_deref()
        .filter(|p| !p.id.is_empty() && !p.format.is_empty())
    else {
        return plugin_of(module).map_or_else(Vec::new, |name| of(&name));
    };
    LIST.with_borrow(|list| {
        let mut matches: Vec<_> = list
            .iter()
            .filter_map(|p| {
                let Kind::Preset(m) = &p.kind else {
                    return None;
                };
                let (_, name) = p.mapped()?;
                (m.type_id == module.type_id && m.file.plugin.as_deref()?.uid() == reference.uid())
                    .then(|| {
                        (
                            p.uid,
                            name.to_owned(),
                            super::maps::likeness(m).unwrap_or(-1.0),
                        )
                    })
            })
            .collect();
        matches.sort_by(|a, b| {
            (a.1 != GENERAL, a.1.to_lowercase())
                .cmp(&(b.1 != GENERAL, b.1.to_lowercase()))
                .then_with(|| b.2.total_cmp(&a.2))
        });
        matches
            .into_iter()
            .map(|(uid, name, _)| (uid, name))
            .collect()
    })
}

pub fn of(plugin: &str) -> Vec<(&'static str, String)> {
    LIST.with_borrow(|list| {
        let mut of: Vec<_> = (list.iter())
            .filter_map(|p| {
                let (of, preset) = p.mapped()?;
                (of.trim().eq_ignore_ascii_case(plugin.trim())).then(|| (p.uid, preset.to_owned()))
            })
            .collect();
        of.sort_by_key(|(_, name)| (name != GENERAL, name.to_lowercase()));
        of
    })
}

/// The mapped plugin whose presets `module` can take: the one it hosts, or, for the Knobs, the one its preset is of.
pub fn plugin_of(module: &ModuleInstance) -> Option<String> {
    if module.type_id != MAPPED {
        return module.file.plugin.as_deref().map(|p| p.name.clone());
    }
    let same = |p: &Plugin, by_name: bool| match &p.kind {
        Kind::Preset(m) if m.type_id == MAPPED => match by_name {
            true => m.file.preset_name == module.file.preset_name,
            false => m.file.custom_data == module.file.custom_data,
        },
        _ => false,
    };
    LIST.with_borrow(|list| {
        // The waves tell two plugins' presets of one name apart.
        (list.iter().find(|p| same(p, false)))
            .or_else(|| list.iter().find(|p| same(p, true)))
            .and_then(|p| Some(p.mapped()?.0.to_owned()))
    })
}

/// The plugin that the entry `uid` is a preset of, as the library's folder names it (`<plugin>/<preset>/<file>`).
pub fn family(uid: &str) -> Option<String> {
    let path = uid.strip_prefix("cloud:")?.strip_prefix(CLOUD_PLUGINS)?;
    let (plugin, preset) = path.split_once('/')?;
    preset.contains('/').then(|| plugin.to_owned())
}

/// A plugin's name without what tells its formats apart, as the account's API takes it (`plainPlugin`).
pub(crate) fn plain(name: &str) -> String {
    const FORMATS: [&str; 14] = [
        "vst", "vst2", "vst3", "vsti", "vst2i", "vst3i", "clap", "au", "x64", "x86", "64bit",
        "32bit", "64bits", "32bits",
    ];
    let words = name.split(|c: char| !c.is_alphanumeric());
    let plain: String = (words.map(str::to_lowercase))
        .filter(|w| !FORMATS.contains(&w.as_str()))
        .collect();
    match plain.is_empty() {
        true => name.trim().to_lowercase(),
        false => plain,
    }
}

/// Whether the two names are of one plugin.
#[cfg_attr(not(desktop), allow(dead_code))]
pub fn one(a: &str, b: &str) -> bool {
    plain(a) == plain(b)
}

/// Whether the library has the plugin `module` with its knobs where they are now: a mapped preset, by itself.
#[cfg_attr(not(desktop), allow(dead_code))]
pub fn holds(module: &ModuleInstance) -> bool {
    let Some(plugin) = module.file.plugin.as_deref() else {
        return false;
    };
    let near = |m: &ModuleInstance| {
        let pairs = m.params.iter().zip(&module.params);
        // A plugin may round what it is told.
        m.params.len() == module.params.len()
            && m.params.len() > 1
            && pairs.skip(1).all(|(a, b)| (a - b).abs() < 0.004)
    };
    !presets(|m| {
        let same = |p: &PluginRef| {
            p.same_identity(plugin) && (near(m) || !p.state.is_empty() && p.state == plugin.state)
        };
        m.type_id == module.type_id && m.file.plugin.as_deref().is_some_and(same)
    })
    .is_empty()
}

/// Whether the library has a recorded preset called `preset` of the plugin called `plugin`.
#[cfg_attr(not(desktop), allow(dead_code))]
pub fn recorded(plugin: &str, preset: &str) -> bool {
    let (plugin, preset) = (plain(plugin), preset.trim());
    let is = |p: &Plugin| {
        let path = p.uid.strip_prefix("cloud:")?.strip_prefix(CLOUD_PLUGINS)?;
        let mut parts = path.split('/');
        let (family, name) = (parts.next()?, parts.next()?);
        Some(plain(family) == plugin && name.eq_ignore_ascii_case(preset))
    };
    !preset.is_empty() && LIST.with_borrow(|list| list.iter().any(|p| is(p) == Some(true)))
}

/// Whether `name` is that of some plugin, installed here or of the library, maybe with a number after it (`Purity 2`).
#[cfg_attr(not(desktop), allow(dead_code))]
pub fn is_plugin_name(name: &str) -> bool {
    let counted = |c: char| c.is_ascii_digit() || matches!(c, ' ' | '(' | ')');
    let names = [plain(name), plain(name.trim_end_matches(counted))];
    let is = |plugin: &str| names.contains(&plain(plugin));
    !name.trim().is_empty()
        && (super::available().iter().any(|p| is(&p.name))
            || LIST.with_borrow(|l| l.iter().any(|p| family(p.uid).is_some_and(|f| is(&f)))))
}

/// Takes the entry `uid` off the list.
pub fn remove(uid: &str) {
    LIST.with_borrow_mut(|list| list.retain(|p| p.uid != uid));
}

/// Every plugin, by name: a mapped one once, its presets being on its card ([`of`]), and a recorded one once too,
/// whose presets the page's panel lists (`app/panels.rs`).
pub fn list() -> Vec<Plugin> {
    let mut list = LIST.with_borrow(Vec::clone);
    let first = |p: &Plugin| {
        let (plugin, _) = p.mapped()?;
        let entries = match &p.kind {
            Kind::Preset(m) => for_module(m),
            _ => of(plugin),
        };
        entries.first().map(|&(uid, _)| uid)
    };
    list.retain(|p| first(p).is_none_or(|uid| uid == p.uid));
    for p in &mut list {
        if let Some(name) = p.mapped().map(|(plugin, _)| intern(plugin)) {
            p.name = name;
        }
    }
    let mut recorded = std::collections::HashSet::new();
    list.sort_by_key(|p| p.name);
    list.retain_mut(|p| {
        let Some(plugin) = family(p.uid).filter(|_| matches!(p.kind, Kind::Copy(_))) else {
            return true;
        };
        let first = recorded.insert(plain(&plugin));
        p.name = intern(&plugin);
        first
    });
    let installed = super::available();
    list.retain(|p| {
        let Kind::Preset(m) = &p.kind else {
            return true;
        };
        let Some(plugin) = m.file.plugin.as_deref() else {
            return true;
        };
        !installed.iter().any(|i| i.uid == plugin.uid())
    });
    list.sort_by_key(|p| p.name);
    list
}

/// The modules of the presets listed that `wanted` takes.
pub fn presets(wanted: impl Fn(&ModuleInstance) -> bool) -> Vec<Arc<ModuleInstance>> {
    LIST.with_borrow(|list| {
        (list.iter())
            .filter_map(|p| match &p.kind {
                Kind::Preset(module) if wanted(module) => Some(module.clone()),
                _ => None,
            })
            .collect()
    })
}

/// The entry `uid`, its map in it.
pub fn get(uid: &str) -> Option<Plugin> {
    let mut found = LIST.with_borrow(|list| list.iter().find(|p| p.uid == uid).cloned())?;
    if let Kind::Preset(module) = &mut found.kind
        && super::maps::shares(module)
    {
        let plugin = module.file.plugin.as_deref()?;
        let whole = presets(|m| {
            let same = |p: &PluginRef| p.same_identity(plugin);
            m.type_id == module.type_id
                && super::maps::has(m)
                && m.file.plugin.as_deref().is_some_and(same)
        });
        // Without it there is nothing it could play.
        let data = whole
            .iter()
            .max_by(|a, b| {
                super::maps::likeness(a)
                    .unwrap_or_default()
                    .total_cmp(&super::maps::likeness(b).unwrap_or_default())
            })?
            .file
            .custom_data
            .clone();
        Arc::make_mut(module).file.custom_data = data;
    }
    Some(found)
}

pub fn wait(channel: i32, instance: i32, path: PathBuf) {
    PENDING.with_borrow_mut(|pending| {
        // Picked after another that is still to come: only the last one goes in.
        pending.retain(|(c, i, _)| (*c, *i) != (channel, instance));
        pending.push((channel, instance, path));
    });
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

    #[test]
    fn the_knobs_presets_are_their_plugins_by_the_librarys_folders() {
        let add = |plugin: &str, preset: &str, waves: &[u8]| {
            let mut module = ModuleInstance::new(MAPPED, 9);
            module.file.custom_data = Some(waves.to_vec());
            module.file.preset_name = preset.to_owned();
            let path = format!("{CLOUD_PLUGINS}{plugin}/{preset}/{preset}.flmpst");
            let kind = Kind::Preset(Arc::new(module.clone()));
            register(&path, &title(plugin, preset), true, kind);
            module
        };
        let pad = add("Knobs Test", "Pad", b"KNOB1");
        add("Knobs Test", "Bell", b"KNOB2");
        let other = add("Knobs Other", "Pad", b"KNOB3");
        assert_eq!(plugin_of(&pad).as_deref(), Some("Knobs Test"));
        assert_eq!(plugin_of(&other).as_deref(), Some("Knobs Other"));
        let names: Vec<_> = of("Knobs Test").into_iter().map(|(_, n)| n).collect();
        assert_eq!(names, ["Bell", "Pad"]);
        assert_eq!(plugin_of(&ModuleInstance::new(1, 1)), None);
    }

    #[test]
    fn what_the_library_has_of_a_plugin_is_told_by_its_knobs_or_its_name() {
        let mut had = ModuleInstance::new(crate::song::plugin::PLUGIN_INSTRUMENT, 1);
        had.params = [1.0, 0.25, 0.5].into_iter().collect();
        let plugin = PluginRef {
            format: "vst3".into(),
            id: "HOLDS".into(),
            name: "Holds Test".into(),
            state: b"one".to_vec().into(),
            ..PluginRef::default()
        };
        had.file.plugin = Some(Box::new(plugin));
        let path = format!("{CLOUD_PLUGINS}Holds Test/Lead/Lead.flmpst");
        register(&path, "Lead", true, Kind::Preset(Arc::new(had.clone())));
        // The knobs a hair off, its state written another way.
        let mut now = had.clone();
        now.params = [1.0, 0.2501, 0.5].into_iter().collect();
        now.file.plugin.as_mut().unwrap().state = b"two".to_vec().into();
        assert!(holds(&now));
        now.params = [1.0, 0.4, 0.5].into_iter().collect();
        assert!(!holds(&now));
        now.file.plugin.as_mut().unwrap().state = b"one".to_vec().into();
        assert!(holds(&now), "the same state");
        now.file.plugin.as_mut().unwrap().id = "ANOTHER".into();
        assert!(!holds(&now));

        let path = format!("{CLOUD_PLUGINS}Banked/Glass/Glass.sfz");
        register(&path, "Banked: Glass", true, Kind::Copy("Glass.sfz".into()));
        assert!(recorded("Banked (VST3)", "glass "));
        assert!(!recorded("Banked", "Hall") && !recorded("Banked 2", "Glass"));
        assert!(!recorded("Banked", ""));
    }

    #[test]
    fn a_cloud_plugin_is_listed_by_name_and_replaces_an_instrument() {
        let mut preset = ModuleInstance::new(MAPPED, 9);
        preset.file.custom_data = Some(b"KNOB{}".to_vec());
        let name = title("Cloud Test", "Glass");
        let kind = Kind::Preset(Arc::new(preset));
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
