//! The phone and the Mac without the relay between them: WebRTC, which both ends of a browser have. The relay only carries
//! the offer and the answer. In the same Wi-Fi what is sent never leaves the house, and elsewhere it goes the short way
//! through the routers; where neither lets it, the relay goes on carrying all.
//!
//! The page (cloud/site/mac-window.js) opens two channels: [`SOUND`], whose late messages are not sent again, and the
//! other, for all the rest in order.

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use str0m::change::SdpOffer;
use str0m::channel::ChannelId;
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event, IceConnectionState, Input, Output, Rtc, RtcConfig};
use tokio::net::UdpSocket;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

/// The channel of the sound, by its name.
pub const SOUND: &str = "sound";
/// Tells each end how the world sees it; nothing of what is sent goes through it.
const STUN: &str = "stun.cloudflare.com:3478";
/// How long that may take.
const ASKING: Duration = Duration::from_millis(800);
/// What may wait in the connection besides the sound, which goes behind it.
const LITTLE: usize = 48 * 1024;
/// Without the phone for this long it is over.
const LOST: Duration = Duration::from_secs(20);

/// A connection; dropped, it ends.
pub struct Direct {
    to: UnboundedSender<(bool, Vec<u8>)>,
    open: Arc<AtomicBool>,
}

impl Direct {
    pub fn open(&self) -> bool {
        self.open.load(Ordering::Acquire) && !self.to.is_closed()
    }

    /// Sends a message of the sound, or another. Only while it is [`Direct::open`].
    pub fn send(&self, sound: bool, bytes: Vec<u8>) {
        let _ = self.to.send((sound, bytes));
    }
}

/// Answers a page's offer. `heard` takes what it says in text, in a task of the runtime this is called in.
pub async fn answer(
    offer: &str,
    heard: impl FnMut(String) + Send + 'static,
) -> Result<(String, Direct), String> {
    let wrong = |e: &dyn std::fmt::Display| format!("direct: {e}");
    // A phone hides its own address in the house behind a name that only the house knows. It finds this one.
    let offer: String = (offer.lines())
        .filter(|l| !(l.starts_with("a=candidate") && l.contains(".local ")))
        .flat_map(|l| [l, "\r\n"])
        .collect();
    let offer = SdpOffer::from_sdp_string(&offer).map_err(|e| wrong(&e))?;
    let mut rtc = RtcConfig::new()
        .set_crypto_provider(Arc::new(str0m::crypto::from_feature_flags()))
        .build(Instant::now());
    let mut lines = Vec::new();
    // The way out to anywhere, in each of the two kinds of address. Nothing is sent to find it.
    for (own, far) in [
        ("0.0.0.0:0", "1.1.1.1:53"),
        ("[::]:0", "[2606:4700:4700::1111]:53"),
    ] {
        let Ok(probe) = std::net::UdpSocket::bind(own) else {
            continue;
        };
        let Some(at) = (probe.connect(far).ok()).and_then(|()| probe.local_addr().ok()) else {
            continue;
        };
        let Ok(line) = UdpSocket::bind((at.ip(), 0)).await else {
            continue;
        };
        let Ok(at) = line.local_addr() else { continue };
        if let Ok(one) = Candidate::host(at, "udp") {
            rtc.add_local_candidate(one);
            lines.push((line, at));
        }
    }
    if lines.is_empty() {
        return Err("direct: no network".into());
    }
    if let Some((line, at)) = lines.iter().find(|(_, at)| at.is_ipv4())
        && let Ok(Some(seen)) = tokio::time::timeout(ASKING, seen_as(line)).await
        && seen != *at
        && let Ok(one) = Candidate::server_reflexive(seen, *at, "udp")
    {
        rtc.add_local_candidate(one);
    }
    let answer = rtc.sdp_api().accept_offer(offer).map_err(|e| wrong(&e))?;
    let (to, orders) = unbounded_channel();
    let open = Arc::new(AtomicBool::new(false));
    let told = open.clone();
    tokio::spawn(async move {
        if let Err(why) = run(rtc, lines, orders, &told, heard).await {
            eprintln!("direct: {why}");
        }
        told.store(false, Ordering::Release);
    });
    Ok((answer.to_sdp_string(), Direct { to, open }))
}

/// The address that the world has for `line`, by one question of STUN's.
async fn seen_as(line: &UdpSocket) -> Option<SocketAddr> {
    let server = (tokio::net::lookup_host(STUN).await.ok()?).find(SocketAddr::is_ipv4)?;
    let mut ask = [0u8; 20];
    getrandom::fill(&mut ask[8..]).ok()?;
    // A question without more, and what all of them carry.
    ask[1] = 1;
    ask[4..8].copy_from_slice(&COOKIE);
    line.send_to(&ask, server).await.ok()?;
    let mut said = [0; 1500];
    loop {
        let (n, from) = line.recv_from(&mut said).await.ok()?;
        if from == server && n >= 20 && said[8..20] == ask[8..] {
            return mapped(&said[..n]);
        }
    }
}

const COOKIE: [u8; 4] = [0x21, 0x12, 0xA4, 0x42];

/// The address in a STUN answer (XOR-MAPPED-ADDRESS, of IPv4).
fn mapped(said: &[u8]) -> Option<SocketAddr> {
    let mut at = 20;
    loop {
        let head = said.get(at..at + 4)?;
        let (kind, long) = (
            u16::from_be_bytes([head[0], head[1]]),
            usize::from(u16::from_be_bytes([head[2], head[3]])),
        );
        let value = said.get(at + 4..at + 4 + long)?;
        if kind == 0x20 && long == 8 && value[1] == 1 {
            let port = u16::from_be_bytes([value[2] ^ COOKIE[0], value[3] ^ COOKIE[1]]);
            let ip: [u8; 4] = std::array::from_fn(|i| value[4 + i] ^ COOKIE[i]);
            return Some((ip, port).into());
        }
        at += 4 + long.next_multiple_of(4);
    }
}

#[derive(Default)]
struct Waiting {
    sound: VecDeque<Vec<u8>>,
    rest: VecDeque<Vec<u8>>,
}

impl Waiting {
    fn put(&mut self, (sound, bytes): (bool, Vec<u8>)) {
        if sound {
            &mut self.sound
        } else {
            &mut self.rest
        }
        .push_back(bytes);
    }

    /// Hands the connection the sound there is, and of the rest as little as keeps it busy.
    fn pass(&mut self, rtc: &mut Rtc, [sound, rest]: [Option<ChannelId>; 2]) -> Result<(), String> {
        for (queue, id, most) in [
            (&mut self.sound, sound, usize::MAX),
            (&mut self.rest, rest, LITTLE),
        ] {
            let Some(mut channel) = id.and_then(|id| rtc.channel(id)) else {
                continue;
            };
            while let Some(next) = queue.front() {
                if channel.buffered_amount() >= most
                    || !channel.write(true, next).map_err(|e| e.to_string())?
                {
                    break;
                }
                queue.pop_front();
            }
        }
        // A sound that could not go in time is of no use later.
        while self.sound.len() > 25 {
            self.sound.pop_front();
        }
        Ok(())
    }
}

async fn run(
    mut rtc: Rtc,
    lines: Vec<(UdpSocket, SocketAddr)>,
    mut orders: UnboundedReceiver<(bool, Vec<u8>)>,
    open: &AtomicBool,
    mut heard: impl FnMut(String),
) -> Result<(), String> {
    let mut channels = [None; 2];
    let mut waiting = Waiting::default();
    let mut gone = Some(Instant::now());
    let (mut one, mut two) = (vec![0; 2048], vec![0; 2048]);
    let second = lines.get(1);
    loop {
        let until = loop {
            match rtc.poll_output().map_err(|e| e.to_string())? {
                Output::Timeout(until) => break until,
                Output::Transmit(out) => {
                    if let Some((line, _)) = lines.iter().find(|(_, at)| *at == out.source) {
                        // One that cannot leave is as one that got lost.
                        let _ = line.try_send_to(&out.contents, out.destination);
                    }
                }
                Output::Event(Event::ChannelOpen(id, name)) => {
                    channels[usize::from(name != SOUND)] = Some(id);
                    open.store(channels.iter().all(Option::is_some), Ordering::Release);
                }
                Output::Event(Event::ChannelClose(_)) => return Ok(()),
                Output::Event(Event::ChannelData(data)) => {
                    if let (false, Ok(text)) = (data.binary, String::from_utf8(data.data)) {
                        heard(text);
                    }
                }
                Output::Event(Event::IceConnectionStateChange(state)) => {
                    let lost = state == IceConnectionState::Disconnected;
                    gone =
                        (lost || !state.is_connected()).then(|| gone.unwrap_or_else(Instant::now));
                    // What is said meanwhile goes through the relay.
                    let all = channels.iter().all(Option::is_some);
                    open.store(!lost && all, Ordering::Release);
                }
                Output::Event(_) => {}
            }
        };
        if !rtc.is_alive() || gone.is_some_and(|at| at.elapsed() > LOST) {
            return Ok(());
        }
        let most = Instant::now() + Duration::from_secs(1);
        let other = async {
            match second {
                Some((line, at)) => (line.recv_from(&mut two).await, *at),
                None => std::future::pending().await,
            }
        };
        let (got, own, first) = tokio::select! {
            got = lines[0].0.recv_from(&mut one) => (got, lines[0].1, true),
            (got, at) = other => (got, at, false),
            order = orders.recv() => {
                // Nobody has it any more.
                let Some(order) = order else { return Ok(()) };
                waiting.put(order);
                while let Ok(more) = orders.try_recv() {
                    waiting.put(more);
                }
                waiting.pass(&mut rtc, channels)?;
                continue;
            }
            () = tokio::time::sleep_until(until.min(most).into()) => {
                rtc.handle_input(Input::Timeout(Instant::now())).map_err(|e| e.to_string())?;
                waiting.pass(&mut rtc, channels)?;
                continue;
            }
        };
        let Ok((n, source)) = got else { continue };
        let bytes = if first { &one[..n] } else { &two[..n] };
        let Ok(contents) = bytes.try_into() else {
            continue;
        };
        let it = Receive {
            proto: Protocol::Udp,
            source,
            destination: own,
            contents,
        };
        (rtc.handle_input(Input::Receive(Instant::now(), it))).map_err(|e| e.to_string())?;
        waiting.pass(&mut rtc, channels)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stun_answer_tells_the_address() {
        let mut said = vec![1, 1, 0, 20];
        said.extend(COOKIE);
        said.extend([0; 12]);
        // Something else first, of a length that is filled up to four.
        said.extend([0x80, 0x22, 0, 3, b'a', b'b', b'c', 0]);
        said.extend([0, 0x20, 0, 8, 0, 1]);
        said.extend([0x21 ^ 0x1F, 0x12 ^ 0x90]);
        said.extend([0x21 ^ 203, 0x12, 0xA4 ^ 113, 0x42 ^ 9]);
        assert_eq!(mapped(&said), Some("203.0.113.9:8080".parse().unwrap()));
        assert_eq!(mapped(&said[..30]), None);
    }

    /// Against a browser: its offer in the file YC_OFFER, the answer beside it. Five seconds of sound, and pictures as fast
    /// as they go.
    #[tokio::test]
    #[ignore = "needs a browser that wrote its offer"]
    async fn a_page_gets_it() {
        let path = std::env::var("YC_OFFER").unwrap();
        let offer = std::fs::read_to_string(&path).unwrap();
        let (told, mut heard) = unbounded_channel();
        let (answer, direct) = answer(&offer, move |text| drop(told.send(text)))
            .await
            .unwrap();
        std::fs::write(format!("{path}.answer"), answer).unwrap();
        let start = Instant::now();
        while !direct.open() {
            assert!(start.elapsed() < Duration::from_secs(10), "not open");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        for i in 0..250u32 {
            direct.send(false, [vec![1], vec![7; 12_000]].concat());
            direct.send(
                true,
                [vec![2], i.to_le_bytes().into(), vec![9; 3800]].concat(),
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(
            heard.recv().await.as_deref(),
            Some("{\"window\":[\"hola\"]}")
        );
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert!(direct.open());
    }
}
