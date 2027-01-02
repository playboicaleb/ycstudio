//! Third-party plugin modules (VST3, VST2, CLAP): which plugin a rack module hosts and its saved state. Pure data on
//! every platform, so a song keeps its plugins where none can be hosted (the web, Android, a machine without the
//! plugin) and saves them back unchanged. The hosting is `crate::plugins` (desktop only).
//!
//! A plugin module is a [`super::ModuleInstance`] of type [`PLUGIN_INSTRUMENT`] or [`PLUGIN_EFFECT`]: `params[0]` is
//! Enable, as on every module, and `params[1 + i]` is the plugin's parameter `i` (normalized), what automation targets.
//! The `.flm` writer keeps these modules out of the rack's `RMOd`s, in `HDPm` chunks (`flm::write`).

use std::sync::Arc;

/// The module type of an instrument plugin, Honeydew's own: the file keeps it in `HDPm`.
pub const PLUGIN_INSTRUMENT: u16 = 1000;
/// The module type of an effect plugin.
pub const PLUGIN_EFFECT: u16 = 1001;

/// Whether module type `type_id` hosts a plugin.
pub fn is_plugin(type_id: u16) -> bool {
    matches!(type_id, PLUGIN_INSTRUMENT | PLUGIN_EFFECT)
}

/// Whether module type `type_id` is Honeydew's own, outside the song format's module types: a plugin module, one of
/// Lemon Studio's effects (`honeydew_audio::lemon`), the Dynamic EQ, the Modulator, the De-esser or Denoise. The `.flm`
/// writer keeps these in `HDPm` chunks.
pub fn is_own(type_id: u16) -> bool {
    type_id >= PLUGIN_INSTRUMENT
}

/// `s` as a `&'static str`, for the registry types a plugin's names fill ([`crate::params::ParamSpec`]).
// ponytail: interned for good, bounded by the distinct plugin and parameter names a session meets.
pub(crate) fn intern(s: &str) -> &'static str {
    use std::collections::HashSet;
    use std::sync::Mutex;
    static NAMES: Mutex<Option<HashSet<&'static str>>> = Mutex::new(None);
    let mut names = NAMES.lock().unwrap_or_else(|e| e.into_inner());
    let names = names.get_or_insert_with(HashSet::new);
    if let Some(&name) = names.get(s) {
        return name;
    }
    let name: &'static str = Box::leak(s.into());
    names.insert(name);
    name
}

/// The plugin a module hosts and its state, as the project keeps them.
#[derive(Clone, Debug, Default)]
pub struct PluginRef {
    /// "clap", "vst3" or "vst2".
    pub format: String,
    /// The format's id: the CLAP plugin id, the VST3 class id (32 hex digits), the VST2 unique id (8 hex digits).
    pub id: String,
    pub name: String,
    pub vendor: String,
    /// The file it was loaded from, as a hint: a plugin is found by format and id, then by name.
    pub path: String,
    /// The plugin's own state (CLAP state stream, VST3 component and controller states, VST2 chunk), as the module was
    /// added or read; a save writes the running plugin's (`plugins::store_states`). Not an edit: the plugin keeps its
    /// state itself, so two refs that differ only here compare equal (no undo step, no unsaved change, no shared
    /// change). Shared, so that song copies (undo steps) do not copy it.
    pub state: Arc<[u8]>,
    /// The parameters as the plugin last listed them: module param `1 + i` is `params[i]`.
    pub params: Vec<PluginParam>,
}

/// One plugin parameter: its stable id, its name and its default (normalized).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct PluginParam {
    pub id: u32,
    pub name: String,
    pub default: f32,
}

impl PartialEq for PluginRef {
    /// All but the state ([`Self::state`]).
    fn eq(&self, other: &Self) -> bool {
        let Self {
            format,
            id,
            name,
            vendor,
            path,
            state: _,
            params,
        } = self;
        (format, id, name, vendor, path, params)
            == (
                &other.format,
                &other.id,
                &other.name,
                &other.vendor,
                &other.path,
                &other.params,
            )
    }
}

/// The preset in a state that has it as its file is called, "05 Soft Pads/13 Soft Sine Pad" with an end of text after it.
fn numbered(state: &[u8]) -> Option<String> {
    let plain = |text: &[u8]| text.iter().all(|b| (32..127).contains(b) && *b != b'/');
    let number = |text: &[u8]| matches!(text, [a, b, b' ', _, ..] if a.is_ascii_digit() && b.is_ascii_digit());
    let slashes = (0..state.len()).filter(|i| state[*i] == b'/');
    slashes.into_iter().find_map(|at| {
        let after = &state[at + 1..];
        let name = &after[..after.iter().take(64).position(|b| *b == 0)?];
        let folder = (4..48).find_map(|n| {
            let folder = state.get(at.checked_sub(n)?..at)?;
            (number(folder) && plain(folder)).then_some(folder)
        });
        (folder.is_some() && number(name) && plain(name))
            .then(|| String::from_utf8_lossy(name).trim().to_owned())
    })
}

impl PluginRef {
    /// `format:id`, the identity plugin lists use.
    pub fn same_identity(&self, other: &Self) -> bool {
        if self.id.is_empty() || other.id.is_empty() {
            return self.id.is_empty()
                && other.id.is_empty()
                && self.format == other.format
                && self.vendor == other.vendor
                && self.name.eq_ignore_ascii_case(&other.name);
        }
        self.format == other.format && self.id == other.id
    }

    /// Which plugin it is, for the account: its format and id, as a preset file says them.
    pub fn identity(&self) -> Option<String> {
        let known = !self.id.is_empty() && !self.format.is_empty();
        known.then(|| format!("{} {}", self.format, self.id))
    }

    pub fn uid(&self) -> String {
        format!("{}:{}", self.format, self.id)
    }

    /// The name of its preset, for a plugin whose state is known to say it.
    pub fn preset(&self) -> Option<String> {
        const PURITY: &str = "4C584352";
        // AIR's Hybrid, VST3 and VST2.
        const HYBRID: [&str; 2] = ["97FF2B90447FA3BCC58A588BC331712B", "64726248"];
        if HYBRID.iter().any(|id| self.id.eq_ignore_ascii_case(id)) {
            return numbered(&self.state);
        }
        if !self.id.eq_ignore_ascii_case(PURITY) {
            return None;
        }
        let field = self.state.get(26..50)?;
        let name = field.split(|b| *b == 0).next()?;
        let said = name.iter().all(|b| (32..127).contains(b));
        let name = String::from_utf8_lossy(name).trim().to_owned();
        (said && !name.is_empty()).then_some(name)
    }

    /// The format's display name.
    pub fn format_label(&self) -> &'static str {
        match self.format.as_str() {
            "clap" => "CLAP",
            "vst3" => "VST3",
            "vst2" => "VST2",
            _ => "Plugin",
        }
    }
}
