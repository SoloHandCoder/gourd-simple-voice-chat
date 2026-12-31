//! A made-up player with an older version of Minecraft. It knows only the packets that are needed to be there and to talk.
use crate::{Got, Line};
use bytes::BytesMut;
use gourd_protocol::{Packet, Reader, frame};
use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

/// A version, and the numbers of its packets. They are facts from Mojang's data generator.
pub struct Version {
    pub name: &'static str,
    protocol: i32,
    /// To the server: accept_teleportation, chat_command, chunk_batch_received, custom_payload, keep_alive, move_player_pos_rot
    play: [i32; 6],
    /// From the server: chunk_batch_finished, custom_payload, disconnect, keep_alive, player_position, system_chat
    from: [i32; 6],
}
const fn v(name: &'static str, protocol: i32, play: [i32; 6], from: [i32; 6]) -> Version {
    Version { name, protocol, play, from }
}
pub const VERSIONS: &[Version] = &[
    v("1.21.1", 767, [0, 4, 8, 18, 24, 27], [12, 25, 29, 38, 64, 108]),
    v("1.21.3", 768, [0, 5, 9, 20, 26, 29], [12, 25, 29, 39, 66, 115]),
    v("1.21.4", 769, [0, 5, 9, 20, 26, 29], [12, 25, 29, 39, 66, 115]),
    v("1.21.5", 770, [0, 5, 9, 20, 26, 29], [11, 24, 28, 38, 65, 114]),
    v("1.21.6", 771, [0, 6, 10, 21, 27, 30], [11, 24, 28, 38, 65, 114]),
    v("1.21.8", 772, [0, 6, 10, 21, 27, 30], [11, 24, 28, 38, 65, 114]),
    v("1.21.10", 773, [0, 6, 10, 21, 27, 30], [11, 24, 32, 43, 70, 119]),
    v("1.21.11", 774, [0, 6, 10, 21, 27, 30], [11, 24, 32, 43, 70, 119]),
    v("26.1.2", 775, [0, 7, 11, 22, 28, 31], [11, 24, 32, 44, 72, 121]),
    v("26.2", 776, [0, 7, 11, 22, 28, 31], [11, 24, 32, 44, 72, 121]),
    v("26.3", 777, [0, 7, 11, 22, 28, 31], [11, 24, 32, 45, 73, 124]),
    v("26.4", 778, [0, 7, 11, 22, 28, 31], [12, 25, 33, 46, 74, 125]),
];
// Before playing they are the same in all of them, but for the last one, which is one more since 26.3.
/// client_information, custom_payload, finish_configuration, keep_alive, select_known_packs
const CONFIG: [i32; 5] = [0, 2, 3, 4, 7];
/// custom_payload, disconnect, finish_configuration, keep_alive, select_known_packs
const CONFIG_FROM: [i32; 5] = [1, 2, 3, 4, 14];

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Login,
    Configuration,
    Play,
}
pub struct Old {
    version: &'static Version,
    sock: TcpStream,
    buf: BytesMut,
    threshold: Option<usize>,
    compression: Option<usize>,
    phase: Phase,
    /// Channels the server told about before the game began.
    pub channels: Vec<String>,
    there: bool,
}
impl Old {
    /// Joins and waits until the player has a place in the world.
    pub fn join(server: SocketAddr, name: &str, version: &'static Version) -> Self {
        let sock = TcpStream::connect(server).unwrap();
        sock.set_nodelay(true).unwrap();
        sock.set_nonblocking(true).unwrap();
        let mut o =
            Self { version, sock, buf: BytesMut::new(), threshold: None, compression: None, phase: Phase::Login, channels: vec![], there: false };
        o.send(Packet::new(0).varint(version.protocol).string("localhost").u16(server.port()).varint(2));
        o.send(Packet::new(0).string(name).u128(0));
        let end = Instant::now() + Duration::from_secs(20);
        while !o.there {
            assert!(Instant::now() < end, "{} doesn't get in", version.name);
            o.poll(&mut |_, _| ()).unwrap();
            std::thread::sleep(Duration::from_millis(1));
        }
        o
    }
    fn send(&mut self, p: Packet) {
        let mut out = vec![];
        frame::encode(&p.buf, self.compression, &mut out);
        let mut out = &out[..];
        while !out.is_empty() {
            match self.sock.write(out) {
                Ok(n) => out = &out[n..],
                Err(e) if e.kind() == ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(1)),
                Err(_) => return, // reading tells what happened
            }
        }
    }
    fn packet(&mut self, id: i32, r: &mut Reader, got: &mut dyn FnMut(Got, &[u8])) -> Result<(), String> {
        let config = |i: usize| Packet::new(CONFIG[i]);
        match self.phase {
            Phase::Login => match id {
                0 => return Err(format!("refused: {:?}", r.string(32767))),
                3 => {
                    self.threshold = Some(r.varint().unwrap() as usize);
                    // since 26.4 it starts after the login
                    if self.version.protocol < 778 {
                        self.compression = self.threshold;
                    }
                }
                2 => {
                    self.send(Packet::new(3));
                    self.compression = self.threshold;
                    self.phase = Phase::Configuration;
                    // language, chunks, chat, colors, skin, hand, filter, listed, and particles in later ones
                    let p = config(0).string("en_us").u8(4).varint(0).bool(true).u8(127).varint(1).bool(false).bool(true);
                    self.send(if self.version.protocol >= 768 { p.varint(0) } else { p });
                    // what Fabric says at this point
                    self.send(config(1).string("minecraft:brand").string("fabric"));
                }
                _ => {}
            },
            Phase::Configuration => match CONFIG_FROM.iter().position(|c| *c == id - (id > 14 && self.version.protocol >= 777) as i32) {
                Some(0) => {
                    if r.string(32767).unwrap() == "minecraft:register" {
                        self.channels.extend(r.data.split(|b| *b == 0).map(|c| String::from_utf8_lossy(c).into_owned()));
                    }
                }
                Some(1) => return Err(format!("disconnected: {:?}", r.data)),
                Some(2) => {
                    self.send(config(2));
                    self.phase = Phase::Play;
                }
                Some(3) => self.send(config(3).bytes(r.data)),
                Some(4) => self.send(config(4).bytes(r.data)),
                _ => {}
            },
            Phase::Play => match self.version.from.iter().position(|c| *c == id) {
                Some(0) => self.send(Packet::new(self.version.play[2]).f32(25.0)),
                Some(1) => got(Got::Payload, r.data),
                Some(2) => return Err(format!("kicked: {}", String::from_utf8_lossy(r.data))),
                Some(3) => self.send(Packet::new(self.version.play[4]).bytes(r.data)),
                Some(4) => {
                    // the number was at the end in the first versions
                    let last = self.version.protocol < 768;
                    let id = if last { 0 } else { r.varint().unwrap() };
                    let at = [r.f64().unwrap(), r.f64().unwrap(), r.f64().unwrap()];
                    let id = if last { Reader::new(&r.data[9..]).varint().unwrap() } else { id };
                    let place = |p: Packet| p.f64(at[0]).f64(at[1]).f64(at[2]).f32(0.0).f32(0.0);
                    let accept = Packet::new(self.version.play[0]).varint(id);
                    if self.version.protocol >= 777 {
                        self.send(place(accept));
                    } else {
                        self.send(accept);
                        self.send(place(Packet::new(self.version.play[5])).u8(0));
                    }
                    self.there = true;
                }
                Some(5) => got(Got::Chat, r.data),
                _ => {}
            },
        }
        Ok(())
    }
}
impl Line for Old {
    fn payload(&mut self, channel: &str, data: &[u8]) {
        self.send(Packet::new(self.version.play[3]).string(channel).bytes(data));
    }
    fn command(&mut self, command: &str) {
        self.send(Packet::new(self.version.play[1]).string(command));
    }
    fn poll(&mut self, got: &mut dyn FnMut(Got, &[u8])) -> Result<(), String> {
        let mut some = [0; 1 << 16];
        loop {
            while let Some(f) = frame::decode(&mut self.buf, self.compression.is_some()).map_err(|e| e.to_string())? {
                let mut r = Reader::new(&f);
                let id = r.varint().map_err(|e| e.to_string())?;
                self.packet(id, &mut r, got)?;
            }
            match self.sock.read(&mut some) {
                Ok(0) => return Err("the server closed the connection".into()),
                Ok(n) => self.buf.extend_from_slice(&some[..n]),
                Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(()),
                Err(e) => return Err(e.to_string()),
            }
        }
    }
}
