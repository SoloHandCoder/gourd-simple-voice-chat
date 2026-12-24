//! A made-up player who repeats what it hears a second later, so that one person alone can try a server:
//! `cargo run --release --example parrot 127.0.0.1:25565`
//! The server needs `online_mode = false`, because the parrot has no Minecraft account.
//!
//! With a file (Ogg with Opus frames of 20 ms) it plays that all the time instead.
use server_tests::*;
use std::time::{Duration, Instant};

/// The packets of an Ogg file with Opus, without its two headers.
fn packets(ogg: &[u8]) -> Vec<Vec<u8>> {
    let (mut all, mut packet, mut at) = (vec![], vec![], 0);
    while ogg.get(at..at + 4) == Some(b"OggS") {
        let n = ogg[at + 26] as usize;
        let table = &ogg[at + 27..at + 27 + n];
        at += 27 + n;
        for &len in table {
            packet.extend(&ogg[at..at + len as usize]);
            at += len as usize;
            if len < 255 {
                all.push(std::mem::take(&mut packet));
            }
        }
    }
    all.split_off(2)
}

fn main() {
    let mut args = std::env::args().skip(1);
    let server = args.next().expect("give me the address of a server, such as 127.0.0.1:25565").parse().expect("that is not an address with a port");
    let song = args.next().map(|f| packets(&std::fs::read(f).expect("I can't read that file")));
    let mut p = Player::join_at(server, "Parrot");
    p.request(21);
    p.connect();
    println!("The parrot is connected to the voice chat");
    let mut secrets = p.secrets;
    let mut waiting = std::collections::VecDeque::new();
    let (start, mut last, mut said, mut heard) = (Instant::now(), Instant::now(), 0, 0);
    loop {
        p.pump();
        assert!(p.kicked.is_none(), "{:?}", p.kicked);
        p.signals.clear();
        if p.secrets > secrets {
            println!("A new connection");
            p.connect();
            secrets = p.secrets;
        }
        for h in p.heard.drain(..) {
            heard += 1;
            waiting.push_back((h.at + Duration::from_secs(1), h.audio));
        }
        match &song {
            Some(song) if start.elapsed() > Duration::from_millis(20) * said => {
                p.number += 1;
                p.send(&mic(&song[said as usize % song.len()], p.number, false));
                said += 1;
            }
            None if waiting.front().is_some_and(|w| w.0 < Instant::now()) => {
                p.number += 1;
                p.send(&mic(&waiting.pop_front().unwrap().1, p.number, false));
                said += 1;
            }
            _ => {}
        }
        if last.elapsed() > Duration::from_secs(5) {
            println!("heard {heard} packets, said {said}");
            last = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}
