//! What changed clients and strangers may try.
use gourd_protocol::Packet;
use server_tests::*;
use std::net::UdpSocket;

/// Three who hear each other.
fn three(h: &Host) -> [Player; 3] {
    let mut all = ["Alice", "Bob", "Mallory"].map(|n| Player::talker(h, n));
    all[0].sync();
    all
}
fn stranger(p: &Player) -> UdpSocket {
    let s = UdpSocket::bind("127.0.0.1:0").unwrap();
    s.connect(("127.0.0.1", p.secret.as_ref().unwrap().port)).unwrap();
    s.set_nonblocking(true).unwrap();
    s
}

#[test]
fn repeated_and_forged() {
    let h = host("");
    let [mut a, mut b, mut m] = three(&h);
    b.heard.clear();
    // twice the same packet, and the same number in a new packet
    a.number += 1;
    let packet = a.packet(&mic(&opus(80, 1), a.number, false));
    a.raw(&packet);
    a.raw(&packet);
    a.send(&mic(&opus(80, 2), a.number, false));
    a.fence();
    b.fence();
    assert_eq!(b.audio(), [opus(80, 1)]);

    // somebody in between sends it from elsewhere, before and after it was used
    b.heard.clear();
    let s = stranger(&a);
    s.send(&packet).unwrap();
    s.send(&a.packet(&mic(&opus(80, 3), a.number + 1, false))).unwrap();
    // Mallory with the connection of Alice, but the own key
    let sealed = seal(&m.secret.as_ref().unwrap().key, &mic(&opus(80, 4), 99, false));
    let id = a.secret.as_ref().unwrap().connection;
    m.raw(&Packet::raw().u8(255).u128(id).byte_array(&sealed).buf);
    // changed on the way
    let mut changed = a.packet(&mic(&opus(80, 5), a.number + 1, false));
    *changed.last_mut().unwrap() ^= 1;
    a.raw(&changed);
    // numbers that would confuse listeners
    for n in [-1, i64::MIN, i64::MAX, a.number + 3_000_000_000] {
        a.send(&mic(&opus(80, 6), n, false));
    }
    a.fence();
    m.fence();
    b.fence();
    assert_eq!(b.audio(), Vec::<Vec<u8>>::new());
    assert!(hears(&mut b, &mut a).is_some());
    // nobody may tell a stranger anything
    assert!(s.recv(&mut [0; 100]).is_err());
}

#[test]
fn addresses_are_proven() {
    let h = host("");
    let mut a = Player::join(&h, "Alice");
    a.request(21);
    a.wait("a secret", |a| a.secret.is_some());
    // talking and other things before the connection stands
    a.say(1);
    a.send(&[8]);
    a.send(&[&[9][..], &[0; 16]].concat());
    a.send(&[9]);
    // with the nonce of another address
    let nonce = a.ask(5, &[], 6);
    let s = stranger(&a);
    s.send(&a.packet(&[&[9][..], &nonce].concat())).unwrap();
    a.command("voicechat status", "Ignored:");
    let status = a.command("voicechat status", "Ignored:");
    assert!(status.contains("not connected"), "{status}");
    assert!(a.signals.iter().all(|s| s.0 != 10));
    a.connect();
}

/// The same for older versions, which know no nonce: they have to answer a ping first.
#[test]
fn addresses_are_proven_by_older_versions() {
    let h = host("backwards_compatibility = true");
    let mut a = Player::talker(&h, "Alice");
    for version in [18, 20] {
        let mut m = Player::join(&h, &format!("Mallory{version}"));
        m.request(version);
        m.wait("a secret", |m| m.secret.is_some());
        m.answers_pings = false;
        // Mallory pretends to be at the address of a victim, who gets the packets but has no key
        let victim = stranger(&m);
        let hello = m.packet(&[&[5][..], &m.hello()].concat());
        for _ in 0..3 {
            victim.send(&hello).unwrap();
            victim.send(&m.packet(&[9])).unwrap();
            victim.send(&m.packet(&[&[7][..], &[0; 24]].concat())).unwrap();
            victim.send(&m.packet(&[8])).unwrap();
        }
        // the own address is no better without an answer
        m.send(&[&[5][..], &m.hello()].concat());
        m.send(&[9]);
        m.wait("a ping", |m| m.signals.iter().any(|s| s.0 == 7));
        // that ping is good only for the own address
        let ping = [&[7][..], &m.signals[0].1].concat();
        victim.send(&m.packet(&ping)).unwrap();
        victim.send(&m.packet(&[9])).unwrap();
        a.sync();
        a.say(1);
        a.fence();
        let status = a.command("voicechat status", "Ignored:");
        assert!(status.contains("not connected"), "{status}");
        m.pump();
        assert!(m.signals.iter().all(|s| s.0 == 7) && m.heard.is_empty(), "{:?}", m.signals);
        let mut buf = [0; 4096];
        let mut answers = 0;
        while let Ok(n) = victim.recv(&mut buf) {
            // nothing but pings, each smaller than the question
            assert!(n < hello.len(), "{n}");
            m.signals.clear();
            m.got_packet(&buf[..n]);
            assert_eq!(m.signals[0].0, 7);
            answers += 1;
        }
        assert_eq!(answers, 3);
        // another key or name in the first packet
        let mut wrong = m.hello();
        wrong[20] ^= 1;
        m.signals.clear();
        m.send(&[&[5][..], &wrong].concat());
        m.answers_pings = true;
        m.connect();
        // a check with something behind it is none
        m.signals.clear();
        m.send(&[9, 0]);
        a.sync();
        m.pump();
        assert!(m.signals.iter().all(|s| s.0 != 10));
        drop(m);
        a.sync();
    }
}

/// Version 2.5 doesn't notice when a packet was changed on the way, but nothing may break.
#[test]
fn changed_packets_of_2_5() {
    let h = host("backwards_compatibility = true");
    let mut a = Player::talker(&h, "Alice");
    let mut m = Player::join(&h, "Mallory");
    m.request(18);
    m.connect();
    a.sync();
    m.number = 5;
    let whole = m.packet(&mic(&opus(80, 1), m.number, false));
    for at in (0..whole.len()).step_by(3) {
        let mut p = whole.clone();
        p[at] ^= 0x55;
        m.raw(&p);
        m.raw(&whole[..at]);
    }
    m.number += 2_000_000;
    a.sync();
    a.fence();
    assert!(a.kicked.is_none());
    m.number = 100;
    assert!(hears(&mut a, &mut m).is_some());
}

#[test]
fn nonsense() {
    let h = host("");
    let [mut a, mut b, mut m] = three(&h);
    b.heard.clear();
    m.number = 100;
    let s = stranger(&m);
    let id = m.secret.as_ref().unwrap().connection.to_be_bytes();
    let mut x = 7u32;
    let mut random = |n: usize| {
        let next = |_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 24) as u8
        };
        (0..n).map(next).collect::<Vec<u8>>()
    };
    for n in 0..300 {
        s.send(&random(n * 5)).unwrap();
        s.send(&[&[255][..], &random(n)].concat()).unwrap();
        // from Mallory's own address, up to the key
        m.raw(&[&[255][..], &id, &random(n)].concat());
    }
    m.raw(&[&[255][..], &id, &[255, 255, 255, 255, 7]].concat());
    m.raw(&[&[255][..], &id, &[255, 255, 255, 255, 255, 255]].concat());
    // well sealed, but wrong inside
    let mut wrong: Vec<Vec<u8>> = vec![vec![], vec![1], vec![200], vec![5; 40], vec![9; 40], vec![7; 5], vec![2; 200], vec![6]];
    for bad in [vec![2, 200, 3], opus(1300, 0), vec![0x7B; 50], vec![0x18; 50], vec![0x79; 50]] {
        m.number += 1;
        wrong.push(mic(&bad, m.number, false));
    }
    let whole = mic(&opus(80, 1), 900, false);
    wrong.extend((1..whole.len()).step_by(7).map(|n| whole[..n].to_vec()));
    // more than anybody needs
    wrong.push([mic(&opus(80, 1), 901, false), vec![0; 3000]].concat());
    for w in &wrong {
        m.send(w);
    }
    m.fence();
    b.fence();
    assert_eq!(b.audio(), Vec::<Vec<u8>>::new());
    assert!(hears(&mut b, &mut a).is_some() && hears(&mut b, &mut m).is_some());
    let status = a.command("voicechat status", "Ignored:");
    assert!(status.contains("broken") && !status.contains(" 0 broken"), "{status}");
}

#[test]
fn floods() {
    let h = host("");
    let [mut a, mut b, mut m] = three(&h);
    b.heard.clear();
    // Mallory can't get more to others than the limit
    let start = std::time::Instant::now();
    for _ in 0..5000 {
        m.say(3);
    }
    b.wait("packets", |b| !b.heard.is_empty());
    a.sync();
    // Alice isn't disturbed: hers all arrive
    for _ in 0..20 {
        a.say(9);
        b.wait("Alice", |b| b.heard.iter().filter(|h| h.audio[1] == 9).count() == a.number as usize);
    }
    let took = start.elapsed().as_secs_f64();
    let through = b.heard.iter().filter(|h| h.audio[1] == 3).count();
    assert!(through as f64 <= 250.0 + took * 100.0 + 1.0, "{through} in {took} s");
    let status = a.command("voicechat status", "Ignored:");
    assert!(!status.contains(" 0 too many"), "{status}");
    m.pump();
    assert!(m.kicked.is_none());
}

#[test]
fn wrong_payloads() {
    let h = host("");
    let mut a = Player::talker(&h, "Alice");
    let long = [&[200, 1][..], &[b'x'; 200], &[0, 0, 0]].concat();
    let wrong: [(&str, &[u8]); 8] = [
        ("voicechat:request_secret", &[1, 2]),
        ("voicechat:request_secret", &[0, 0, 0, 21, 9]),
        ("voicechat:client_state", &[]),
        ("voicechat:client_state", &[0, 0, 0]),
        ("voicechat:create_group", &[255, 255, 255, 255, 7]),
        ("voicechat:create_group", &long),
        ("voicechat:set_group", &[1; 15]),
        ("voicechat:set_group", &[255; 40]),
    ];
    for (i, (channel, data)) in wrong.into_iter().enumerate() {
        let mut m = Player::join(&h, &format!("Mallory{i}"));
        m.request(21);
        m.wait("a secret", |m| m.secret.is_some());
        m.payload(channel, data);
        let why = m.wait_kick();
        assert!(why.contains("voice chat"), "{channel}: {why}");
    }
    // names nobody could read
    for name in ["", " x", "a\u{202E}b", "a\u{E000}b", "a\nb"] {
        let g = Packet::raw().string(name).bool(false).i16(0).buf;
        a.payload("voicechat:create_group", &g);
    }
    a.sync();
    assert!(a.groups.is_empty() && a.joined.is_empty());
    // asking again brings nothing new
    for _ in 0..5 {
        a.payload("voicechat:request_secret", &21i32.to_be_bytes());
    }
    a.sync();
    assert_eq!(a.secrets, 1);

    // too many
    let mut m = Player::talker(&h, "Mallory");
    for i in 0..200 {
        m.state(i % 2 == 0, false);
    }
    assert!(m.wait_kick().contains("exceeded_packet_rate"));
    a.sync();
}

#[test]
fn guessing_passwords() {
    let h = host("");
    let mut a = Player::talker(&h, "Alice");
    let mut m = Player::talker(&h, "Mallory");
    let g = a.create_group("Secret", Some("42"), 0);
    // slowly enough for the limit of payloads
    for i in 0..12 {
        assert_eq!(m.join_group(g, Some(&format!("no{i}"))), (None, true));
    }
    // now even the right one doesn't help for a moment
    assert_eq!(m.join_group(g, Some("42")), (None, true));
}
