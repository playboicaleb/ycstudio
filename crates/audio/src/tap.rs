//! Live sound on its way out of the app, for the broadcast to Discord (`src/app/discord.rs`): a writer puts it into a
//! ring and one reader follows. [`OUTPUT`] is a copy of what the output plays, written by the audio thread; the output
//! itself never changes. [`BROWSER`] is what the user's studio in a browser sends to this Mac. Off until asked for.
//! Lock-free and without allocation; a reader too slow loses the oldest sound.
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

/// Frames kept, a second and more at any usual rate.
const FRAMES: usize = 1 << 16;

pub struct Ring {
    /// Each frame's left and right sample, as bits.
    frames: [AtomicU64; FRAMES],
    /// Frames ever written.
    written: AtomicU64,
    rate: AtomicU32,
    on: AtomicBool,
    /// How far behind the newest frame the reader stays, and how much further it may fall, both in ms: enough for how
    /// unevenly the sound comes in.
    lead: u32,
    slack: u32,
}

/// What the output plays.
pub static OUTPUT: Ring = Ring::new(80, 170);
/// What the studio in a browser plays, over the network.
pub static BROWSER: Ring = Ring::new(300, 400);

impl Ring {
    const fn new(lead: u32, slack: u32) -> Self {
        Self {
            frames: [const { AtomicU64::new(0) }; FRAMES],
            written: AtomicU64::new(0),
            rate: AtomicU32::new(0),
            on: AtomicBool::new(false),
            lead,
            slack,
        }
    }

    /// Starts or stops taking sound.
    pub fn set_on(&self, on: bool) {
        self.on.store(on, Ordering::Release);
    }

    /// The sound's rate as of its last block, 0 before one came.
    pub fn rate(&self) -> u32 {
        self.rate.load(Ordering::Acquire)
    }

    /// The one writer's side: `block` interleaved. Mono goes to both sides; of more than two channels the first two
    /// count.
    pub fn push(&self, block: &[f32], channels: usize, rate: u32) {
        if !self.on.load(Ordering::Acquire) || channels == 0 {
            return;
        }
        self.rate.store(rate, Ordering::Release);
        let mut at = self.written.load(Ordering::Relaxed);
        for frame in block.chunks_exact(channels) {
            let (left, right) = (frame[0], frame[usize::from(channels > 1)]);
            let bits = u64::from(left.to_bits()) << 32 | u64::from(right.to_bits());
            self.frames[at as usize % FRAMES].store(bits, Ordering::Relaxed);
            at += 1;
        }
        self.written.store(at, Ordering::Release);
    }
}

/// Follows the copy a short, steady way behind, with silence while nothing plays.
pub struct Reader {
    ring: &'static Ring,
    at: u64,
    /// Whether it has its lead: after running dry it waits for one again, so a late block costs one gap, not many.
    ready: bool,
}

impl Reader {
    /// From now on: nothing written before.
    pub fn new(ring: &'static Ring) -> Self {
        Self {
            ring,
            at: ring.written.load(Ordering::Acquire),
            ready: false,
        }
    }

    fn next(&mut self) -> [f32; 2] {
        let bits = self.ring.frames[self.at as usize % FRAMES].load(Ordering::Relaxed);
        self.at += 1;
        [
            f32::from_bits((bits >> 32) as u32),
            f32::from_bits(bits as u32),
        ]
    }

    /// Up to 20 ms of `[left, right]` frames into `out`, never waiting: how many it wrote, at least one unless `out`
    /// is empty.
    pub fn read(&mut self, out: &mut [[f32; 2]]) -> usize {
        let rate = u64::from(self.ring.rate().max(8_000));
        let written = self.ring.written.load(Ordering::Acquire);
        let ms = |ms: u32| (rate * u64::from(ms) / 1000).min(FRAMES as u64 / 2);
        let lead = ms(self.ring.lead);
        let mut behind = written.saturating_sub(self.at);
        // Too far behind (the two clocks drift, or the reader stalled): back to the lead, so that it stays live.
        if behind > lead + ms(self.ring.slack) {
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
        out[..count].fill_with(|| self.next());
        count
    }

    /// All that came since the last time, up to half a ring of the newest.
    pub fn take(&mut self) -> Vec<[f32; 2]> {
        let written = self.ring.written.load(Ordering::Acquire);
        self.at = self.at.max(written.saturating_sub(FRAMES as u64 / 2));
        (self.at..written).map(|_| self.next()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static RING: Ring = Ring::new(80, 170);

    #[test]
    fn the_reader_hears_what_was_played_and_stays_live() {
        let mut reader = Reader::new(&RING);
        let mut out = [[1.0; 2]; 4096];
        RING.push(&[0.5; 512], 2, 48_000);
        assert_eq!(
            RING.written.load(Ordering::Relaxed),
            0,
            "off, it copies nothing"
        );

        RING.set_on(true);
        let count = reader.read(&mut out);
        assert!(count > 0 && out[..count].iter().all(|f| *f == [0.0; 2]));
        // 100 ms, each frame its own number.
        let block: Vec<f32> = (0..4_800).flat_map(|i| [i as f32, -(i as f32)]).collect();
        RING.push(&block, 2, 48_000);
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
        RING.push(&vec![0.25; 2 * 48_000], 2, 48_000);
        reader.read(&mut out);
        assert!(RING.written.load(Ordering::Relaxed) - reader.at <= 48_000 * 80 / 1000);
        // Mono on both sides.
        RING.push(&[0.75; 48_000], 1, 48_000);
        reader.read(&mut out);
        assert_eq!(out[0], [0.75; 2]);
        // All at once, each frame once.
        reader.take();
        RING.push(&[0.5; 200], 2, 48_000);
        assert_eq!(reader.take(), [[0.5; 2]; 100]);
        assert!(reader.take().is_empty());
        RING.set_on(false);
    }
}
