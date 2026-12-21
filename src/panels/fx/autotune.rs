//! Autotune (`honeydew_audio::autotune`), UIHeight 9.5 U: YC Studio's own panel. The song's key and the voice over the
//! correction's knobs, then the sound's.

use honeydew_audio::autotune::{
    AMOUNT, FLEX, FORMANT, HUMANIZE, KEEP_VIBRATO, KEY, MODE, RETUNE, SCALE, TRACKING, TRANSPOSE,
    VIBRATO, VOICE,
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
            knob(11, "Vibrato").p(VIBRATO),
            knob(12, "Formant").p(FORMANT),
            knob(13, "Transpose").p(TRANSPOSE),
        ]),
    ]))
}
