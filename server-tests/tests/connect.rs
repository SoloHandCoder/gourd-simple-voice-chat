//! From joining to talking, and what can go wrong on the way.
use server_tests::*;
use std::time::Duration;

#[test]
fn two_players_talk() {
    let h = host("");
    let mut a = Player::talker(&h, "Alice");
    let s = a.secret.clone().unwrap();
    assert_eq!((s.codec, s.mtu, s.distance, s.keep_alive, s.groups, s.recording), (0, 1275, 48.0, 1000, true, true));
    assert_eq!(s.voice_host, "");
    let mut b = Player::talker(&h, "Bob");
    assert_ne!((s.key, s.connection), (b.secret.as_ref().unwrap().key, b.secret.as_ref().unwrap().connection));
    a.wait("Bob", |a| a.state_of("Bob").is_some_and(|s| s.flags == 0));
    a.sync();

    let heard = hears(&mut b, &mut a).expect("Bob hears nothing");
    assert_eq!((heard.kind, heard.distance, heard.whispering), (2, Some(48.0), false));
    assert!(hears(&mut a, &mut b).is_some());
    let whisper = hears_as(&mut b, &mut a, true).unwrap();
    assert_eq!((whisper.distance, whisper.whispering), (Some(24.0), true));
    // the end of a sentence is a packet without audio
    a.number += 1;
    a.send(&mic(&[], a.number, false));
    b.wait("the end", |b| b.heard.iter().any(|h| h.audio.is_empty()));

    // leaving
    let id = b.id();
    drop(b);
    a.wait("Bob to leave", |a| !a.states.contains_key(&id));
}

#[test]
fn without_the_mod_and_with_another_version() {
    let h = host("");
    let mut plain = Player::join(&h, "Plain");
    let mut old = Player::join(&h, "Old");
    old.request(18);
    let text = old.message("2.6.x or 2.7.x");
    assert!(text.contains("message.voicechat.incompatible_version") && text.contains("Simple Voice Chat"), "{text}");
    old.message("You have 2.5.x. Its encryption is weak");
    for other in [17, 19, 22, -1] {
        old.messages.clear();
        old.request(other);
        old.message("2.6.x or 2.7.x");
    }

    let mut a = Player::talker(&h, "Alice");
    assert_eq!(a.state_of("Plain").unwrap().flags, NOT_CONNECTED);
    a.sync();
    a.say(1);
    a.fence();
    plain.command("voicechat", "/voicechat join");
    assert!(plain.states.is_empty() && old.states.is_empty() && old.secret.is_none());
    // the wishes of someone with a wrong version count for nothing
    old.payload("voicechat:leave_group", &[]);
    old.command("voicechat", "/voicechat join");
}

#[test]
fn needs_the_mod() {
    let h = host("force_voice_chat = true\nlogin_timeout = 1");
    let mut plain = Player::join(&h, "Plain");
    let mut a = Player::talker(&h, "Alice");
    assert!(plain.wait_kick().contains("Simple Voice Chat"));
    a.sync();
}

#[test]
fn connects_again() {
    let h = host("");
    let mut a = Player::talker(&h, "Alice");
    let mut b = Player::talker(&h, "Bob");
    let before = a.secret.clone().unwrap();
    // no sign of life for ten seconds
    a.alive = false;
    a.wait("a new secret", |a| {
        b.pump(); // Bob gives them
        a.secrets == 2
    });
    b.wait("the news", |b| b.state_of("Alice").is_some_and(|s| s.flags == NOT_CONNECTED));
    let after = a.secret.clone().unwrap();
    assert!(before.key != after.key && before.connection != after.connection);
    assert_eq!(b.secrets, 1);
    a.alive = true;
    a.connect();
    b.wait("Alice again", |b| b.state_of("Alice").is_some_and(|s| s.flags == 0));
    a.sync();
    assert!(hears(&mut a, &mut b).is_some() && hears(&mut b, &mut a).is_some());
}

#[test]
fn reloads() {
    let h = host("");
    let mut a = Player::talker(&h, "Alice");
    let mut b = Player::talker(&h, "Bob");
    let group = a.create_group("Us", None, 0);
    b.wait("the group", |b| b.groups.contains_key(&group));
    a.bot.command("plugin reload Simple Voice Chat");
    // clients with the mod don't ask twice
    for p in [&mut a, &mut b] {
        p.wait("a new secret", |p| p.secrets == 2);
        assert!(p.groups.is_empty());
        p.connect();
    }
    assert_eq!(a.joined.last(), Some(&(None, false)));
    a.sync();
    assert!(hears(&mut a, &mut b).is_some());
}

/// Someone with an older mod, with Alice, who has the newest.
fn with_older(h: &Host, version: i32) {
    let mut old = Player::join(h, "Old");
    old.request(version);
    old.connect();
    let mut a = Player::talker(h, "Alice");
    a.sync();
    assert!(hears(&mut old, &mut a).is_some() && hears(&mut a, &mut old).is_some());
    assert!(hears_as(&mut old, &mut a, true).unwrap().whispering && hears_as(&mut a, &mut old, true).unwrap().whispering);
    a.bot.command("voicechat test Old");
    a.wait("the end of the test", |a| {
        old.pump(); // which answers
        a.messages.iter().any(|m| m.contains("20 of 20 packets came back"))
    });
    let g = old.create_group("Mixed", Some("pw"), 0);
    a.wait("the group", |a| a.state_of("Old").is_some_and(|s| s.group == Some(g)));
    assert_eq!(a.join_group(g, Some("pw")), (Some(g), false));
    old.wait("Alice in it", |o| o.state_of("Alice").is_some_and(|s| s.group == Some(g)));
    a.sync();
    assert_eq!(hears(&mut old, &mut a).unwrap().kind, 3);
    old.state(false, true);
    a.wait("the state", |a| a.state_of("Old").is_some_and(|s| s.flags == DISABLED | IN_GROUP));
    old.state(false, false);

    // no sign of life
    old.alive = false;
    old.wait("a new secret", |o| {
        a.pump();
        o.secrets == 2
    });
    old.alive = true;
    old.connect();
    a.sync();
    assert!(hears(&mut old, &mut a).is_some() && hears(&mut a, &mut old).is_some());

    // someone leaves
    let id = a.id();
    drop(a);
    old.wait("Alice to leave", |o| match version {
        18 => o.states[&id].flags & NOT_CONNECTED != 0 && o.states[&id].name == "Alice",
        _ => !o.states.contains_key(&id),
    });
}
#[test]
fn version_20() {
    with_older(&host(""), 20);
}
#[test]
fn version_18() {
    // only with this setting, see its comment
    with_older(&host("backwards_compatibility = true"), 18);
}
#[test]
fn three_versions_together() {
    let h = host("backwards_compatibility = true");
    let mut a = Player::talker(&h, "New");
    let [mut b, mut c] = [("Older", 20), ("Oldest", 18)].map(|(name, version)| {
        let mut p = Player::join(&h, name);
        p.request(version);
        p.connect();
        p
    });
    a.sync();
    assert!(hears(&mut b, &mut c).is_some() && hears(&mut c, &mut b).is_some());
    assert!(hears(&mut a, &mut c).is_some() && hears(&mut c, &mut a).is_some());
    a.bot.command("plugin reload Simple Voice Chat");
    for p in [&mut a, &mut b, &mut c] {
        p.wait("a new secret", |p| p.secrets == 2);
        p.connect();
    }
    a.sync();
    assert!(hears(&mut a, &mut b).is_some() && hears(&mut b, &mut c).is_some());
}
#[test]
fn voice_host_that_is_a_port() {
    let h = host("backwards_compatibility = true\nvoice_host = \"4321\"");
    for (version, port) in [(20, false), (18, true)] {
        let mut p = Player::join(&h, &format!("V{version}"));
        p.request(version);
        p.wait("a secret", |p| p.secret.is_some());
        let s = p.secret.clone().unwrap();
        // the oldest one knows only hosts, so it is told that this is the port
        assert_eq!((s.voice_host.as_str(), s.port == 4321), (if port { "" } else { "4321" }, port));
    }
}

#[test]
fn settings() {
    let h = host(
        "voice_host = \"voice.example.com:7\"\nmax_voice_distance = 10\ncodec = \"AUDIO\"\nmtu_size = 9999\nkeep_alive = 2000\n\
         enable_groups = false\nallow_recording = false\nallow_pings = false",
    );
    let mut a = Player::talker(&h, "Alice");
    let s = a.secret.clone().unwrap();
    assert_eq!((s.codec, s.mtu, s.distance, s.keep_alive, s.groups, s.recording), (1, 2048, 10.0, 2000, false, false));
    assert_eq!(s.voice_host, "voice.example.com:7");
    // the menu for groups is off, but a changed client can ask
    a.payload("voicechat:create_group", &[&[1, b'x', 0][..], &[0, 0]].concat());
    a.sync();
    assert!(a.groups.is_empty() && a.joined.is_empty());
    // the file got comments
    let file = std::fs::read_to_string(h.dir.join("Simple Voice Chat/config.toml")).unwrap();
    assert!(file.contains("# ") && file.contains("whisper_distance = 24"), "{file}");
}

#[test]
fn tools_can_ping() {
    let h = host("");
    let a = Player::talker(&h, "Alice");
    let udp = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    udp.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let content: Vec<u8> = (0..24).collect();
    let id = 0x58bc9ae9_c7a8_45e4_a11c_efbb67199425_u128;
    let packet = [&[255][..], &id.to_be_bytes(), &[24], &content].concat();
    udp.send_to(&packet, ("127.0.0.1", a.secret.as_ref().unwrap().port)).unwrap();
    let mut buf = [0; 100];
    let n = udp.recv(&mut buf).unwrap();
    assert_eq!(buf[..n], content);
}

#[test]
fn measures_a_connection() {
    let h = host("");
    let mut a = Player::talker(&h, "Alice");
    let text = a.command("voicechat test Alice", "there and back");
    assert!(text.contains("20 of 20"), "{text}");
    let mut plain = Player::join(&h, "Plain");
    plain.command("voicechat test Plain", "doesn't have the mod");
}

#[test]
fn joins_in_the_first_moment() {
    for _ in 0..8 {
        let h = host("");
        Player::talker(&h, "Alice");
    }
}
#[test]
fn logs_in_twice() {
    let h = host("");
    let mut a = Player::talker(&h, "Alice");
    let mut b = Player::talker(&h, "Bob");
    let mut again = Player::talker(&h, "Alice");
    a.wait_kick();
    b.wait("Alice", |b| b.state_of("Alice").is_some_and(|s| s.flags == 0));
    again.sync();
    assert!(hears(&mut again, &mut b).is_some() && hears(&mut b, &mut again).is_some());
}
