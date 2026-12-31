// Honeydew (vendored addition), GPL-3.0-or-later.

//! The presets a plugin tells its host of: a VST 2 plugin's programs, a VST 3 plugin's program lists, and what a CLAP
//! plugin's preset discovery finds.

/// How a plugin is put in one of its own presets ([`crate::Plugin::load_own`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum At {
    /// The program of one of its lists.
    Program { list: u32, program: u32 },
    /// Where a CLAP plugin's preset is: the kind of place, the place and the preset in it.
    Place { kind: u32, place: Option<String>, key: Option<String> },
}

/// A preset, under the plugin's own name for it, in the categories it is in, the outermost first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnPreset {
    pub category: Vec<String>,
    pub name: String,
    pub at: At,
}

/// A program list as presets. A list of blank or of all equal names says nothing of what is in it.
pub fn listed(list: u32, category: &[String], names: Vec<String>) -> Vec<OwnPreset> {
    let told = names.iter().any(|n| !n.trim().is_empty() && *n != names[0]);
    if !told {
        return Vec::new();
    }
    (names.into_iter().enumerate())
        .filter(|(_, name)| !name.trim().is_empty())
        .map(|(i, name)| OwnPreset {
            category: category.to_vec(),
            name: name.trim().to_owned(),
            at: At::Program { list, program: i as u32 },
        })
        .collect()
}
