//! A made-up player with a made-up Simple Voice Chat, written from `docs/PROTOCOL.md` and not from the plugin's code, so that a
//! mistake in one of them shows.
use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes128Gcm, Nonce};
use cbc::cipher::{BlockDecryptMut, BlockEncryptMut, KeyIvInit, block_padding::Pkcs7};
use gourd_bot::{Bot, TestServer};
use gourd_data::packet::{play_c2s as c2s, play_s2c as s2c};
use gourd_protocol::{Nbt, Packet, Reader, Text};
use std::collections::HashMap;
use std::net::{SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

pub mod old;

const TARGET: &str = "wasm32-unknown-unknown";
/// A busy computer can be slow.
const PATIENCE: Duration = Duration::from_secs(20);

/// Builds the plugin once and returns the file.
fn built() -> &'static Path {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    BUILT.get_or_init(|| {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let target = dir.join("target");
        let out = Command::new(env!("CARGO"))
            .args(["build", "--release", "--target", TARGET])
            .current_dir(&dir)
            .env("CARGO_TARGET_DIR", &target)
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{log}\nThis may help: rustup target add {TARGET}");
        target.join(TARGET).join("release/simple_voice_chat.wasm")
    })
}

/// A server with the plugin.
pub struct Host {
    pub server: TestServer,
    pub dir: PathBuf,
}
/// Starts one, with these lines in the plugin's `config.toml`.
pub fn host(config: &str) -> Host {
    host_with(config, |_| {})
}
pub fn host_with(config: &str, change: impl FnOnce(&mut gourd_server::Config)) -> Host {
    static NUMBER: AtomicU32 = AtomicU32::new(0);
    // what the server says is shown with a test that fails
    let _ = tracing_subscriber::fmt().with_test_writer().try_init();
    let number = NUMBER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("gourd-voice-{}-{number}", std::process::id()));
    std::fs::create_dir_all(dir.join("Simple Voice Chat")).unwrap();
    std::fs::copy(built(), dir.join("simple_voice_chat.wasm")).unwrap();
    std::fs::write(
        dir.join("Simple Voice Chat/config.toml"),
        if config.contains("port =") { config.into() } else { format!("port = 0\n{config}\n") },
    )
    .unwrap();
    let server = TestServer::start(|c| {
        c.plugin_dir = dir.to_string_lossy().into_owned();
        c.plugins.insert("Simple Voice Chat".into(), "listen = [\"udp:0\"]".parse::<toml::Table>().unwrap().into());
        change(c);
    });
    Host { server, dir }
}
impl Drop for Host {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub name: String,
    pub flags: u8,
    pub group: Option<u128>,
}
pub const MUTED: u8 = 1;
pub const FORCE_MUTED: u8 = 2;
pub const DISABLED: u8 = 4;
pub const FORCE_DISABLED: u8 = 8;
pub const NOT_CONNECTED: u8 = 16;
pub const IN_GROUP: u8 = 32;

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub name: String,
    pub password: bool,
    pub permanent: bool,
    pub kind: i16,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Secret {
    pub key: [u8; 16],
    pub connection: u128,
    pub port: u16,
    pub player: u128,
    pub codec: u8,
    pub mtu: i32,
    pub distance: f64,
    pub keep_alive: i32,
    pub groups: bool,
    pub voice_host: String,
    pub recording: bool,
}
/// A voice packet that came.
#[derive(Clone, Debug, PartialEq)]
pub struct Heard {
    /// 2 from a player, 3 group, 4 from a place.
    pub kind: u8,
    pub speaker: u128,
    pub audio: Vec<u8>,
    pub number: i64,
    pub distance: Option<f32>,
    pub whispering: bool,
    pub place: Option<[f64; 3]>,
    pub at: Instant,
}

/// What comes over the connection of the game and matters here.
pub enum Got {
    Payload,
    Chat,
}
/// The connection of the game, of a player with the server's version of Minecraft or an older one.
pub trait Line {
    fn payload(&mut self, channel: &str, data: &[u8]);
    fn command(&mut self, command: &str);
    /// Takes what has arrived.
    fn poll(&mut self, got: &mut dyn FnMut(Got, &[u8])) -> Result<(), String>;
}
impl Line for Bot {
    fn payload(&mut self, channel: &str, data: &[u8]) {
        self.send(Packet::new(c2s::CUSTOM_PAYLOAD).string(channel).bytes(data));
    }
    fn command(&mut self, command: &str) {
        Bot::command(self, command);
    }
    fn poll(&mut self, got: &mut dyn FnMut(Got, &[u8])) -> Result<(), String> {
        let r = Bot::poll(self, |id, data, _| match id {
            s2c::CUSTOM_PAYLOAD => got(Got::Payload, data),
            s2c::SYSTEM_CHAT => got(Got::Chat, data),
            _ => {}
        });
        r.map_err(|e| format!("{e:#}"))
    }
}

pub struct Player<L: Line = Bot> {
    pub bot: L,
    pub name: String,
    pub udp: UdpSocket,
    pub server: SocketAddr,
    /// 20 behaves like version 2.6 of the mod, 18 like 2.5.
    pub version: i32,
    pub secret: Option<Secret>,
    /// How many came.
    pub secrets: u32,
    pub states: HashMap<u128, State>,
    pub groups: HashMap<u128, Group>,
    /// Answers about groups: which, and whether the password was wrong.
    pub joined: Vec<(Option<u128>, bool)>,
    pub messages: Vec<String>,
    pub heard: Vec<Heard>,
    /// What else came over UDP: the type and the rest.
    pub signals: Vec<(u8, Vec<u8>)>,
    pub kicked: Option<String>,
    pub number: i64,
    /// Answers signs of life.
    pub alive: bool,
    /// Sends pings back.
    pub answers_pings: bool,
}

/// An Opus packet of one 20 ms frame, as far as its shape goes.
pub fn opus(size: usize, fill: u8) -> Vec<u8> {
    let mut b = vec![fill; size];
    b[0] = 0x78;
    b
}
pub fn seal(key: &[u8; 16], message: &[u8]) -> Vec<u8> {
    let nonce: [u8; 12] = rand::random();
    let sealed = Aes128Gcm::new(key.into()).encrypt(Nonce::from_slice(&nonce), message).unwrap();
    [&nonce[..], &sealed].concat()
}
/// Version 2.5 of the mod did it in another way.
pub fn seal_old(key: &[u8; 16], message: &[u8]) -> Vec<u8> {
    let start: [u8; 16] = rand::random();
    let sealed = cbc::Encryptor::<aes::Aes128>::new(key.into(), &start.into()).encrypt_padded_vec_mut::<Pkcs7>(message);
    [&start[..], &sealed].concat()
}
pub fn mic(audio: &[u8], number: i64, whispering: bool) -> Vec<u8> {
    Packet::raw().u8(1).byte_array(audio).i64(number).bool(whispering).buf
}

impl Player {
    /// Joins without the mod.
    pub fn join(host: &Host, name: &str) -> Self {
        Self::join_at(host.server.addr, name)
    }
    pub fn join_at(server: SocketAddr, name: &str) -> Self {
        Self::with(Bot::join(server, name).unwrap(), server, name)
    }
    /// Joins and connects to the voice chat.
    pub fn talker(host: &Host, name: &str) -> Self {
        let mut p = Self::join(host, name);
        p.request(21);
        p.connect();
        p
    }
}
impl<L: Line> Player<L> {
    pub fn with(bot: L, server: SocketAddr, name: &str) -> Self {
        let udp = UdpSocket::bind(if server.ip().is_loopback() { "127.0.0.1:0" } else { "0.0.0.0:0" }).unwrap();
        udp.set_nonblocking(true).unwrap();
        Self {
            bot,
            name: name.into(),
            udp,
            server,
            version: 21,
            secret: None,
            secrets: 0,
            states: HashMap::new(),
            groups: HashMap::new(),
            joined: vec![],
            messages: vec![],
            heard: vec![],
            signals: vec![],
            kicked: None,
            number: 0,
            alive: true,
            answers_pings: true,
        }
    }
    pub fn payload(&mut self, channel: &str, data: &[u8]) {
        self.bot.payload(channel, data);
    }
    /// Says that it has the mod.
    pub fn request(&mut self, version: i32) {
        self.version = version;
        // what a mod loader says first
        self.payload("minecraft:register", b"voicechat:secret\0voicechat:state\0voicechat:states\0voicechat:joined_group");
        self.payload("voicechat:request_secret", &version.to_be_bytes());
    }
    /// Does all the steps to a connection and waits until the others know.
    pub fn connect(&mut self) {
        self.wait("a secret", |p| p.secret.is_some());
        self.state(false, false);
        self.authenticate();
        self.wait("being connected", |p| p.me().is_some_and(|s| s.flags & NOT_CONNECTED == 0));
    }
    /// Until the server has acknowledged the address.
    pub fn authenticate(&mut self) {
        let nonce = self.ask(5, &self.hello(), 6);
        self.ask(9, &nonce, 10);
    }
    /// What versions before 21 say in the first packet.
    pub fn hello(&self) -> Vec<u8> {
        let s = self.secret.as_ref().unwrap();
        if self.version < 21 { [&s.player.to_be_bytes()[..], &s.key].concat() } else { vec![] }
    }
    /// Sends this until such an answer comes.
    pub fn ask(&mut self, kind: u8, content: &[u8], answer: u8) -> Vec<u8> {
        self.signals.clear();
        let mut last = None::<Instant>;
        let mut found = vec![];
        self.wait(&format!("an answer to {kind}"), |p| {
            if last.is_none_or(|l| l.elapsed() > Duration::from_secs(1)) {
                p.send(&[&[kind], content].concat());
                last = Some(Instant::now());
            }
            match p.signals.iter().find(|s| s.0 == answer) {
                Some(s) => {
                    found = s.1.clone();
                    true
                }
                None => false,
            }
        });
        found
    }
    pub fn id(&self) -> u128 {
        self.secret.as_ref().expect("no secret").player
    }
    pub fn me(&self) -> Option<&State> {
        self.states.get(&self.secret.as_ref()?.player)
    }
    pub fn state_of(&self, name: &str) -> Option<&State> {
        self.states.values().find(|s| s.name == name)
    }
    pub fn state(&mut self, muted: bool, disabled: bool) {
        match self.version {
            ..21 => self.payload("voicechat:update_state", &[disabled as u8]),
            _ => self.payload("voicechat:client_state", &[muted as u8, disabled as u8]),
        }
    }
    pub fn create_group(&mut self, name: &str, password: Option<&str>, kind: i16) -> u128 {
        let before = self.joined.len();
        self.payload("voicechat:create_group", &optional(Packet::raw().string(name), password).i16(kind).buf);
        self.wait("a new group", |p| p.joined.len() > before);
        self.joined[before].0.expect("the group wasn't made")
    }
    /// Asks to join and returns the answer.
    pub fn join_group(&mut self, id: u128, password: Option<&str>) -> (Option<u128>, bool) {
        let before = self.joined.len();
        self.payload("voicechat:set_group", &optional(Packet::raw().u128(id), password).buf);
        self.wait("an answer about a group", |p| p.joined.len() > before);
        self.joined[before]
    }
    pub fn leave_group(&mut self) {
        let before = self.joined.len();
        self.payload("voicechat:leave_group", &[]);
        self.wait("leaving a group", |p| p.joined.len() > before);
    }

    /// The packet around a message.
    pub fn packet(&self, message: &[u8]) -> Vec<u8> {
        let s = self.secret.as_ref().unwrap();
        let id = if self.version < 21 { s.player } else { s.connection };
        let seal = if self.version == 18 { seal_old } else { seal };
        Packet::raw().u8(255).u128(id).byte_array(&seal(&s.key, message)).buf
    }
    pub fn raw(&self, data: &[u8]) {
        let _ = self.udp.send_to(data, (self.server.ip(), self.secret.as_ref().unwrap().port));
    }
    pub fn send(&self, message: &[u8]) {
        self.raw(&self.packet(message));
    }
    /// Says something that can be recognised, and returns it.
    pub fn say(&mut self, fill: u8) -> Vec<u8> {
        self.speak(fill, false)
    }
    pub fn speak(&mut self, fill: u8, whispering: bool) -> Vec<u8> {
        let audio = opus(80, fill);
        self.number += 1;
        self.send(&mic(&audio, self.number, whispering));
        audio
    }

    /// Takes everything that has arrived. Returns whether there was something over UDP.
    pub fn pump(&mut self) -> bool {
        let mut payloads = vec![];
        if self.kicked.is_none() {
            self.kicked = self.bot.poll(&mut |kind, data| payloads.push((kind, data.to_vec()))).err();
        }
        for (kind, data) in payloads {
            if matches!(kind, Got::Chat) {
                let nbt = Nbt::read_network(&mut Reader::new(&data)).unwrap().unwrap();
                self.messages.push(format!("{} {nbt:?}", Text::from_nbt(&nbt).to_plain()));
            } else {
                let mut r = Reader::new(&data);
                let channel = r.string(32767).unwrap().to_owned();
                self.got_payload(&channel, r);
            }
        }
        let mut buf = [0; 4096];
        let mut some = false;
        while let Ok((n, _)) = self.udp.recv_from(&mut buf) {
            some = true;
            self.got_packet(&buf[..n]);
        }
        some
    }
    fn got_payload(&mut self, channel: &str, mut r: Reader) {
        let old = self.version < 21;
        let r = &mut r;
        // the oldest version has its own names for these
        let channel = match (channel, self.version) {
            ("voicechat:player_state", 18) => "voicechat:state",
            ("voicechat:player_states", 18) => "voicechat:states",
            ("voicechat:state" | "voicechat:states" | "voicechat:remove_state", 18) => panic!("this version doesn't know {channel}"),
            _ => channel,
        };
        match channel {
            "voicechat:secret" => {
                self.secret = Some(Secret {
                    key: take(r, 16).try_into().unwrap(),
                    connection: if old { 0 } else { r.u128().unwrap() },
                    port: r.i32().unwrap() as u16,
                    player: r.u128().unwrap(),
                    codec: r.u8().unwrap(),
                    mtu: r.i32().unwrap(),
                    distance: r.f64().unwrap(),
                    keep_alive: r.i32().unwrap(),
                    groups: r.bool().unwrap(),
                    voice_host: r.string(32767).unwrap().into(),
                    recording: r.bool().unwrap(),
                });
                self.secrets += 1;
            }
            "voicechat:states" => {
                self.states.clear();
                for _ in 0..r.i32().unwrap() {
                    self.got_state(r);
                }
            }
            "voicechat:state" => self.got_state(r),
            "voicechat:remove_state" => assert!(self.states.remove(&r.u128().unwrap()).is_some(), "removed twice"),
            "voicechat:add_group" => {
                let (id, name) = (r.u128().unwrap(), r.string(512).unwrap().to_owned());
                let (password, permanent) = (r.bool().unwrap(), r.bool().unwrap());
                assert!(!r.bool().unwrap(), "hidden");
                self.groups.insert(id, Group { name, password, permanent, kind: r.i16().unwrap() });
            }
            "voicechat:remove_group" => assert!(self.groups.remove(&r.u128().unwrap()).is_some(), "an unknown group"),
            "voicechat:joined_group" => {
                let id = if r.bool().unwrap() { Some(r.u128().unwrap()) } else { None };
                self.joined.push((id, r.bool().unwrap()));
            }
            _ => return,
        }
        assert!(r.data.is_empty(), "{channel} has {} bytes too many", r.data.len());
    }
    fn got_state(&mut self, r: &mut Reader) {
        let (id, state) = if self.version < 21 {
            let flags = r.bool().unwrap() as u8 * DISABLED + r.bool().unwrap() as u8 * NOT_CONNECTED;
            let (id, name) = (r.u128().unwrap(), r.string(32767).unwrap().into());
            let group = if r.bool().unwrap() { Some(r.u128().unwrap()) } else { None };
            (id, State { name, flags, group })
        } else {
            let (flags, id) = (r.u8().unwrap(), r.u128().unwrap());
            let name = r.string(32767).unwrap().into();
            let group = (flags & IN_GROUP != 0).then(|| r.u128().unwrap());
            (id, State { name, flags, group })
        };
        self.states.insert(id, state);
    }
    /// Takes a packet of the server.
    pub fn got_packet(&mut self, data: &[u8]) {
        let at = Instant::now();
        let mut r = Reader::new(data);
        assert_eq!(r.u8().unwrap(), 255);
        let n = r.varint().unwrap() as usize;
        let sealed = take(&mut r, n);
        assert!(r.data.is_empty());
        let key = &self.secret.as_ref().unwrap().key;
        let opened = if self.version == 18 {
            let cipher = cbc::Decryptor::<aes::Aes128>::new(key.into(), sealed[..16].into());
            cipher.decrypt_padded_vec_mut::<Pkcs7>(&sealed[16..]).ok()
        } else {
            Aes128Gcm::new(key.into()).decrypt(Nonce::from_slice(&sealed[..12]), &sealed[12..]).ok()
        };
        // otherwise it is from before a new secret
        let Some(message) = opened else { return };
        let mut r = Reader::new(&message);
        let kind = r.u8().unwrap();
        if !(2..=4).contains(&kind) {
            if kind == 8 && self.alive {
                self.send(&[8]);
            }
            if kind == 7 && self.answers_pings {
                self.send(&message); // back as it is
            }
            self.signals.push((kind, message[1..].to_vec()));
            return;
        }
        let (channel, speaker) = (r.u128().unwrap(), r.u128().unwrap());
        assert_eq!(channel, speaker);
        let place = (kind == 4).then(|| [r.f64().unwrap(), r.f64().unwrap(), r.f64().unwrap()]);
        let n = r.varint().unwrap() as usize;
        let audio = take(&mut r, n).to_vec();
        let number = r.i64().unwrap();
        let distance = (kind != 3).then(|| r.f32().unwrap());
        let whispering = r.u8().unwrap() == 1;
        assert!(r.data.is_empty());
        self.heard.push(Heard { kind, speaker, audio, number, distance, whispering, place, at });
    }

    /// Takes what comes until this is true.
    #[track_caller]
    pub fn wait(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let end = Instant::now() + PATIENCE;
        loop {
            self.pump();
            if done(self) {
                return;
            }
            let tail = self.messages.len().saturating_sub(5);
            assert!(self.kicked.is_none(), "{} waited for {what}, but: {:?}", self.name, self.kicked);
            assert!(Instant::now() < end, "{} waited too long for {what}; last messages: {:#?}", self.name, &self.messages[tail..]);
            std::thread::sleep(Duration::from_micros(500));
        }
    }
    #[track_caller]
    pub fn wait_kick(&mut self) -> String {
        let end = Instant::now() + PATIENCE;
        while self.kicked.is_none() && Instant::now() < end {
            self.pump();
            std::thread::sleep(Duration::from_millis(1));
        }
        self.kicked.clone().expect("not kicked")
    }
    /// Runs a command and waits for a message.
    #[track_caller]
    pub fn command(&mut self, command: &str, answer: &str) -> String {
        self.messages.clear();
        self.bot.command(command);
        self.message(answer)
    }
    #[track_caller]
    pub fn message(&mut self, text: &str) -> String {
        self.wait(text, |p| p.messages.iter().any(|m| m.contains(text)));
        self.messages.iter().find(|m| m.contains(text)).unwrap().clone()
    }
    /// Waits until the voice part knows all that this player did in the game. Needs an operator.
    #[track_caller]
    pub fn sync(&mut self) {
        // the first may be answered before the end of the tick, when positions are passed on
        for _ in 0..2 {
            self.command("voicechat status", "Ignored:");
        }
    }
    /// Waits until the server has seen all packets this player sent, and until all it sent before that has arrived here.
    #[track_caller]
    pub fn fence(&mut self) {
        // a ping tool gets its answer in order, too, but only this shows that the connection is fine
        self.signals.clear();
        let nonce = self.nonce();
        self.ask(9, &nonce, 10);
    }
    /// The server keeps the nonce of an address, so asking again gives the same.
    fn nonce(&mut self) -> Vec<u8> {
        let hello = self.hello();
        self.ask(5, &hello, 6)
    }
    pub fn audio(&self) -> Vec<Vec<u8>> {
        self.heard.iter().map(|h| h.audio.clone()).collect()
    }
}
fn take<'a>(r: &mut Reader<'a>, n: usize) -> &'a [u8] {
    let (a, b) = r.data.split_at(n);
    r.data = b;
    a
}
fn optional(p: Packet, text: Option<&str>) -> Packet {
    text.iter().fold(p.bool(text.is_some()), |p, t| p.string(t))
}

/// One speaks, and this returns what the other hears of it, if anything.
#[track_caller]
pub fn hears<A: Line, B: Line>(ear: &mut Player<A>, mouth: &mut Player<B>) -> Option<Heard> {
    hears_as(ear, mouth, false)
}
#[track_caller]
pub fn hears_as<A: Line, B: Line>(ear: &mut Player<A>, mouth: &mut Player<B>, whispering: bool) -> Option<Heard> {
    ear.pump();
    ear.heard.clear();
    let audio = mouth.speak(rand::random(), whispering);
    mouth.fence();
    ear.fence();
    let mut all = std::mem::take(&mut ear.heard);
    assert!(all.len() < 2, "heard {} times", all.len());
    let h = all.pop()?;
    assert_eq!((&h.audio, h.number, h.speaker), (&audio, mouth.number, mouth.id()));
    Some(h)
}
