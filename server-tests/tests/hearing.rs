//! Who hears whom, in the game.
use server_tests::*;

fn pair(h: &Host) -> (Player, Player) {
    (Player::talker(h, "Alice"), Player::talker(h, "Bob"))
}
fn op(p: &mut Player, command: &str) {
    p.bot.command(command);
    p.sync();
}

#[test]
fn distance_and_dimensions() {
    let h = host("max_voice_distance = 20\nwhisper_distance = 5");
    let (mut a, mut b) = pair(&h);
    op(&mut a, "tp Alice 0 100 0");
    op(&mut a, "tp Bob 18 100 0");
    assert!(hears(&mut b, &mut a).is_some() && hears(&mut a, &mut b).is_some());
    assert!(hears_as(&mut b, &mut a, true).is_none(), "a whisper is not for people that far away");
    op(&mut a, "tp Bob 4 100 0");
    assert_eq!(hears_as(&mut b, &mut a, true).unwrap().distance, Some(5.0));
    op(&mut a, "tp Bob 23 100 0");
    assert!(hears(&mut b, &mut a).is_none() && hears(&mut a, &mut b).is_none());
    // the same place in another world
    op(&mut a, "execute in minecraft:the_nether run tp Bob 0 100 0");
    assert!(hears(&mut b, &mut a).is_none() && hears(&mut a, &mut b).is_none());
    op(&mut a, "execute in minecraft:overworld run tp Bob 0 100 0");
    assert!(hears(&mut b, &mut a).is_some());
}

#[test]
fn states() {
    let h = host("");
    let (mut a, mut b) = pair(&h);
    a.sync();
    b.state(true, false);
    a.wait("Bob muted", |a| a.state_of("Bob").unwrap().flags == MUTED);
    a.sync();
    assert!(hears(&mut b, &mut a).is_some());
    b.state(false, true);
    a.wait("Bob's sound off", |a| a.state_of("Bob").unwrap().flags == DISABLED);
    a.sync();
    assert!(hears(&mut b, &mut a).is_none());
    b.state(false, false);
    a.wait("Bob's sound on", |a| a.state_of("Bob").unwrap().flags == 0);
    a.sync();
    assert!(hears(&mut b, &mut a).is_some());
    // the dead still talk, as with the mod's own server
    op(&mut a, "kill Bob");
    assert!(hears(&mut a, &mut b).is_some() && hears(&mut b, &mut a).is_some());
}

#[test]
fn spectators() {
    let h = host("spectator_player_possession = true");
    let (mut a, mut b) = pair(&h);
    let mut c = Player::talker(&h, "Cleo");
    op(&mut a, "gamemode spectator Bob");
    assert!(hears(&mut a, &mut b).is_none() && hears(&mut b, &mut a).is_some());
    op(&mut a, "gamemode spectator Cleo");
    assert_eq!(hears(&mut c, &mut b).unwrap().kind, 2);
    // through the eyes of Alice
    op(&mut a, "spectate Alice Bob");
    assert_eq!(hears(&mut a, &mut b).unwrap().kind, 3);
    assert!(hears(&mut c, &mut b).is_none());
}
#[test]
fn spectators_that_everyone_hears() {
    let h = host("spectator_interaction = true");
    let (mut a, mut b) = pair(&h);
    op(&mut a, "tp Alice 0 100 0");
    op(&mut a, "tp Bob 3 100 4");
    op(&mut a, "gamemode spectator Bob");
    let heard = hears(&mut a, &mut b).unwrap();
    assert_eq!((heard.kind, heard.distance), (4, Some(48.0)));
    let [x, y, z] = heard.place.unwrap();
    assert!((x - 3.0).abs() < 1.0 && (z - 4.0).abs() < 1.0 && (101.0..102.0).contains(&y), "{x} {y} {z}");
}

#[test]
fn groups() {
    let h = host("permanent_groups = [{ name = \"Lobby\", type = \"open\" }]");
    let (mut a, mut b) = pair(&h);
    let mut c = Player::talker(&h, "Cleo");
    let lobby = *a.groups.iter().find(|g| g.1.name == "Lobby").unwrap().0;
    assert_eq!(a.groups[&lobby], Group { name: "Lobby".into(), password: false, permanent: true, kind: 1 });

    // normal: they hear each other everywhere, others hear nothing of it
    let g = a.create_group("Two words", Some("secret"), 0);
    b.wait("the group", |b| b.groups.contains_key(&g));
    assert_eq!(b.groups[&g], Group { name: "Two words".into(), password: true, permanent: false, kind: 0 });
    assert_eq!(b.join_group(g, None), (None, true));
    assert_eq!(b.join_group(g, Some("Secret")), (None, true));
    assert_eq!(b.join_group(g, Some("secret")), (Some(g), false));
    a.wait("Bob in it", |a| a.state_of("Bob").unwrap().group == Some(g));
    op(&mut a, "tp Bob 900 100 0");
    let heard = hears(&mut a, &mut b).unwrap();
    assert_eq!((heard.kind, heard.distance), (3, None));
    assert!(hears(&mut c, &mut a).is_none(), "Cleo is next to Alice, but not in the group");
    assert!(hears(&mut a, &mut c).is_some(), "Alice still hears who is near");
    assert!(hears(&mut b, &mut c).is_none(), "Bob is far away");

    // open: those nearby hear it, too
    assert_eq!(a.join_group(lobby, None), (Some(lobby), false));
    a.sync();
    assert_eq!(hears(&mut c, &mut a).unwrap().kind, 2);
    assert!(hears(&mut b, &mut a).is_none());

    // the last one leaves
    b.leave_group();
    a.wait("the end of the group", |a| !a.groups.contains_key(&g));
    a.leave_group();
    a.sync();
    assert!(a.groups.contains_key(&lobby), "this one stays");
    assert!(hears(&mut c, &mut a).is_some());

    // isolated: they hear nothing else
    let g = a.create_group("Alone", None, 2);
    a.sync();
    assert!(hears(&mut a, &mut c).is_none() && hears(&mut c, &mut a).is_none());
    // someone who quits leaves, too
    drop(a);
    c.wait("the end of the group", |c| !c.groups.contains_key(&g));
    // a group that is gone
    c.payload("voicechat:set_group", &[&g.to_be_bytes()[..], &[0]].concat());
    c.sync();
    assert!(c.joined.is_empty());
}

#[test]
fn commands() {
    let h = host("");
    let (mut a, mut b) = pair(&h);
    a.command("voicechat leave", "not in a group");
    a.command("voicechat invite Bob", "not in a group");
    a.command("voicechat invite Alice", "can't invite yourself");
    a.command("voicechat join Nowhere", "no such group");
    let g = a.create_group("Best friends", Some("pass word"), 0);
    b.command("voicechat join Best friends wrong", "not the password");
    a.command("voicechat invite Bob", "invited Bob");
    let invitation = b.message("invites you");
    assert!(invitation.contains("message.voicechat.invite") && !invitation.contains("pass word"), "{invitation}");
    // what a click on it does
    b.command(&format!("voicechat join {g:032x}"), "Best friends");
    b.wait("the group", |b| b.joined.last() == Some(&(Some(g), false)));
    b.command("voicechat leave", "left");
    // an invitation is good for one time
    b.command(&format!("voicechat join {g:032x}"), "not the password");
    b.command("voicechat join Best friends pass word", "Best friends");

    // muting by operators
    a.command("voicechat mute Bob", "Nobody hears Bob");
    a.wait("Bob muted", |a| a.state_of("Bob").unwrap().flags & FORCE_MUTED != 0);
    a.sync();
    assert!(hears(&mut a, &mut b).is_none(), "not even in the group");
    assert!(hears(&mut b, &mut a).is_some());
    a.command("voicechat status", "muted by the server");
    // it isn't gone after a new start of the plugin
    drop(b);
    let mut b = Player::talker(&h, "Bob");
    assert_ne!(b.me().unwrap().flags & FORCE_MUTED, 0);
    a.command("voicechat unmute bob", "may speak again");
    a.command("voicechat unmute bob", "not muted");
    b.wait("not muted", |b| b.me().unwrap().flags & FORCE_MUTED == 0);
    a.leave_group();
    a.sync();
    assert!(hears(&mut a, &mut b).is_some());
}

#[test]
fn permissions() {
    let h = host_with("everyone_may_speak = false\neveryone_may_listen = false\neveryone_may_use_groups = false", |c| c.default_op_level = 0);
    let mut a = Player::talker(&h, "Alice");
    let mut b = Player::talker(&h, "Bob");
    for p in [&a, &b] {
        assert_eq!(p.me().unwrap().flags, FORCE_MUTED | FORCE_DISABLED);
    }
    assert!(hears(&mut a, &mut b).is_none() && hears(&mut b, &mut a).is_none());
    a.payload("voicechat:create_group", &[1, b'x', 0, 0, 0]);
    a.wait("a refusal, or a group", |a| a.joined.is_empty());
    let help = a.command("voicechat", "/voicechat join");
    assert!(!help.contains("mute") && a.groups.is_empty());
    a.bot.command("voicechat mute Bob");
    a.bot.command("voicechat status");
    a.command("voicechat", "/voicechat join");
    assert!(!a.messages.iter().any(|m| m.contains("Nobody hears") || m.contains("Ignored:")));
}
