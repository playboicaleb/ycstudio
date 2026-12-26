//! A channel's instruments: one constructor per module type id. Each instrument lane appends its arm to
//! [`instrument`].

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use super::samples::{sampler_zones, shape_key};
use crate::flm::sf2d::Sf2d;
use crate::panels::cstm::settings_from_cstm;
use crate::params::{Role, module_spec};
use crate::sample_cache::SampleCache;
use crate::song::plugin::PLUGIN_INSTRUMENT;
use crate::song::{Channel, ModuleInstance, TimeSig};
use honeydew_audio::ProcessContext;
use honeydew_audio::automap;
use honeydew_audio::dw_sampler::{DwSampler, DwZone};
use honeydew_audio::dwp::Cstm;
use honeydew_audio::gmsynth::{self, GmSynth};
use honeydew_audio::instrument::{Instrument, InstrumentModule};
use honeydew_audio::mapped::{Loaded, MAGIC, MAPPED, Mapped};
use honeydew_audio::minisynth::MiniSynth;
use honeydew_audio::soundfont::SoundFontPlayer;
use honeydew_audio::stream::Rings;
use honeydew_audio::supersaw::SuperSaw;
use honeydew_audio::three_osc::ThreeOsc;
use honeydew_audio::transistor_bass::TransistorBass;

/// The instrument for `module`'s type on `channel` at `sample_rate`, playing samples from `samples`; `None` for a type
/// without one yet. `origin` hears what it is built from besides its params ([`InstrumentModule::origin`]): the data a
/// type builds from (the DW Sampler's and SoundFont Player's `CSTM`, the Slicer's `CSTM` and first key) and each
/// sample it plays, by its identity, so a sample read again under the same path (an audio editor's rewrite) is a new
/// build. Its other settings arrive live ([`super::settings::rebuilds`]).
fn instrument(
    channel: &Channel,
    module: &ModuleInstance,
    sample_rate: f32,
    samples: &SampleCache,
    time_sig: TimeSig,
    origin: &mut DefaultHasher,
) -> Option<Box<dyn Instrument>> {
    let subdivision = time_sig.subdivision;
    match module.type_id {
        0 => Some(Box::new(MiniSynth::new(sample_rate).ok()?)),
        1 => Some(Box::new(dw_sampler(module, sample_rate, samples, origin))),
        2 => Some(Box::new(gm_synth(module, sample_rate))),
        19 => Some(Box::new(TransistorBass::new(sample_rate))),
        // The Custom shape: its `CSTM` `PATH`'s table, built once by the sample cache; without it (or a file that is
        // missing) the table is all zeros.
        39 => {
            let wave = shape_key(module).and_then(|key| samples.shape(&key));
            wave.as_ref().map(Arc::as_ptr).hash(origin);
            Some(Box::new(ThreeOsc::with_custom_wave(
                sample_rate,
                subdivision,
                wave,
            )))
        }
        23 => Some(Box::new(SuperSaw::new(sample_rate))),
        33 => Some(Box::new(super::slicer::instrument(
            channel,
            module,
            sample_rate,
            samples,
            origin,
        )?)),
        52 => Some(Box::new(soundfont_player(
            module,
            sample_rate,
            samples,
            origin,
        ))),
        MAPPED => {
            module.file.custom_data.hash(origin);
            let data = module.file.custom_data.as_deref();
            Some(Box::new(Mapped::new(sample_rate, data.and_then(knobs))))
        }
        // A hosted plugin (desktop only); its instance outlives engines, so the build is by which plugin it is.
        PLUGIN_INSTRUMENT => {
            module.file.plugin.as_ref().map(|p| p.uid()).hash(origin);
            let bar = time_sig.bar_beats();
            crate::plugins::instrument(channel, module, sample_rate, bar, super::BLOCK_FRAMES)
                .or_else(|| recorded(module, sample_rate, samples, origin))
        }
        _ => None,
    }
}

/// The DW Sampler with its `CSTM`'s zones ([`sampler_zones`]).
fn dw_sampler(
    module: &ModuleInstance,
    sample_rate: f32,
    samples: &SampleCache,
    origin: &mut DefaultHasher,
) -> DwSampler {
    let cstm = Cstm::read(module.file.custom_data.as_deref().unwrap_or_default());
    let zones: Vec<DwZone> = (sampler_zones(&cstm, samples).into_iter())
        .map(|(zone, sample)| DwZone { zone, sample })
        .collect();
    module.file.custom_data.hash(origin);
    for zone in &zones {
        zone.sample.ptr().hash(origin);
    }
    let sampler = DwSampler::new(sample_rate, zones, cstm.midi);
    stream(sampler.rings(), samples);
    sampler
}

/// The engine's streamer fills `rings` (an instrument's streamed samples), unless the engine renders offline: there
/// each voice reads its file as it needs it, so that a render never misses a frame.
fn stream(rings: Option<&Arc<Rings>>, samples: &SampleCache) {
    if let Some(rings) = rings.filter(|_| !crate::plugins::is_rendering()) {
        samples.streamer().register(rings);
    }
}

/// A GMSynth with `module`'s `CSTM` settings (shapes, PB RANGE, MW); a missing or short blob keeps the defaults. The
/// shapes are built here, on the app thread, before the synth takes them.
fn gm_synth(module: &ModuleInstance, sample_rate: f32) -> GmSynth {
    let mut synth = GmSynth::new(sample_rate);
    let blob = module.file.custom_data.as_deref();
    for (key, value) in blob
        .and_then(|blob| settings_from_cstm(2, blob))
        .into_iter()
        .flatten()
    {
        gmsynth::prepare_setting(key, value);
        synth.set_setting(key, value);
    }
    synth
}

/// A SoundFont Player playing the patch its `SF2D` names from the SoundFont `samples` loaded; silent without one.
fn soundfont_player(
    module: &ModuleInstance,
    sample_rate: f32,
    samples: &SampleCache,
    origin: &mut DefaultHasher,
) -> SoundFontPlayer {
    let sf2d = module.file.custom_data.as_deref().and_then(Sf2d::read);
    let bank = sf2d.and_then(|sf2d| Some((samples.soundfont(&sf2d.path)?, sf2d.patch)));
    module.file.custom_data.hash(origin);
    bank.as_ref()
        .map(|(font, _)| Arc::as_ptr(font))
        .hash(origin);
    let player = SoundFontPlayer::new(sample_rate, bank);
    stream(player.rings(), samples);
    player
}

/// The Knobs' sound in `data`, read once for as long as an engine plays it: every edit of the song builds a new engine,
/// and adding up its waves' tables each time held the page long enough for the web's audio to break up.
fn knobs(data: &[u8]) -> Option<Arc<Loaded>> {
    static READ: Mutex<Vec<(u64, Arc<Loaded>)>> = Mutex::new(Vec::new());
    let json = data.strip_prefix(MAGIC)?;
    let mut hasher = DefaultHasher::new();
    json.hash(&mut hasher);
    let key = hasher.finish();
    let mut read = READ.lock().unwrap_or_else(PoisonError::into_inner);
    // Let go of the ones no engine plays any more.
    read.retain(|(k, sound)| *k == key || Arc::strong_count(sound) > 1);
    if let Some((_, sound)) = read.iter().find(|(k, _)| *k == key) {
        return Some(sound.clone());
    }
    let sound = Arc::new(Loaded::new(serde_json::from_slice(json).ok()?));
    read.push((key, sound.clone()));
    Some(sound)
}

/// The plugin map in `data`, read once for as long as an engine plays it: its recordings take a while to decode.
fn read_map(data: &[u8]) -> Option<automap::Map> {
    static READ: Mutex<Vec<(u64, automap::Map)>> = Mutex::new(Vec::new());
    let mut hasher = DefaultHasher::new();
    data.hash(&mut hasher);
    let key = hasher.finish();
    let mut read = READ.lock().unwrap_or_else(PoisonError::into_inner);
    // Let go of the ones no engine plays any more.
    let played =
        |map: &automap::Map| (map.sources.first()).is_some_and(|s| Arc::strong_count(&s.sound) > 1);
    read.retain(|(k, map)| *k == key || played(map));
    if let Some((_, map)) = read.iter().find(|(k, _)| *k == key) {
        return Some(map.clone());
    }
    let map = automap::Map::read(data)?;
    read.push((key, map.clone()));
    Some(map)
}

/// The copy recorded from a plugin that is not running here, which its module carries as a SoundFont Player's `SF2D`.
fn recorded(
    module: &ModuleInstance,
    sample_rate: f32,
    samples: &SampleCache,
    origin: &mut DefaultHasher,
) -> Option<Box<dyn Instrument>> {
    let data = module.file.custom_data.as_deref()?;
    if data.starts_with(automap::MAGIC) {
        data.hash(origin);
        return Some(Box::new(automap::Mapped::new(sample_rate, read_map(data)?)));
    }
    if let Some(preset) = data.strip_prefix(KNOBS) {
        data.hash(origin);
        let preset = crate::flm::read_preset(preset, None).ok()?;
        let sound = knobs(preset.file.custom_data.as_deref()?);
        let mut knobs = Mapped::new(sample_rate, sound);
        for (i, &value) in preset.params.iter().enumerate() {
            knobs.set_parameter(i, value);
        }
        return Some(Box::new(Recorded(knobs)));
    }
    let player = soundfont_player(module, sample_rate, samples, origin);
    Some(Box::new(Recorded(player)))
}

/// In a plugin module, before the Knobs preset (`.flmpst`) that plays where the plugin does not run.
pub(crate) const KNOBS: &[u8] = b"YCKNOB1\0";

/// A copy at its own settings: the module's params are the plugin's knobs, which the recording has in it.
struct Recorded<T>(T);

impl<T: Instrument> Instrument for Recorded<T> {
    fn set_parameter(&mut self, _: usize, _: f32) {}

    fn note_on(&mut self, key: u8, velocity: f32, pan: f32) {
        self.0.note_on(key, velocity, pan);
    }

    fn note_off(&mut self, key: u8) {
        self.0.note_off(key);
    }

    fn all_notes_off(&mut self) {
        self.0.all_notes_off();
    }

    fn reset(&mut self) {
        self.0.reset();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], context: ProcessContext) {
        self.0.process(left, right, context);
    }

    fn set_tempo_bpm(&mut self, bpm: f32) {
        self.0.set_tempo_bpm(bpm);
    }

    fn set_controller(&mut self, index: usize, value: f32) {
        self.0.set_controller(index, value);
    }

    fn takes_pedal(&self) -> bool {
        self.0.takes_pedal()
    }

    fn set_slide(&mut self, pitch: f32, pan: f32, velocity: f32) {
        self.0.set_slide(pitch, pan, velocity);
    }
}

/// `channel`'s instruments in rack order, by instance id, with scratch room for `max_block` frames. `time_sig` is
/// the song's TDIV (byte 0 is 3x Osc's D; a plugin's transport counts bars of byte 1). Their params
/// arrive with the engine's initial state. An instrument type without a constructor is left out (silent) and logged
/// once per process.
pub(super) fn build(
    channel: &Channel,
    sample_rate: f32,
    tempo_bpm: f32,
    max_block: usize,
    samples: &SampleCache,
    time_sig: TimeSig,
) -> Vec<(i32, InstrumentModule)> {
    let is_instrument = |module: &&ModuleInstance| {
        module_spec(module.type_id).is_some_and(|spec| spec.role == Role::Instrument)
    };
    (channel.rack.modules.iter().filter(is_instrument))
        .filter_map(|module| {
            let mut origin = DefaultHasher::new();
            module.type_id.hash(&mut origin);
            let built = instrument(channel, module, sample_rate, samples, time_sig, &mut origin);
            let Some(mut instrument) = built else {
                // A plugin that is not running is reported by the host.
                if !crate::song::plugin::is_plugin(module.type_id) {
                    log_silent(module.type_id);
                }
                return None;
            };
            instrument.set_tempo_bpm(tempo_bpm);
            let mut wrapped = InstrumentModule::new(instrument, max_block);
            wrapped.origin = origin.finish();
            // `ADD1`: the reader keeps low ≤ high and low ≥ 0; a negative high hears nothing.
            let (low, high) = (module.file.key_low, module.file.key_high);
            wrapped.keys = (low.max(0) as u8, high.max(0) as u8);
            Some((module.instance_id, wrapped))
        })
        .collect()
}

/// Logs a silent instrument type the first time this process meets it. Instrument type ids are below 64.
fn log_silent(type_id: u16) {
    static LOGGED: AtomicU64 = AtomicU64::new(0);
    let bit = 1 << (type_id % 64);
    if LOGGED.fetch_or(bit, Ordering::Relaxed) & bit == 0 {
        eprintln!("audio: instrument type {type_id} has no engine yet and stays silent");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flm::chunk::ContentPath;
    use crate::panels::cstm::GMSYNTH;
    use crate::sample_cache::SampleKey;

    #[test]
    fn gmsynth_takes_the_panels_cstm_keys() {
        let keys: Vec<u32> = GMSYNTH.iter().map(|field| field.n).collect();
        assert_eq!(
            keys,
            [
                gmsynth::WAVE_A,
                gmsynth::WAVE_B,
                gmsynth::PB_RANGE,
                gmsynth::MW_AMOUNT,
                gmsynth::MW_DEST
            ]
        );
    }

    #[test]
    fn a_new_gmsynth_seeds_its_fx_kinds_exactly_on_their_steps() {
        // FX 1 FLANGER, FX 2 DELAY, FX 3 LPF: exactly 1/9, 5/9 and 3/9, so the DSP's plain trunc(9v), and any reader of
        // A saved song, land on them.
        let module = ModuleInstance::new(2, 1);
        for (index, k) in [(46, 1), (53, 5), (60, 3)] {
            let v = module.params[index];
            assert_eq!(v, k as f32 / 9.0, "param {index}");
            assert_eq!((9.0 * v) as usize, k, "param {index}");
        }
    }

    /// A mapped plugin of one oscillator: every wave a plain sine.
    fn mapped() -> ModuleInstance {
        let sine = r#"[[[0,1]],[[0,1]]]"#;
        let filter = r#"{"on":false,"response":"Low","stages":1,"q":0.7,"spread":0,"envelope":0}"#;
        let json = format!(
            r#"{{"waves":[{sine},{sine},{sine},{sine}],"oscs":[{{"wave":3,"octave":0,"detune":0,"sync":0,
            "level":1,"amplitude":0.2,"pan":0,"attack":null}}],"unison_spread":0,"filters":[{filter},{filter}],
            "routing":"Serial","envelope_2":0,"delay_ratio":1,"repeat_right":0,"tone_2":0,"cross":[0,0],
            "delay_peak":[0,0],"delay_band":false,"delay_parallel":false,"delay_drive":0,"steps":[],
            "motion":[0,0]}}"#
        );
        let mut module = ModuleInstance::new(MAPPED, 1);
        module.file.custom_data = Some([MAGIC, json.as_bytes()].concat());
        module
    }

    /// An edit builds a new engine: the sound the old one plays is not read again, and other data is another sound.
    #[test]
    fn a_mapped_plugins_sound_is_read_once_while_it_plays() {
        let mut data = mapped().file.custom_data.unwrap();
        // This test's own sound: the others run beside it.
        data.push(b' ');
        let playing = knobs(&data).unwrap();
        assert!(Arc::ptr_eq(&playing, &knobs(&data).unwrap()));
        data.push(b' ');
        assert!(!Arc::ptr_eq(&playing, &knobs(&data).unwrap()));
        assert!(knobs(b"KNOB{}").is_none());
    }

    #[test]
    fn a_mapped_plugin_plays_its_sound_with_its_knobs() {
        let build = |module: &ModuleInstance| {
            let song = crate::song::Song::default();
            let samples = SampleCache::default();
            let origin = &mut DefaultHasher::new();
            let (channel, sig) = (&song.channels[0], Default::default());
            instrument(channel, module, 48_000.0, &samples, sig, origin).unwrap()
        };
        let peak = |module: &ModuleInstance, params: &[(usize, f32)]| {
            let mut synth = build(module);
            for &(i, v) in params {
                synth.set_parameter(i, v);
            }
            synth.note_on(81, 100.0 / 127.0, 0.5);
            let (mut l, mut r) = (vec![0.0; 9600], vec![0.0; 9600]);
            let context = ProcessContext {
                sample_rate: 48_000.0,
                tempo_bpm: 120.0,
                start_beat: 0.0,
                playing: false,
            };
            synth.process(&mut l, &mut r, context);
            l[4800..].iter().fold(0.0f32, |a, v| a.max(v.abs()))
        };
        use honeydew_audio::mapped::{FREQ_1, LEVEL_1};
        let module = mapped();
        let open = peak(&module, &[]);
        assert!((0.1..0.4).contains(&open), "{open}");
        assert!(peak(&module, &[(FREQ_1, 0.2)]) < open * 0.3, "filtered");
        assert_eq!(peak(&module, &[(LEVEL_1, 0.0)]), 0.0);
        assert_eq!(peak(&ModuleInstance::new(MAPPED, 1), &[]), 0.0, "no data");
        // Its preset and its `Default` keep the sound.
        let bytes = crate::flm::write_preset(&module).unwrap();
        let mut back = crate::flm::read_preset(&bytes, None).unwrap();
        assert_eq!(back.type_id, MAPPED);
        assert_eq!(peak(&back, &[]), open);
        back.load_default();
        assert_eq!(peak(&back, &[]), open);
    }

    #[test]
    fn mapped_defaults_match_the_registry() {
        let registry = module_spec(MAPPED).unwrap().params;
        let defaults: Vec<f32> = registry.iter().map(|p| p.default).collect();
        assert_eq!(defaults, honeydew_audio::mapped::DEFAULTS);
    }

    #[test]
    fn gmsynth_defaults_match_the_registry() {
        let registry = &module_spec(2).unwrap().params;
        assert_eq!(registry.len(), gmsynth::PARAMS);
        for (index, (param, &dsp)) in registry.iter().zip(&gmsynth::DEFAULTS).enumerate() {
            assert_eq!(dsp, param.default, "param {index} ({})", param.name);
        }
    }

    /// A song whose channel 1 is a 3x Osc, its `CSTM` `PATH` naming `path` (none for `None`) as the sample picker writes
    /// it ([`crate::project_files::load_pick`]), with its samples loaded through `read`.
    fn three_osc_song(
        path: Option<ContentPath>,
        read: &crate::sample_cache::Reader<'_>,
    ) -> (crate::song::Song, SampleCache) {
        let mut song = crate::song::Song::default();
        song.add_channel(crate::song::ChannelKind::Synth(
            crate::song::SynthKind::ThreeXOsc,
        ));
        let module = &mut song.channels[1].rack.modules[0];
        assert_eq!(module.type_id, 39);
        if let Some(path) = path {
            let picked = std::path::Path::new("shape.wav");
            crate::project_files::load_pick(module, picked, &[], Some(path)).unwrap();
        }
        let mut samples = SampleCache::default();
        samples.load(&song, read);
        (song, samples)
    }

    /// Osc 1 alone on Shape `shape` (Custom 1.0, Saw 0.5) of `synth`, playing A4 for 0.1 s.
    fn play_a4(synth: &mut dyn Instrument, shape: f32) -> Vec<f32> {
        for (i, v) in [(1, shape), (22, 0.0), (23, 0.0)] {
            synth.set_parameter(i, v);
        }
        synth.note_on(69, 1.0, 0.5);
        let (mut left, mut right) = (vec![0.0; 4800], vec![0.0; 4800]);
        let context = ProcessContext {
            sample_rate: 48_000.0,
            tempo_bpm: 120.0,
            start_beat: 0.0,
            playing: false,
        };
        synth.process(&mut left, &mut right, context);
        left
    }

    fn app_path(relative: &str) -> ContentPath {
        ContentPath::Shorthand {
            root: crate::flm::chunk::ContentRoot::App,
            relative: relative.into(),
        }
    }

    #[test]
    fn three_osc_plays_the_shape_its_cstm_path_names() {
        use honeydew_audio::builtin_shapes::shape;
        let vowel = Some(app_path("Built-in/Shapes/Vowel A.wav"));
        let (song, samples) = three_osc_song(vowel, &|_| None);
        let build = || {
            let module = &song.channels[1].rack.modules[0];
            instrument(
                &song.channels[1],
                module,
                48_000.0,
                &samples,
                Default::default(),
                &mut DefaultHasher::new(),
            )
            .unwrap()
        };
        let played = play_a4(build().as_mut(), 1.0);
        let shape = shape("Vowel A").unwrap();
        let mut want = ThreeOsc::with_custom_shape(48_000.0, 4, Some(&shape));
        assert_eq!(played, play_a4(&mut want, 1.0));
        assert!(played.iter().any(|v| v.abs() > 0.05));
        assert_ne!(played, play_a4(build().as_mut(), 0.5), "not the Saw");
    }

    #[test]
    fn a_custom_table_is_built_once_and_shared_by_each_build() {
        use std::sync::Arc;
        let vowel = app_path("Built-in/Shapes/Vowel A.wav");
        let key = SampleKey::of_path(&vowel);
        let (song, mut samples) = three_osc_song(Some(vowel), &|_| None);
        let wave = samples.shape(&key).expect("built at load");
        // Only the table stays, and nothing is missing.
        assert!(samples.get(&key).is_none());
        assert_eq!(samples.missing().count(), 0);
        samples.load(&song, &|_| None);
        assert!(Arc::ptr_eq(&wave, &samples.shape(&key).unwrap()));
        let module = &song.channels[1].rack.modules[0];
        let built = instrument(
            &song.channels[1],
            module,
            48_000.0,
            &samples,
            Default::default(),
            &mut DefaultHasher::new(),
        )
        .unwrap();
        assert_eq!(
            Arc::strong_count(&wave),
            3,
            "the cache's, this one and the build's"
        );
        drop(built);
        // A song without it frees it.
        samples.load(&crate::song::Song::default(), &|_| None);
        assert!(samples.shape(&key).is_none());
        assert_eq!(Arc::strong_count(&wave), 1);
    }

    #[test]
    fn three_osc_custom_without_a_waveform_is_silent() {
        // The fresh table is all zeros; an unresolved path leaves it so.
        let missing = Some(app_path("3xOsc Shapes/Gone.wav"));
        for (path, gone) in [(None, 0), (missing, 1)] {
            let (song, samples) = three_osc_song(path, &|_| None);
            assert_eq!(samples.missing().count(), gone);
            let module = &song.channels[1].rack.modules[0];
            let mut built = instrument(
                &song.channels[1],
                module,
                48_000.0,
                &samples,
                Default::default(),
                &mut DefaultHasher::new(),
            )
            .unwrap();
            assert!(play_a4(built.as_mut(), 1.0).iter().all(|&v| v == 0.0));
            assert!(
                play_a4(built.as_mut(), 0.5).iter().any(|v| v.abs() > 0.05),
                "Saw sounds"
            );
        }
    }

    #[test]
    fn a_built_in_shape_path_keys_its_shape_without_the_extension() {
        let module = |path: ContentPath| {
            let (mut song, _) = three_osc_song(Some(path), &|_| None);
            song.channels[1].rack.modules.remove(0)
        };
        let builtin = SampleKey::Builtin("Built-in/Shapes/Vowel A".into());
        for path in [
            "Built-in/Shapes/Vowel A.wav",
            "Built-in\\Shapes\\Vowel A.wav",
        ] {
            assert_eq!(shape_key(&module(app_path(path))), Some(builtin.clone()));
        }
        let user = ContentPath::Shorthand {
            root: crate::flm::chunk::ContentRoot::User,
            relative: "Built-in/Shapes/Vowel A.wav".into(),
        };
        assert_eq!(
            shape_key(&module(user.clone())),
            Some(SampleKey::File(user))
        );
        let original = app_path("3xOsc Shapes/Basic/Saw.wav");
        assert_eq!(
            shape_key(&module(original.clone())),
            Some(SampleKey::File(original))
        );
    }

    /// The SoundFont Player's instrument for a song naming `bank` at `My SoundFonts/bank.sf2`, and the cache's view of it.
    fn soundfont_instrument(bank: &[u8]) -> (Box<dyn Instrument>, bool) {
        use crate::flm::chunk::{ContentPath, ContentRoot};
        use crate::flm::sf2d::Sf2d;
        let path = ContentPath::Shorthand {
            root: ContentRoot::User,
            relative: "My SoundFonts/bank.sf2".into(),
        };
        let mut song = crate::song::Song::default();
        song.add_channel(crate::song::ChannelKind::Synth(
            crate::song::SynthKind::SoundFontPlayer,
        ));
        let sf2d = Sf2d {
            path: path.clone(),
            patch: 0,
        };
        let module = &mut song.channels[1].rack.modules[0];
        module.file.custom_data = Some(sf2d.write(None).unwrap());
        let mut cache = SampleCache::default();
        cache.load(&song, &|p| (*p == path).then(|| bank.to_vec()));
        let module = &song.channels[1].rack.modules[0];
        let built = instrument(
            &song.channels[1],
            module,
            48_000.0,
            &cache,
            Default::default(),
            &mut DefaultHasher::new(),
        );
        (built.unwrap(), cache.soundfont(&path).is_some())
    }

    fn played(synth: &mut dyn Instrument) -> Vec<f32> {
        let (mut left, mut right) = (vec![0.0; 2048], vec![0.0; 2048]);
        synth.note_on(69, 1.0, 0.5);
        let context = ProcessContext {
            sample_rate: 48_000.0,
            tempo_bpm: 120.0,
            start_beat: 0.0,
            playing: false,
        };
        synth.process(&mut left, &mut right, context);
        [left, right].concat()
    }

    #[test]
    fn a_soundfont_player_naming_a_bank_the_engine_cannot_parse_builds_and_is_silent() {
        // The rack shows the error for such a bank (`sf2::presets` rejects what the engine rejects); the
        // engine itself builds the module without a SoundFont and renders nothing, finite and without a panic.
        let sine = include_bytes!("../../crates/audio/tests/fixtures/sine.sf2");
        let (mut whole, loaded) = soundfont_instrument(sine);
        assert!(loaded && played(whole.as_mut()).iter().any(|&s| s != 0.0));
        // Cut off in the samples (patch headers whole), cut off anywhere, and junk.
        let cut = crate::sf2::tests::cut_off_samples(&[("A", 0, 0)]);
        let half = sine[..sine.len() / 2].to_vec();
        for bank in [cut, half, b"junk".to_vec()] {
            let (mut synth, loaded) = soundfont_instrument(&bank);
            assert!(!loaded);
            assert!(played(synth.as_mut()).iter().all(|&s| s == 0.0));
        }
    }

    #[test]
    fn gmsynth_plays_its_cstm_shapes() {
        let render = |synth: &mut dyn Instrument| {
            let (mut left, mut right) = (vec![0.0; 2048], vec![0.0; 2048]);
            synth.note_on(69, 1.0, 0.5);
            let context = ProcessContext {
                sample_rate: 48_000.0,
                tempo_bpm: 120.0,
                start_beat: 0.0,
                playing: false,
            };
            synth.process(&mut left, &mut right, context);
            left
        };
        // waveA 18 (Sine), waveB 16 (Saw), PB RANGE 1/3, MW AMOUNT 0.5, MW DEST 1.0.
        let mut module = ModuleInstance::new(2, 1);
        let words: [u32; 5] = [
            18,
            16,
            (1.0_f32 / 3.0).to_bits(),
            0.5_f32.to_bits(),
            1.0_f32.to_bits(),
        ];
        module.file.custom_data = Some(words.iter().flat_map(|w| w.to_le_bytes()).collect());
        let mut song = crate::song::Song::default();
        song.add_channel(crate::song::ChannelKind::Synth(
            crate::song::SynthKind::GmSynth,
        ));
        let built = instrument(
            &song.channels[1],
            &module,
            48_000.0,
            &SampleCache::default(),
            Default::default(),
            &mut DefaultHasher::new(),
        );
        let mut built = built.unwrap();
        let mut sine = GmSynth::new(48_000.0);
        gmsynth::prepare_setting(gmsynth::WAVE_A, 18.0);
        gmsynth::prepare_setting(gmsynth::WAVE_B, 16.0);
        sine.set_setting(gmsynth::WAVE_A, 18.0);
        sine.set_setting(gmsynth::WAVE_B, 16.0);
        let played = render(built.as_mut());
        assert_eq!(played, render(&mut sine));
        assert_ne!(
            played,
            render(&mut GmSynth::new(48_000.0)),
            "not the default shape"
        );
    }
}
