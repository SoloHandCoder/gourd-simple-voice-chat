//! Players with older versions of Minecraft, whom the plugin ViaVersion lets in. It is a file of its own, so these tests don't run by
//! themselves:
//! `GOURD_VIAVERSION=path/to/gourd_viaversion.wasm cargo test --release --test minecraft -- --ignored`
use server_tests::old::{Old, VERSIONS, Version};
use server_tests::*;

fn both(config: &str) -> Host {
    let via = std::env::var("GOURD_VIAVERSION").expect("GOURD_VIAVERSION has to be the file of that plugin");
    host_with(config, |c| {
        std::fs::copy(via, format!("{}/gourd_viaversion.wasm", c.plugin_dir)).unwrap();
        c.plugins.insert("ViaVersion".into(), "translate = true".parse::<toml::Table>().unwrap().into());
    })
}
fn join(h: &Host, name: &str, minecraft: &'static Version, version: i32) -> Player<Old> {
    let mut p = Player::with(Old::join(h.server.addr, name, minecraft), h.server.addr, name);
    let channels = &p.bot.channels;
    assert!(channels.iter().any(|c| c == "voicechat:request_secret"), "{} was told only {channels:?}", minecraft.name);
    p.request(version);
    p.connect();
    p
}

#[test]
#[ignore = "needs the plugin ViaVersion"]
fn every_minecraft_with_every_mod() {
    let h = both("backwards_compatibility = true");
    let mut a = Player::talker(&h, "Alice");
    for minecraft in VERSIONS {
        for version in [18, 20, 21] {
            eprintln!("Minecraft {} with version {version}", minecraft.name);
            let mut p = join(&h, "Old", minecraft, version);
            a.wait("Old", |a| a.state_of("Old").is_some_and(|s| s.flags == 0));
            a.sync();
            assert!(hears(&mut p, &mut a).is_some() && hears(&mut a, &mut p).is_some());
            assert!(hears_as(&mut p, &mut a, true).unwrap().whispering);
            // commands, their answers, and a group
            let g = p.create_group("Old ones", None, 0);
            a.wait("the group", |a| a.groups.contains_key(&g));
            a.command("voicechat join Old ones", "You are in the group Old ones");
            a.sync();
            assert_eq!(hears(&mut p, &mut a).unwrap().kind, 3);
            p.command("voicechat leave", "You left the group");
            p.wait("being out", |p| p.joined.last() == Some(&(None, false)));
            a.leave_group();
            p.command("voicechat join Nothing", "There is no such group");
            let id = p.id();
            assert!(p.kicked.is_none());
            drop(p);
            a.wait("Old to leave", |a| !a.states.contains_key(&id));
        }
    }
}

#[test]
#[ignore = "needs the plugin ViaVersion"]
fn old_minecraft_without_a_newer_mod_is_told() {
    let h = both("");
    let old = VERSIONS.iter().find(|v| v.name == "1.21.3").unwrap();
    let mut p = Player::with(Old::join(h.server.addr, "Old", old), h.server.addr, "Old");
    p.request(18);
    p.message("2.6.x or 2.7.x");
    p.message("Minecraft 1.21.2, 1.21.3 and 1.21.6 have no newer one");
    assert!(p.secret.is_none());
}
