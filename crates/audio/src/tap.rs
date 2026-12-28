//! A copy of what the output plays, for the live broadcast to Discord (`src/app/discord.rs`): the audio thread writes
//! each sub-block it hands the device into a ring, and one reader follows it. Off until asked for; the output itself
//! never changes. Lock-free and without allocation on the audio thread; a reader too slow loses the oldest sound.
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

/// Frames kept, a second and more at any usual rate.
const FRAMES: usize = 1 << 16;

/// Each frame's left and right sample, as bits.
static RING: [AtomicU64; FRAMES] = [const { AtomicU64::new(0) }; FRAMES];
/// Frames ever written.
static WRITTEN: AtomicU64 = AtomicU64::new(0);
static RATE: AtomicU32 = AtomicU32::new(0);
static ON: AtomicBool = AtomicBool::new(false);

/// Starts or stops the copy.
pub fn set_on(on: bool) {
    ON.store(on, Ordering::Release);
}

/// The output's rate as of its last block, 0 before one was copied.
pub fn rate() -> u32 {
    RATE.load(Ordering::Acquire)
}

/// The audio thread's side: `block` interleaved as the device takes it. Mono goes to both sides; of more than two
/// channels the first two count.
pub(crate) fn push(block: &[f32], channels: usize, rate: u32) {
    if !ON.load(Ordering::Acquire) || channels == 0 {
        return;
    }
    RATE.store(rate, Ordering::Release);
    let mut at = WRITTEN.load(Ordering::Relaxed);
    for frame in block.chunks_exact(channels) {
        let (left, right) = (frame[0], frame[usize::from(channels > 1)]);
        let bits = u64::from(left.to_bits()) << 32 | u64::from(right.to_bits());
        RING[at as usize % FRAMES].store(bits, Ordering::Relaxed);
        at += 1;
    }
    WRITTEN.store(at, Ordering::Release);
}

/// Follows the copy a short, steady way behind, with silence while nothing plays.
pub struct Reader {
    at: u64,
    /// Whether it has its lead: after running dry it waits for one again, so a late callback costs one gap, not many.
    ready: bool,
}

impl Default for Reader {
    fn default() -> Self {
        Self::new()
    }
}

impl Reader {
    pub fn new() -> Self {
        Self {
            at: WRITTEN.load(Ordering::Acquire),
            ready: false,
        }
    }

    /// Up to 20 ms of `[left, right]` frames into `out`, never waiting: how many it wrote, at least one unless `out`
    /// is empty.
    pub fn read(&mut self, out: &mut [[f32; 2]]) -> usize {
        let rate = u64::from(rate().max(8_000));
        let written = WRITTEN.load(Ordering::Acquire);
        let lead = rate * 80 / 1000;
        let mut behind = written.saturating_sub(self.at);
        // Too far behind (the two clocks drift, or the reader stalled): back to the lead, so that it stays live.
        if behind > rate / 4 {
            self.at = written - lead;
            behind = lead;
        }
        self.ready = if self.ready {
            behind > 0
        } else {
            behind >= lead
        };
        if !self.ready {
            let count = out.len().min(rate as usize / 200);
            out[..count].fill([0.0; 2]);
            return count;
        }
        let count = out.len().min(behind as usize).min(rate as usize / 50);
        for frame in &mut out[..count] {
            let bits = RING[self.at as usize % FRAMES].load(Ordering::Relaxed);
            *frame = [
                f32::from_bits((bits >> 32) as u32),
                f32::from_bits(bits as u32),
            ];
            self.at += 1;
        }
        count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One test, for the ring is one.
    #[test]
    fn the_reader_hears_what_was_played_and_stays_live() {
        let mut reader = Reader::new();
        let mut out = [[1.0; 2]; 4096];
        push(&[0.5; 512], 2, 48_000);
        assert_eq!(WRITTEN.load(Ordering::Relaxed), 0, "off, it copies nothing");

        set_on(true);
        let count = reader.read(&mut out);
        assert!(count > 0 && out[..count].iter().all(|f| *f == [0.0; 2]));
        // 100 ms, each frame its own number.
        let block: Vec<f32> = (0..4_800).flat_map(|i| [i as f32, -(i as f32)]).collect();
        push(&block, 2, 48_000);
        let mut heard = Vec::new();
        while heard.len() < 4_800 {
            let count = reader.read(&mut out);
            heard.extend_from_slice(&out[..count]);
        }
        assert!(
            heard
                .iter()
                .enumerate()
                .all(|(i, f)| *f == [i as f32, -(i as f32)]),
            "every frame once, in order"
        );
        // Dry: silence, never an end.
        let count = reader.read(&mut out);
        assert!(count > 0 && out[..count].iter().all(|f| *f == [0.0; 2]));
        // A second left unread: it goes on 80 ms from the newest.
        push(&vec![0.25; 2 * 48_000], 2, 48_000);
        reader.read(&mut out);
        assert!(WRITTEN.load(Ordering::Relaxed) - reader.at <= 48_000 * 80 / 1000);
        // Mono on both sides.
        push(&[0.75; 48_000], 1, 48_000);
        reader.read(&mut out);
        assert_eq!(out[0], [0.75; 2]);
        set_on(false);
    }
}
