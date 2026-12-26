//! Autotune (`honeydew_audio::autotune`), UIHeight 12 U: YC Studio's own panel. The song's key and the voice over the
//! correction's knobs, then the sound's and the vibrato it makes.

use honeydew_audio::autotune::{
    AMOUNT, DETUNE, FLEX, FORMANT, HUMANIZE, KEEP_VIBRATO, KEY, MADE_DELAY, MADE_DEPTH, MADE_RAMP,
    MADE_RATE, MODE, NOTES, RETUNE, SCALE, TRACKING, TRANSPOSE, VIBRATO, VOICE,
};

use crate::panels::build::*;

pub(in crate::panels) fn panel() -> Panel {
    Panel::new(vstack([
        hstack([
            spinner(1, "Key").p(KEY),
            spinner(2, "Scale").p(SCALE).w(Size::Flex(2.0)),
            spinner(3, "Voice").p(VOICE).w(Size::Flex(1.5)),
            spinner(4, "Mode").p(MODE).w(Size::Flex(1.5)),
        ])
        .h(Size::U(2.5)),
        hstack([
            knob(5, "Retune").p(RETUNE),
            knob(6, "Flex").p(FLEX),
            knob(7, "Humanize").p(HUMANIZE),
            knob(8, "Amount").p(AMOUNT),
            knob(9, "Tracking").p(TRACKING),
        ]),
        hstack([
            toggle_right(10, "Keep Vibrato")
                .p(KEEP_VIBRATO)
                .w(Size::Flex(2.0)),
            spinner(14, "Notes").p(NOTES).w(Size::Flex(1.5)),
            knob(11, "Vibrato").p(VIBRATO),
            knob(12, "Formant").p(FORMANT),
            knob(13, "Transpose").p(TRANSPOSE),
            knob(15, "Detune").p(DETUNE),
        ]),
        hstack([
            knob(16, "Vib Depth").p(MADE_DEPTH),
            knob(17, "Vib Rate").p(MADE_RATE),
            knob(18, "Vib Delay").p(MADE_DELAY),
            knob(19, "Vib Ramp").p(MADE_RAMP),
        ]),
    ]))
}
