use honeydew_audio::autotune::{AMOUNT, AUTOTUNE, KEY, MODE, RETUNE, SCALE, TRANSPOSE, VOICE};
use honeydew_audio::{AudioEffect, ProcessContext};

const RATE: f32 = 48_000.0;

/// A voice-like tone at `hz`: harmonics falling off, for `seconds`.
fn voice(hz: impl Fn(f64) -> f64, seconds: f64) -> Vec<f32> {
    let mut phase = 0.0f64;
    (0..(seconds * f64::from(RATE)) as usize)
        .map(|n| {
            phase += hz(n as f64 / f64::from(RATE)) / f64::from(RATE);
            let tone = |k: i32| (std::f64::consts::TAU * phase * f64::from(k)).sin() / f64::from(k);
            (0.2 * (1..12).map(tone).sum::<f64>()) as f32
        })
        .collect()
}

fn run(effect: &mut AudioEffect, input: &[f32], block: usize) -> Vec<f32> {
    let context = ProcessContext {
        sample_rate: RATE,
        tempo_bpm: 120.0,
        start_beat: 0.0,
        playing: true,
    };
    let mut out = Vec::new();
    for chunk in input.chunks(block) {
        let (mut l, mut r) = (chunk.to_vec(), chunk.to_vec());
        effect.process(&mut l, &mut r, context).unwrap();
        assert_eq!(l, r);
        out.extend(l);
    }
    out
}

fn autotune(params: &[(usize, f32)]) -> AudioEffect {
    let mut effect = AudioEffect::new(AUTOTUNE, RATE).unwrap();
    for &(index, value) in params {
        effect.set_parameter(index, value).unwrap();
    }
    effect
}

/// The pitch of `x`, Hz: the best autocorrelation lag from 80 to 1000 Hz, interpolated.
fn pitch(x: &[f32]) -> f64 {
    let at = |lag: usize| -> f64 {
        let n = x.len() - 700;
        (0..n)
            .map(|i| f64::from(x[i]) * f64::from(x[i + lag]))
            .sum()
    };
    let r: Vec<f64> = (0..=600).map(at).collect();
    let best = (48..600).max_by(|&a, &b| r[a].total_cmp(&r[b])).unwrap();
    // The first of the peaks as high as the best one.
    let best = (48..=best)
        .find(|&l| r[l] > 0.97 * r[best] && r[l] >= r[l - 1] && r[l] >= r[l + 1])
        .unwrap_or(best);
    let (a, b, c) = (r[best - 1], r[best], r[best + 1]);
    f64::from(RATE) / (best as f64 + 0.5 * (a - c) / (a - 2.0 * b + c))
}

fn cents(hz: f64, to: f64) -> f64 {
    1200.0 * (hz / to).log2()
}

/// A quarter of a second from the middle.
fn middle(x: &[f32]) -> &[f32] {
    &x[24_000..36_000]
}

#[test]
fn a_flat_note_lands_on_the_key_in_every_voice_and_mode() {
    // 40 cents under A3.
    let flat = 220.0 * 2f64.powf(-40.0 / 1200.0);
    let input = voice(|_| flat, 1.0);
    for voice in 0..4 {
        for mode in [0.0, 1.0] {
            let params = [(RETUNE, 0.0), (VOICE, voice as f32 / 3.0), (MODE, mode)];
            let out = run(&mut autotune(&params), &input, 512);
            let off = cents(pitch(middle(&out)), 220.0);
            assert!(off.abs() < 5.0, "voice {voice} mode {mode}: {off}");
        }
    }
    // Amount 0 leaves it as sung.
    let out = run(&mut autotune(&[(AMOUNT, 0.0)]), &input, 512);
    assert!(cents(pitch(middle(&out)), flat).abs() < 5.0);
}

#[test]
fn the_scale_and_transpose_choose_the_note() {
    // A sharp C# in C major goes to D, not C#.
    let input = voice(|_| 277.18 * 1.01, 1.0);
    let major = [(RETUNE, 0.0), (KEY, 0.0), (SCALE, 1.0 / 23.0)];
    let out = pitch(middle(&run(&mut autotune(&major), &input, 512)));
    assert!(cents(out, 293.66).abs() < 5.0, "{out}");
    // An octave up.
    let input = voice(|_| 220.0, 1.0);
    let out = run(&mut autotune(&[(TRANSPOSE, 1.0)]), &input, 512);
    assert!(cents(pitch(middle(&out)), 440.0).abs() < 5.0);
}

#[test]
fn retune_zero_flattens_a_vibrato_that_a_slow_one_leaves() {
    let sung = |t: f64| 220.0 * 2f64.powf(0.35 / 12.0 * (std::f64::consts::TAU * 5.5 * t).sin());
    let input = voice(sung, 1.5);
    let spread = |params: &[(usize, f32)]| {
        let out = run(&mut autotune(params), &input, 512);
        let hz: Vec<f64> = (out[24_000..64_000].chunks_exact(2_000))
            .map(pitch)
            .collect();
        let (low, high) = (hz.iter()).fold((f64::MAX, 0.0f64), |(l, h), &x| (l.min(x), h.max(x)));
        cents(high, low)
    };
    let (hard, slow) = (spread(&[(RETUNE, 0.0)]), spread(&[(RETUNE, 1.0)]));
    assert!(hard < 20.0 && slow > 40.0, "{hard} {slow}");
}

#[test]
fn the_block_size_changes_nothing_and_a_switched_voice_goes_on() {
    let input = voice(|t| 200.0 + 40.0 * t, 1.0);
    let whole = run(&mut autotune(&[]), &input, 512);
    for block in [1, 37, 6_000] {
        assert!(whole == run(&mut autotune(&[]), &input, block), "{block}");
    }
    let mut effect = autotune(&[]);
    let latency = effect.latency_samples();
    run(&mut effect, &input, 512);
    effect.set_parameter(VOICE, 0.0).unwrap();
    assert_eq!(effect.latency_samples(), latency);
    let out = run(&mut effect, &input, 512);
    assert!(out[24_000..].iter().any(|x| x.abs() > 0.1));
}
