//! A plugin's sound with its knobs (`honeydew_audio::mapped`), UIHeight 13 U: YC Studio's own panel. The oscillators
//! over the filters, the envelope and the output, and the delay with its slow movement.

use honeydew_audio::mapped::{
    ATTACK, CYCLE, DELAY_LEVEL, DELAY_REPEAT, DELAY_TIME, DELAY_TONE, DETUNE, DRIVE, DRY, FREQ_1,
    FREQ_2, LEVEL_1, LEVEL_2, MOTION, PEAK_1, PEAK_2, RELEASE, SPREAD_1, SYNC, VOLUME, WAVE,
};

use crate::panels::build::*;

pub(in crate::panels) fn panel() -> Panel {
    Panel::new(vstack([
        hstack([
            spinner(1, "Wave").p(WAVE).w(Size::Flex(1.5)),
            knob(2, "Level 1").p(LEVEL_1),
            knob(3, "Level 2").p(LEVEL_2),
            knob(4, "Detune").p(DETUNE),
            knob(5, "Sync").p(SYNC),
        ]),
        hstack([
            knob(6, "Freq 1").p(FREQ_1),
            knob(7, "Peak 1").p(PEAK_1),
            knob(8, "L/R 1").p(SPREAD_1),
            knob(9, "Freq 2").p(FREQ_2),
            knob(10, "Peak 2").p(PEAK_2),
        ]),
        hstack([
            knob(11, "Drive").p(DRIVE),
            knob(12, "Attack").p(ATTACK),
            knob(13, "Release").p(RELEASE),
            knob(14, "Dry").p(DRY),
            knob(15, "Volume").p(VOLUME),
        ]),
        hstack([
            knob(16, "Delay").p(DELAY_LEVEL),
            knob(17, "Time").p(DELAY_TIME),
            knob(18, "Repeat").p(DELAY_REPEAT),
            knob(19, "Tone").p(DELAY_TONE),
            knob(20, "Motion").p(MOTION),
            knob(21, "Cycle").p(CYCLE),
        ]),
    ]))
}
