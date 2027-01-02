use honeydew_audio::autotune::{AUTOTUNE, DEFAULTS, FORMANT, KEY, MODE, PARAMS, RETUNE, SCALE};
use honeydew_audio::autotune_fit::fit;
use honeydew_audio::{AudioEffect, ProcessContext};

const RATE: u32 = 48_000;

/// Someone singing a melody, a little off and with vibrato: harmonics through two formants.
fn voice() -> Vec<f32> {
    let hz = f64::from(RATE);
    let melody = [
        57.3, 59.4, 60.6, 62.3, 64.25, 61.4, 65.3, 66.4, 63.5, 57.7, 56.4, 60.2,
    ];
    let (mut phase, mut note) = (0.0f64, melody[0]);
    let length = 0.55;
    (0..(length * melody.len() as f64 * hz) as usize)
        .map(|n| {
            let t = n as f64 / hz;
            let within = t % length;
            // It slides to each note, then trembles.
            note += (melody[(t / length) as usize] - note) * (1.0 / (0.03 * hz));
            let tremble = 0.25 * (std::f64::consts::TAU * 5.3 * t).sin() * (within / 0.3).min(1.0);
            let f = 440.0 * 2f64.powf((note + tremble - 69.0) / 12.0);
            phase += f / hz;
            let tone = |k: i32| {
                let at = f * f64::from(k);
                let formant = |c: f64, w: f64| 1.0 / (1.0 + ((at - c) / w).powi(2));
                (std::f64::consts::TAU * phase * f64::from(k)).sin()
                    * (0.1 + formant(650.0, 150.0) + 0.6 * formant(1_200.0, 200.0))
                    / f64::from(k).sqrt()
            };
            let gap = (within / 0.02).min((length - within) / 0.05).min(1.0);
            (0.15 * gap * (1..18).map(tone).sum::<f64>()) as f32
        })
        .collect()
}

fn through(params: &[f32; PARAMS], input: &[f32], late: usize) -> Vec<f32> {
    let mut effect = AudioEffect::new(AUTOTUNE, RATE as f32).unwrap();
    for (index, &value) in params.iter().enumerate() {
        effect.set_parameter(index, value).unwrap();
    }
    let context = ProcessContext {
        sample_rate: RATE as f32,
        tempo_bpm: 120.0,
        start_beat: 0.0,
        playing: true,
    };
    let mut out = vec![0.0; late];
    for chunk in input.chunks(512) {
        let (mut l, mut r) = (chunk.to_vec(), chunk.to_vec());
        effect.process(&mut l, &mut r, context).unwrap();
        out.extend(l);
    }
    out.truncate(input.len());
    out
}

#[test]
fn it_finds_the_settings_a_voice_went_through() {
    let dry = voice();
    let mut hidden = DEFAULTS;
    hidden[KEY] = 7.0 / 11.0;
    hidden[SCALE] = 1.0 / 23.0;
    hidden[RETUNE] = 0.0;
    hidden[FORMANT] = 0.6;
    // 30 ms later still, as a plugin with a latency of its own.
    let wet = through(&hidden, &dry, 1_440);
    let mut last = 0.0;
    let found = fit([&dry, &dry], [&wet, &wet], RATE, &mut |p| {
        assert!(p >= last && p <= 1.0);
        last = p;
    })
    .unwrap();
    assert_eq!(
        (found.params[KEY], found.params[SCALE]),
        (hidden[KEY], hidden[SCALE])
    );
    assert!(found.params[RETUNE] <= 0.1, "{}", found.params[RETUNE]);
    assert!((found.params[FORMANT] - 0.6).abs() < 0.03);
    assert!(found.likeness > 0.93, "{}", found.likeness);
    assert_eq!(last, 1.0);

    // A slow one, on every semitone.
    let mut hidden = DEFAULTS;
    hidden[RETUNE] = 0.55;
    hidden[MODE] = 1.0;
    let wet = through(&hidden, &dry, 0);
    let found = fit([&dry, &dry], [&wet, &wet], RATE, &mut |_| {}).unwrap();
    assert_eq!(found.params[SCALE], 0.0);
    assert!(
        (0.4..=0.75).contains(&found.params[RETUNE]),
        "{}",
        found.params[RETUNE]
    );
    assert!(found.likeness > 0.9, "{}", found.likeness);
}

#[test]
fn silence_and_a_short_take_fit_nothing() {
    let none = vec![0.0; RATE as usize];
    assert!(fit([&none, &none], [&none, &none], RATE, &mut |_| {}).is_none());
    assert!(fit([&[], &[]], [&[], &[]], RATE, &mut |_| {}).is_none());
    let short = &voice()[..4_800];
    assert!(fit([short, short], [short, short], RATE, &mut |_| {}).is_none());
}
