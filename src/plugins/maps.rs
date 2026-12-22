//! The maps plugin modules carry in their data ([`super::mapping`] makes them): what plays, and what the card shows, where
//! the plugin itself does not run.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use honeydew_audio::{automap, autotune_map};

use crate::song::plugin::{PLUGIN_EFFECT, PLUGIN_INSTRUMENT};
use crate::song::{ModuleInstance, Song};

/// A mapped knob on the card.
#[derive(Clone, Debug, PartialEq)]
pub struct Knob {
    /// The module's param.
    pub param: usize,
    /// What the plugin shows along its turn, evenly spread.
    pub texts: Vec<String>,
}

impl Knob {
    /// The plugin's text at `value`.
    pub fn text(&self, value: f32) -> String {
        let last = self.texts.len().saturating_sub(1);
        match self
            .texts
            .get((value.clamp(0.0, 1.0) * last as f32).round() as usize)
        {
            Some(text) if !text.is_empty() => text.clone(),
            _ => format!("{:.0}%", 100.0 * value),
        }
    }
}

/// The corrector's map `module` carries.
pub fn corrector(module: &ModuleInstance) -> Option<autotune_map::Map> {
    let data = module.file.custom_data.as_deref()?;
    let json = data.strip_prefix(autotune_map::MAGIC)?;
    let map: autotune_map::Map = serde_json::from_slice(json).ok()?;
    map.sound().then_some(map)
}

/// Whether `module` is an instrument plugin with its map.
pub fn instrument(module: &ModuleInstance) -> bool {
    module.type_id == PLUGIN_INSTRUMENT && data(module).is_some()
}

/// Whether `module` is a plugin with its map.
pub fn has(module: &ModuleInstance) -> bool {
    data(module).is_some()
}

/// Gives `module`, a plugin whose map the user has, that map. Whether it has one now.
pub fn complete(module: &mut ModuleInstance) -> bool {
    if has(module) {
        return true;
    }
    let Some(plugin) = module.file.plugin.as_deref().map(|p| p.name.clone()) else {
        return false;
    };
    let of = super::cloud::of(&plugin);
    let map = (of.first()).and_then(|(uid, _)| match super::cloud::get(uid)?.kind {
        super::cloud::Kind::Preset(map) if map.type_id == module.type_id => Some(map),
        _ => None,
    });
    if let Some(map) = map {
        module.file.custom_data.clone_from(&map.file.custom_data);
    }
    has(module)
}

/// `module`'s data, if it is a map.
fn data(module: &ModuleInstance) -> Option<&[u8]> {
    let data = module.file.custom_data.as_deref()?;
    let map = match module.type_id {
        PLUGIN_INSTRUMENT => data.starts_with(automap::MAGIC),
        PLUGIN_EFFECT => data.starts_with(autotune_map::MAGIC),
        _ => false,
    };
    map.then_some(data)
}

/// The knobs of `module`'s map, for its card; `None` without one. Read once for each map.
pub fn knobs(module: &ModuleInstance) -> Option<Rc<Vec<Knob>>> {
    type Key = (usize, usize, Vec<u8>);
    thread_local! {
        static READ: RefCell<HashMap<Key, Rc<Vec<Knob>>>> = RefCell::default();
    }
    let data = data(module)?;
    // The address may be another map's by now: its end tells them apart.
    let end = data[data.len().saturating_sub(64)..].to_vec();
    let key = (data.as_ptr() as usize, data.len(), end);
    READ.with_borrow_mut(|read| {
        if let Some(knobs) = read.get(&key) {
            return Some(knobs.clone());
        }
        let mut knobs: Vec<Knob> = match module.type_id {
            PLUGIN_INSTRUMENT => (automap::Map::read(data)?.knobs.into_iter())
                .map(|k| Knob {
                    param: 1 + k.param as usize,
                    texts: k.texts,
                })
                .collect(),
            _ => (corrector(module)?.links.into_iter())
                .map(|l| Knob {
                    param: 1 + l.knob,
                    texts: l.texts,
                })
                .collect(),
        };
        let mut seen = Vec::new();
        knobs.retain(|k| {
            !seen.contains(&k.param) && {
                seen.push(k.param);
                true
            }
        });
        if read.len() > 32 {
            read.clear();
        }
        let knobs = Rc::new(knobs);
        read.insert(key, knobs.clone());
        Some(knobs)
    })
}

/// How alike to the plugin `module`'s map was measured, if it has one.
fn likeness(module: &ModuleInstance) -> Option<f32> {
    let data = data(module)?;
    match module.type_id {
        PLUGIN_INSTRUMENT => automap::likeness(data),
        _ => corrector(module).map(|m| m.likeness),
    }
}

/// The plugins of `song` whose map the user has get it, so that the song plays with them anywhere, and those with a map
/// get a better one once the user has it. Whether any did.
pub fn link(song: &mut Song) -> bool {
    let plugin = |m: &ModuleInstance| matches!(m.type_id, PLUGIN_INSTRUMENT | PLUGIN_EFFECT);
    if !(song.channels.iter()).any(|c| c.rack.modules.iter().any(plugin)) {
        return false;
    }
    let maps = super::cloud::presets(has);
    let mut linked = false;
    let modules = (song.channels.iter_mut()).flat_map(|c| {
        let name = c.name.trim().to_owned();
        (c.rack.modules.iter_mut()).map(move |m| (name.clone(), m))
    });
    for (channel_name, module) in modules {
        if !plugin(module) {
            continue;
        }
        let old = has(module).then(|| likeness(module).unwrap_or(0.0));
        let (type_id, preset) = (module.type_id, module.file.preset_name.clone());
        let Some(plugin) = module.file.plugin.as_deref_mut() else {
            continue;
        };
        let same = |m: &&std::sync::Arc<ModuleInstance>| {
            let named =
                |p: &crate::song::plugin::PluginRef| p.name.eq_ignore_ascii_case(&plugin.name);
            m.type_id == type_id && m.file.plugin.as_deref().is_some_and(named)
        };
        // The preset called as its own or as its channel, as the mapping named the song's; else the general one.
        let named = |name: &str| {
            let mut of = maps.iter().filter(same);
            of.find(|m| m.file.preset_name.eq_ignore_ascii_case(name))
        };
        let found = (named(&preset).or_else(|| named(&channel_name)))
            .or_else(|| named(super::cloud::GENERAL))
            .or_else(|| maps.iter().find(same));
        let Some(map) = found else {
            continue;
        };
        if map.file.custom_data == module.file.custom_data {
            continue;
        }
        if old.is_some_and(|old| likeness(map).unwrap_or(0.0) <= old + 1e-4) {
            continue;
        }
        // An .flp says nothing of the knobs of a plugin that is not here: they start where they were mapped.
        if plugin.params.is_empty()
            && let Some(theirs) = &map.file.plugin
        {
            plugin.params.clone_from(&theirs.params);
            module.params.truncate(1);
            module.params.extend(map.params.iter().skip(1));
        }
        module.file.custom_data.clone_from(&map.file.custom_data);
        linked = true;
    }
    linked
}
