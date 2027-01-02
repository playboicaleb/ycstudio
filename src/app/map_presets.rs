//! The presets of a mapped plugin ([`crate::plugins::maps`]), which its card lists as the plugin itself would: one is
//! loaded, heard, saved or deleted, on this device and in the user's account. [`cloud::GENERAL`] stays as it was mapped.

use honeydew_audio::mapped::MAPPED;

use super::HoneydewApp;
use super::capture::Alike;
#[cfg(desktop)]
use super::capture::Captured;
use crate::plugins::cloud::{self, Kind};
use crate::plugins::maps;
use crate::project_files::CLOUD_PLUGINS;
use crate::song::ModuleInstance;
use crate::song::plugin::PLUGIN_INSTRUMENT;
use crate::ui::main_menu::library::FORBIDDEN;
use crate::ui::rack::PresetAsk;
use crate::ui::views::SongEdit;

/// The key a preset is heard by, how hard, and for how long, in seconds.
const HEARD: (u8, f32, f64) = (60, 0.8, 1.2);

/// `name` as a file's or a folder's.
pub(super) fn file_name(name: &str) -> String {
    let name = name.replace(|c: char| FORBIDDEN.contains(c) || c.is_control(), "_");
    match name.trim_start_matches('.').trim() {
        "" => "Plugin".into(),
        name => name.to_owned(),
    }
}

impl HoneydewApp {
    /// What a card asked of its plugin's presets, and one the preset dialog named.
    pub(super) fn map_presets(&mut self, tick: u64) {
        if !self.presets_listed {
            self.presets_listed = true;
            self.files.list_mapped();
        }
        if let Some((until, channel, module)) = self.preview_preset
            && (self.now >= until || self.files.preset_asked.is_some())
        {
            self.preview_preset = None;
            if let Some(ch) = self.song.channels.iter_mut().find(|c| c.id == channel)
                && let Some(saved) = ch.rack.get_mut(module)
            {
                crate::plugins::load_preset_state(channel, saved);
                self.rebuild_as(tick, super::Handover::Edit);
            }
        }
        if let Some((channel, module, ask)) = self.files.preset_asked.take() {
            match ask {
                PresetAsk::Load(uid) => drop(self.load_mapped(channel, module, uid, tick)),
                PresetAsk::Hear(uid) => {
                    if let Some(index) = self.song.channels.iter().position(|c| c.id == channel)
                        && let Some(original) = self.song.channels[index].rack.get_mut(module)
                        && let Some(cloud::Plugin {
                            kind: Kind::Preset(preset),
                            ..
                        }) = cloud::get(uid)
                        && original.type_id == preset.type_id
                    {
                        crate::plugins::store_copy_states(channel, std::slice::from_mut(original));
                        let saved = original.clone();
                        original.load_preset((*preset).clone());
                        crate::plugins::load_preset_state(channel, original);
                        self.rebuild_as(tick, super::Handover::Edit);
                        if let Some(current) = self.song.channels[index].rack.get_mut(module) {
                            *current = saved;
                        }
                        let (key, velocity, time) = HEARD;
                        self.preview_preset = Some((self.now + time, channel, module));
                        self.key_on(index, key, velocity);
                        self.gated.push((self.now + time, index, key));
                    }
                }
                PresetAsk::Delete(uid) => self.delete_mapped(uid),
            }
        }
        if let Some((channel, mut module, name)) = self.files.mapped_named.take() {
            crate::plugins::maps::complete(&mut module);
            let plugin = cloud::plugin_of(&module);
            module.file.preset_name.clone_from(&name);
            let sent = plugin.and_then(|plugin| self.keep_preset(&plugin, &name, None, &module));
            if sent.is_none() {
                self.files.message = Some(vec!["No se pudo guardar el preset".into()]);
                return;
            }
            let kept = (self.song.channels.iter_mut())
                .find(|c| c.id == channel)
                .and_then(|c| c.rack.get_mut(module.instance_id));
            if let Some(kept) = kept {
                kept.file.preset_name.clone_from(&name);
                self.files.song_changed();
            }
            self.files.flash(format!("Preset «{name}» guardado"));
        }
    }

    /// Loads the preset `uid` into a card's module; its channel's index.
    fn load_mapped(&mut self, channel: i32, module: i32, uid: &str, tick: u64) -> Option<usize> {
        let Kind::Preset(preset) = cloud::get(uid)?.kind else {
            return None;
        };
        let index = (self.song.channels.iter()).position(|c| c.id == channel)?;
        let module = self.song.channels[index].rack.get_mut(module)?;
        module.load_preset((*preset).clone());
        crate::plugins::load_preset_state(channel, module);
        self.song_edited(SongEdit::Final, tick);
        Some(index)
    }

    /// Deletes the preset `uid`, but for [`cloud::GENERAL`].
    fn delete_mapped(&mut self, uid: &str) {
        if cloud::get(uid).is_none_or(|p| p.general()) {
            return;
        }
        cloud::remove(uid);
        let path = uid.strip_prefix("cloud:").unwrap_or(uid);
        self.files.drop_mapped(path);
        // `<plugin>/<preset>/<file>`.
        let relative = path.strip_prefix(CLOUD_PLUGINS).unwrap_or(path);
        let mut parts = relative.split('/');
        if let (Some(plugin), Some(name)) = (parts.next(), parts.next()) {
            #[cfg(desktop)]
            self.cloud.delete_captured(plugin, name);
            #[cfg(target_arch = "wasm32")]
            crate::project_files::cloud_drop_plugin(plugin, name);
            #[cfg(not(any(desktop, target_arch = "wasm32")))]
            let _ = plugin;
            self.files.flash(format!("Preset «{name}» borrado"));
        }
    }

    /// Keeps `module` as the preset `name` of `plugin`, lists it, and sends it to the account; whether it goes up.
    /// `None` when it could not be written.
    pub(super) fn keep_preset(
        &mut self,
        plugin: &str,
        name: &str,
        alike: Option<Alike>,
        module: &ModuleInstance,
    ) -> Option<bool> {
        let [folder, name] = [plugin, name].map(file_name);
        let file = format!("{name}.flmpst");
        // The map is in the general one's file, once.
        let general = |(uid, name): &(&str, String)| {
            name == cloud::GENERAL && cloud::get(uid).is_some_and(|p| p.whole())
        };
        let mut module = std::borrow::Cow::Borrowed(module);
        if name != cloud::GENERAL
            && maps::has(&module)
            && cloud::for_module(&module).first().is_some_and(general)
        {
            module.to_mut().file.custom_data = Some(maps::SHARED.to_vec());
        }
        let bytes = crate::flm::write_preset(&module).ok()?;
        let dir = self.files.captured_presets()?.join(&folder).join(&name);
        (self.files.write_user_file(&dir.join(&file), bytes.clone())).ok()?;
        let title = cloud::title(&folder, &name);
        cloud::register(
            &format!("{CLOUD_PLUGINS}{folder}/{name}/{file}"),
            &title,
            matches!(module.type_id, PLUGIN_INSTRUMENT | MAPPED),
            Kind::Preset(std::sync::Arc::new(module.into_owned())),
        );
        if option_env!("YC_PREVIEW").is_some() {
            return Some(false);
        }
        #[cfg(desktop)]
        return Some(self.cloud.upload_captured(Captured {
            name,
            source: folder,
            alike,
            files: vec![(file, bytes)],
            request: None,
            category: None,
            // Its file says it.
            identity: None,
            itself: false,
            key: None,
        }));
        #[cfg(target_arch = "wasm32")]
        return Some(crate::project_files::cloud_keep_plugin(
            &folder, &name, alike, &file, &bytes,
        ));
        #[cfg(not(any(desktop, target_arch = "wasm32")))]
        {
            let _ = alike;
            Some(false)
        }
    }
}
