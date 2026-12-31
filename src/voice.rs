//! The part that runs on its own thread: it takes voices from the UDP port and passes them on. It knows of the game only what
//! the main part tells it.
use crate::guard::{Bucket, Window};
use crate::opus;
use crate::route::{Person, Sound, hears};
use crate::wire::{Mic, OLDEST, VERSION, udp};
use aes::Aes128;
use cbc::cipher::{BlockDecryptMut, BlockEncryptMut, KeyIvInit, block_padding::Pkcs7};
use gourd_plugin::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::rc::Rc;
use std::time::Duration;

/// What the worker starts with.
#[data]
pub struct Settings {
    pub port: u16,
    /// The first that works is taken; none means where the game listens.
    pub bind: Vec<IpAddr>,
    pub distance: f64,
    pub whisper: f64,
    pub keep_alive: u64,
    pub spectators_talk: bool,
    pub tool_pings: bool,
}
/// What the main part tells the worker.
#[data]
pub enum Order {
    /// Someone got this key and will connect.
    Add {
        player: u128,
        connection: u128,
        key: [u8; 16],
        version: i32,
    },
    Remove(u128),
    /// Everybody who was added, as they are now.
    People(Vec<Person>),
    /// Measure the connection of this player.
    Test {
        player: u128,
        id: u32,
    },
    Count,
}
/// What the worker tells the main part.
#[data]
pub enum News {
    Open(SocketAddr),
    Failed(String),
    Connected(u128),
    /// No sign of life; needs a new key.
    TimedOut(u128),
    Flood(u128),
    TooSlow,
    /// Milliseconds there and back on average.
    Tested {
        player: u128,
        id: u32,
        sent: u32,
        received: u32,
        ms: f64,
    },
    Counts(Counts),
}
#[data]
#[derive(Copy, Default)]
pub struct Counts {
    /// Voice packets that were passed on, and how often in total.
    pub heard: u64,
    pub sent: u64,
    /// Packets nobody here could have made, twice the same, too many, and audio that is none.
    pub foreign: u64,
    pub repeated: u64,
    pub flood: u64,
    pub broken: u64,
    /// Voices that were left out, because the computer is too slow for all of them.
    pub late: u64,
}

/// Honest clients send 50 voice packets per second, and a few others. After a hiccup many can arrive at once.
const PER_SECOND: u32 = 100;
const AT_ONCE: u32 = 250;
/// If passing on what waits takes longer than this, voices are left out. Otherwise all would hear everything later and later.
const MAX_WAIT: Duration = Duration::from_millis(100);
/// Between two messages about that.
const TELL_TOO_SLOW: Duration = Duration::from_secs(600);
const TOOL_PINGS_PER_SECOND: u32 = 50;
const TEST_PINGS: u32 = 20;
const TEST_INTERVAL: Duration = Duration::from_millis(50);
const TEST_WAIT: Duration = Duration::from_secs(1);
/// From how many addresses one player may try to connect at the same time.
const MAX_OFFERS: usize = 16;

struct Peer {
    player: u128,
    connection: u128,
    key: [u8; 16],
    version: i32,
    /// Goes up with every packet and starts anywhere, so that it is never the same as one the client chose for this key.
    nonce: [u8; 12],
    /// Set when the client has shown that packets to there arrive.
    address: Option<SocketAddr>,
    offers: Vec<Offer>,
    seen: Duration,
    bucket: Bucket,
    window: Window,
    flooding: bool,
    person: Option<Person>,
    test: Option<Test>,
}
/// The secret that proves that packets to this address arrive.
struct Offer {
    address: SocketAddr,
    nonce: [u8; 16],
    /// Before version 21: it came back.
    proven: bool,
}
struct Test {
    id: u32,
    sent: u32,
    waiting: HashMap<u128, Duration>,
    received: u32,
    total: Duration,
    last: Duration,
}

struct Hub {
    settings: Settings,
    main: WorkerHandle,
    socket: UdpSocket,
    peers: Vec<Peer>,
    /// By what their packets begin with: the connection, or the player before version 21.
    index: HashMap<u128, usize>,
    counts: Counts,
    tools: Bucket,
    /// What passing on one voice packet took lately, on average.
    cost: Duration,
    /// How many were too late when the main part was told, and when that was.
    told_late: (u64, Option<Duration>),
}

/// Starts the worker.
pub fn work(worker: Worker, settings: Settings) -> Result {
    let main = worker.main();
    let open = |ip: &IpAddr| worker.listen_udp_at(SocketAddr::new(*ip, settings.port));
    let socket = match settings.bind.as_slice() {
        [] => worker.listen_udp(settings.port),
        [first, rest @ ..] => rest.iter().fold(open(first), |r, ip| r.or_else(|_| open(ip))),
    };
    let socket = match socket {
        Ok(s) => s,
        Err(e) => return main.send(&News::Failed(e.message().into())),
    };
    main.send(&News::Open(socket.address()?))?;

    let keep_alive = Duration::from_millis(settings.keep_alive);
    let tools = Bucket::new(TOOL_PINGS_PER_SECOND, TOOL_PINGS_PER_SECOND);
    let hub = Hub {
        settings,
        main,
        socket,
        peers: vec![],
        index: HashMap::new(),
        counts: Counts::default(),
        tools,
        cost: Duration::ZERO,
        told_late: (0, None),
    };
    let hub = Rc::new(RefCell::new(hub));

    let h = hub.clone();
    socket.on_packet(move |from, data| h.borrow_mut().packet(from, data));
    let h = hub.clone();
    worker.on_message(move |order: Order| h.borrow_mut().order(order));
    let h = hub.clone();
    worker.every(keep_alive, move || h.borrow_mut().alive());
    worker.every(TEST_INTERVAL, move || hub.borrow_mut().test());
    Ok(())
}

impl Hub {
    fn tell(&self, news: &News) {
        // fails only while the plugin is being stopped
        let _ = self.main.send(news);
    }
    fn order(&mut self, order: Order) {
        match order {
            Order::Add { player, connection, key, version } => {
                self.remove(player);
                let peer = Peer {
                    player,
                    connection,
                    key,
                    version,
                    nonce: random_bytes(),
                    address: None,
                    offers: vec![],
                    seen: clock(),
                    bucket: Bucket::new(PER_SECOND, AT_ONCE),
                    window: Window::default(),
                    flooding: false,
                    person: None,
                    test: None,
                };
                self.peers.push(peer);
                self.reindex();
            }
            Order::Remove(player) => self.remove(player),
            Order::People(people) => {
                let mut people: HashMap<u128, Person> = people.into_iter().map(|p| (p.player, p)).collect();
                self.peers.iter_mut().for_each(|p| p.person = people.remove(&p.player));
            }
            Order::Test { player, id } => match self.peers.iter_mut().find(|p| p.player == player && p.address.is_some()) {
                Some(p) => {
                    let (waiting, total) = (HashMap::new(), Duration::ZERO);
                    p.test = Some(Test { id, sent: 0, waiting, received: 0, total, last: Duration::ZERO });
                }
                None => self.tell(&News::Tested { player, id, sent: 0, received: 0, ms: 0.0 }),
            },
            Order::Count => self.tell(&News::Counts(self.counts)),
        }
    }
    fn remove(&mut self, player: u128) {
        self.peers.retain(|p| p.player != player);
        self.reindex();
    }
    fn reindex(&mut self) {
        let id = |p: &Peer| if p.version < VERSION { p.player } else { p.connection };
        self.index = self.peers.iter().enumerate().map(|(i, p)| (id(p), i)).collect();
    }

    /// Anybody can send anything here, so all of it is checked, the cheap things first.
    fn packet(&mut self, from: SocketAddr, data: &[u8]) {
        let Some((peer, sealed)) = self.find(from, data) else {
            self.counts.foreign += 1;
            return;
        };
        let p = &mut self.peers[peer];
        // packets from elsewhere, if someone is connected, aren't worth the work
        if p.address.is_some_and(|a| a != from) {
            self.counts.foreign += 1;
            return;
        }
        let Some(message) = p.open(sealed) else {
            self.counts.foreign += 1;
            return;
        };
        // Only the player can have made it. But is it new, and does it make sense?
        let now = clock();
        if !p.bucket.take(now) {
            self.counts.flood += 1;
            if !std::mem::replace(&mut p.flooding, true) {
                let player = p.player;
                self.tell(&News::Flood(player));
            }
            return;
        }
        let mut r = PacketReader::new(&message);
        let r = &mut r;
        match r.u8() {
            Ok(udp::AUTHENTICATE) => {
                // older versions repeat what they know
                let old = p.version < VERSION;
                if old && !(r.uuid().is_ok_and(|u| u == p.player) && r.rest() == p.key) {
                    return;
                }
                let Offer { nonce, proven, .. } = *p.offer(from);
                let answer = match (old, proven) {
                    (false, _) => [&[udp::AUTHENTICATED][..], &nonce].concat(),
                    // They have no nonce, but send every ping back as it is. That proves the address just as well.
                    (true, false) => ping(u128::from_be_bytes(nonce), now),
                    (true, true) => vec![udp::AUTHENTICATED],
                };
                p.send(self.socket, from, &answer);
            }
            Ok(udp::PING) if p.version < VERSION && p.prove(from, r.rest()) => p.send(self.socket, from, &[udp::AUTHENTICATED]),
            Ok(udp::CHECK) => {
                let fits = |o: &Offer| if p.version < VERSION { o.proven && r.rest().is_empty() } else { r.rest() == o.nonce };
                if !p.offers.iter().any(|o| o.address == from && fits(o)) {
                    return;
                }
                p.seen = now;
                p.send(self.socket, from, &[udp::CHECKED]);
                if p.address.is_none() {
                    p.address = Some(from);
                    // the client asks again if it didn't get our answer
                    p.offers.retain(|o| o.address == from);
                    let player = p.player;
                    self.tell(&News::Connected(player));
                }
            }
            // everything else needs a connection
            Ok(kind) if p.address.is_some() => {
                p.seen = now;
                match kind {
                    udp::MIC => self.mic(peer, r),
                    udp::PING => {
                        if let (Some(t), Ok(id)) = (&mut p.test, r.uuid())
                            && let Some(sent) = t.waiting.remove(&id)
                        {
                            t.received += 1;
                            t.total += now.saturating_sub(sent);
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    /// Whose packet it says it is, and what is sealed in it.
    fn find<'a>(&mut self, from: SocketAddr, data: &'a [u8]) -> Option<(usize, &'a [u8])> {
        let mut r = PacketReader::new(data.strip_prefix(&[udp::MAGIC])?);
        let id = r.uuid().ok()?;
        let content = r.byte_array().ok().filter(|c| c.len() <= udp::MAX_SEALED)?;
        if id == udp::TOOL_PING && self.settings.tool_pings {
            // the answer is shorter than the question, so it is of no use to hit others with
            if content.len() == 24 && self.tools.take(clock()) {
                let _ = self.socket.send(from, content);
            }
            return None;
        }
        Some((*self.index.get(&id)?, content))
    }

    fn mic(&mut self, speaker: usize, r: &mut PacketReader) {
        let p = &mut self.peers[speaker];
        let ok = Mic::read(r).ok().filter(|m| m.audio.is_empty() || m.audio.len() <= udp::MAX_AUDIO && opus::is_valid(m.audio));
        let Some(mic) = ok else {
            self.counts.broken += 1;
            return;
        };
        if !p.window.accept(mic.number) {
            self.counts.repeated += 1;
            return;
        }
        let Some(mouth) = p.person else { return };
        let start = clock();
        if self.cost * self.socket.waiting() > MAX_WAIT {
            self.counts.late += 1;
            return;
        }
        let s = &self.settings;
        let distance = if mic.whispering { s.whisper } else { s.distance };
        // the same for all listeners, only the encryption differs
        let mut messages: [Option<Vec<u8>>; 3] = [None, None, None];
        let mut sent = 0;
        for p in &mut self.peers {
            let (Some(ear), Some(address)) = (&p.person, p.address) else { continue };
            let Some(sound) = hears(ear, &mouth, distance, s.spectators_talk) else { continue };
            let message = messages[sound as usize].get_or_insert_with(|| match sound {
                Sound::Group => mic.to_group(mouth.player),
                Sound::Player => mic.near_player(mouth.player, distance as f32),
                Sound::Place => mic.at_place(mouth.player, mouth.eye, distance as f32),
            });
            p.send(self.socket, address, message);
            sent += 1;
        }
        self.counts.heard += 1;
        self.counts.sent += sent;
        self.cost = (self.cost * 15 + clock().saturating_sub(start)) / 16;
    }

    /// Sends signs of life, and notices who gives none.
    fn alive(&mut self) {
        let now = clock();
        let limit = Duration::from_millis(self.settings.keep_alive * 10);
        let mut gone = vec![];
        for p in &mut self.peers {
            p.flooding = false;
            match p.address {
                Some(_) if now.saturating_sub(p.seen) >= limit => gone.push(p.player),
                Some(a) => p.send(self.socket, a, &[udp::KEEP_ALIVE]),
                None => {}
            }
        }
        let (late, told) = self.told_late;
        // a few after a hiccup are normal
        if self.counts.late > late + 100 && told.is_none_or(|t| now.saturating_sub(t) > TELL_TOO_SLOW) {
            self.told_late = (self.counts.late, Some(now));
            self.tell(&News::TooSlow);
        }
        for player in gone {
            self.remove(player);
            self.tell(&News::TimedOut(player));
        }
    }
    /// Goes on with the tests of connections.
    fn test(&mut self) {
        let mut done = vec![];
        for p in &mut self.peers {
            let (Some(t), Some(address)) = (&mut p.test, p.address) else { continue };
            let now = clock();
            if t.sent < TEST_PINGS {
                let id = u128::from_be_bytes(random_bytes());
                t.waiting.insert(id, now);
                (t.sent, t.last) = (t.sent + 1, now);
                p.send(self.socket, address, &ping(id, now));
            } else if t.waiting.is_empty() || now.saturating_sub(t.last) > TEST_WAIT {
                let ms = t.total.as_secs_f64() * 1000.0 / t.received.max(1) as f64;
                done.push(News::Tested { player: p.player, id: t.id, sent: t.sent, received: t.received, ms });
                p.test = None;
            }
        }
        done.iter().for_each(|d| self.tell(d));
    }
}

fn ping(id: u128, now: Duration) -> Vec<u8> {
    PacketWriter::new().u8(udp::PING).uuid(id).i64(now.as_millis() as i64).finish()
}

impl Peer {
    /// The same for an address every time.
    fn offer(&mut self, address: SocketAddr) -> &mut Offer {
        let at = self.offers.iter().position(|o| o.address == address).unwrap_or_else(|| {
            if self.offers.len() >= MAX_OFFERS {
                self.offers.remove(0);
            }
            self.offers.push(Offer { address, nonce: random_bytes(), proven: false });
            self.offers.len() - 1
        });
        &mut self.offers[at]
    }
    /// Is this the ping that was sent to there?
    fn prove(&mut self, from: SocketAddr, ping: &[u8]) -> bool {
        let offer = self.offers.iter_mut().find(|o| o.address == from && ping.starts_with(&o.nonce));
        offer.map(|o| o.proven = true).is_some()
    }
    fn open(&self, sealed: &[u8]) -> Option<Vec<u8>> {
        if self.version == OLDEST {
            let (start, rest) = sealed.split_first_chunk::<16>()?;
            return cbc::Decryptor::<Aes128>::new(&self.key.into(), start.into()).decrypt_padded_vec_mut::<Pkcs7>(rest).ok();
        }
        let (nonce, rest) = sealed.split_first_chunk()?;
        aes_gcm_decrypt(&self.key, *nonce, &[], rest).ok()
    }
    /// With what it starts with.
    fn seal(&mut self, message: &[u8]) -> Option<Vec<u8>> {
        if self.version == OLDEST {
            // here nobody may be able to guess it
            let start: [u8; 16] = random_bytes();
            let sealed = cbc::Encryptor::<Aes128>::new(&self.key.into(), &start.into()).encrypt_padded_vec_mut::<Pkcs7>(message);
            return Some([&start[..], &sealed].concat());
        }
        // the last 8 bytes count
        if let Some(count) = self.nonce.last_chunk_mut::<8>() {
            *count = u64::from_be_bytes(*count).wrapping_add(1).to_be_bytes();
        }
        Some([&self.nonce[..], &aes_gcm_encrypt(&self.key, self.nonce, &[], message).ok()?].concat())
    }
    fn send(&mut self, socket: UdpSocket, to: SocketAddr, message: &[u8]) {
        let Some(sealed) = self.seal(message) else { return };
        let packet = PacketWriter::new().u8(udp::MAGIC).byte_array(&sealed);
        // a packet that can't be sent is lost, like others on the way
        let _ = socket.send(to, &packet.finish());
    }
}
