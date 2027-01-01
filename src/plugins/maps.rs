//! The maps plugin modules carry in their data ([`super::mapping`] makes them): what plays, and what the card shows, where
//! the plugin itself does not run.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use honeydew_audio::{automap, autotune_map, echomap, eqmap, levelmap};

use crate::song::plugin::{PLUGIN_EFFECT, PLUGIN_INSTRUMENT};
use crate::song::{ModuleInstance, Song};

/// A mapped knob on the card.
#[derive(Clone, Debug, PartialEq)]
pub struct Knob {
    /// The module's param.
    pub param: usize,
    /// What the plugin shows along its turn, evenly spread.
    pub texts: Vec<String>,
    /// The params that have to be moved for this one to do anything, and where: an equalizer's band is off until used.
    pub wakes: Vec<(usize, f32)>,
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

/// The equalizer's map `module` carries.
pub fn equalizer(module: &ModuleInstance) -> Option<eqmap::Map> {
    eqmap::Map::read(module.file.custom_data.as_deref()?)
}

/// The map of the compressor, gate or de-esser `module` carries.
pub fn leveler(module: &ModuleInstance) -> Option<levelmap::Map> {
    levelmap::Map::read(module.file.custom_data.as_deref()?)
}

/// The map of the reverb, delay or saturator `module` carries.
pub fn echoer(module: &ModuleInstance) -> Option<echomap::Map> {
    echomap::Map::read(module.file.custom_data.as_deref()?)
}

/// Whether `module` is an instrument plugin with its map.
pub fn instrument(module: &ModuleInstance) -> bool {
    module.type_id == PLUGIN_INSTRUMENT && data(module).is_some()
}

/// Whether `module` is a plugin with its map.
pub fn has(module: &ModuleInstance) -> bool {
    data(module).is_some()
}

/// The data of a plugin whose map is told once: a preset's, whose map is its plugin's general one, or a song's module's,
/// after the first with that map. A map is megabytes.
pub const SHARED: &[u8] = b"YCSHARE\0";

/// Whether `module` says its map is elsewhere ([`SHARED`]).
pub fn shares(module: &ModuleInstance) -> bool {
    module.file.custom_data.as_deref() == Some(SHARED)
}

/// The name of the plugin of `module`, and what kind it is.
fn plugin_of(module: &ModuleInstance) -> Option<(u16, String)> {
    let plugin = module.file.plugin.as_deref()?;
    Some((
        module.type_id,
        if plugin.id.is_empty() {
            plugin.name.to_lowercase()
        } else {
            plugin.uid()
        },
    ))
}

/// `song` with each map in it once, for its file; `None` where that is how it is.
pub fn share(song: &Song) -> Option<Song> {
    let modules = || song.channels.iter().flat_map(|c| &c.rack.modules);
    let mut told: Vec<&ModuleInstance> = Vec::new();
    let mut again = Vec::new();
    for (i, module) in modules().enumerate().filter(|(_, m)| has(m)) {
        match told.iter().find(|t| plugin_of(t) == plugin_of(module)) {
            None => told.push(module),
            Some(first) if first.file.custom_data == module.file.custom_data => again.push(i),
            Some(_) => {}
        }
    }
    if again.is_empty() {
        return None;
    }
    let mut song = song.clone();
    let modules = song.channels.iter_mut().flat_map(|c| &mut c.rack.modules);
    for (_, module) in modules.enumerate().filter(|(i, _)| again.contains(i)) {
        module.file.custom_data = Some(SHARED.to_vec());
    }
    Some(song)
}

/// Undoes [`share`]. One whose map is not in the song is left without, as a plugin that was never mapped.
pub fn unshare(song: &mut Song) {
    let modules = || song.channels.iter().flat_map(|c| &c.rack.modules);
    if !modules().any(shares) {
        return;
    }
    let mut maps = Vec::new();
    for module in modules().filter(|m| has(m)) {
        let plugin = plugin_of(module);
        if maps.iter().all(|m: &(_, Vec<u8>)| m.0 != plugin) {
            maps.extend(module.file.custom_data.clone().map(|data| (plugin, data)));
        }
    }
    let modules = song.channels.iter_mut().flat_map(|c| &mut c.rack.modules);
    for module in modules.filter(|m| shares(m)) {
        let plugin = plugin_of(module);
        let map = maps.iter().find(|m| m.0 == plugin);
        module.file.custom_data = map.map(|m| m.1.clone());
    }
}

/// Gives `module`, a plugin whose map the user has, that map. Whether it has one now.
pub fn complete(module: &mut ModuleInstance) -> bool {
    if has(module) {
        return true;
    }
    let of = super::cloud::for_module(module);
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
        PLUGIN_EFFECT => [
            autotune_map::MAGIC,
            echomap::MAGIC,
            eqmap::MAGIC,
            levelmap::MAGIC,
        ]
        .iter()
        .any(|m| data.starts_with(m)),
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
                    wakes: Vec::new(),
                })
                .collect(),
            _ if data.starts_with(eqmap::MAGIC) => {
                let map = eqmap::Map::head(data)?.0;
                (map.knobs.iter())
                    .map(|k| Knob {
                        param: 1 + k.param,
                        texts: k.texts.clone(),
                        wakes: (map.asleep(k.param).into_iter())
                            .map(|(param, value)| (1 + param, value))
                            .collect(),
                    })
                    .collect()
            }
            _ if data.starts_with(levelmap::MAGIC) => (leveler(module)?.links.into_iter())
                .map(|l| Knob {
                    param: 1 + l.knob,
                    texts: l.texts,
                    wakes: Vec::new(),
                })
                .collect(),
            _ if data.starts_with(echomap::MAGIC) => (echomap::Map::head(data)?.0.turning())
                .map(|l| Knob {
                    param: 1 + l.knob,
                    texts: l.texts.clone(),
                    wakes: Vec::new(),
                })
                .collect(),
            _ => (corrector(module)?.links.into_iter())
                .map(|l| Knob {
                    param: 1 + l.knob,
                    texts: l.texts,
                    wakes: Vec::new(),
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
pub(crate) fn likeness(module: &ModuleInstance) -> Option<f32> {
    let data = data(module)?;
    match module.type_id {
        PLUGIN_INSTRUMENT => automap::likeness(data),
        _ if data.starts_with(eqmap::MAGIC) => eqmap::Map::head(data).map(|(m, _)| m.likeness),
        _ if data.starts_with(levelmap::MAGIC) => leveler(module).map(|m| m.likeness),
        _ if data.starts_with(echomap::MAGIC) => echomap::Map::head(data).map(|m| m.0.likeness),
        // An older one's says little (a copy that did nothing could have 1), so that any new map is better.
        _ => corrector(module).map(|m| if m.strict { m.likeness } else { 0.0 }),
    }
}

/// The plugins of `song` whose map the user has get it, so that the song plays with them anywhere, and those with a map
/// get a better one once the user has it. Whether any did.
pub fn link(song: &mut Song) -> bool {
    let plugin = |m: &ModuleInstance| matches!(m.type_id, PLUGIN_INSTRUMENT | PLUGIN_EFFECT);
    if !(song.channels.iter()).any(|c| c.rack.modules.iter().any(plugin)) {
        return false;
    }
    let maps = super::cloud::presets(|m| has(m) || shares(m));
    let mut linked = false;
    let modules = (song.channels.iter_mut()).flat_map(|c| {
        let name = c.name.trim().to_owned();
        (c.rack.modules.iter_mut()).map(move |m| (name.clone(), m))
    });
    for (channel_name, module) in modules {
        if !plugin(module) {
            continue;
        }
        let size_now = module.file.custom_data.as_ref().map_or(0, Vec::len);
        let old = has(module).then(|| likeness(module).unwrap_or(0.0));
        // An instrument's recording is of the very preset it is in; its map plays them all alike where no knob tells them
        // apart (Purity).
        if module.type_id == PLUGIN_INSTRUMENT && old.is_none() && size_now > 0 && !shares(module) {
            continue;
        }
        let (type_id, preset) = (module.type_id, module.file.preset_name.clone());
        let Some(plugin) = module.file.plugin.as_deref_mut() else {
            continue;
        };
        let same = |m: &&std::sync::Arc<ModuleInstance>| {
            let named = |p: &crate::song::plugin::PluginRef| p.same_identity(plugin);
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
        // Its map is the general one's, where it only says so.
        let whole = match shares(map) {
            true => maps.iter().filter(same).find(|m| has(m)),
            false => Some(map),
        };
        let Some(whole) = whole else {
            continue;
        };
        if whole.file.custom_data == module.file.custom_data {
            continue;
        }
        // One that learned more is better too, though it may be as alike where it was checked.
        let size = |m: &ModuleInstance| m.file.custom_data.as_ref().map_or(0, Vec::len);
        let better = |old: f32| {
            let new = likeness(whole).unwrap_or(0.0);
            new > old + 1e-4 || new > old - 0.05 && size(whole) > size_now
        };
        if old.is_some_and(|old| !better(old)) {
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
        module.file.custom_data.clone_from(&whole.file.custom_data);
        linked = true;
    }
    linked
}
