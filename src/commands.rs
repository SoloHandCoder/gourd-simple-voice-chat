//! `/voicechat`
use crate::voice::{Counts, Order};
use crate::wire::{MOD_NAME, VERSION, mod_version};
use crate::{ADMIN, App, Asker, Mute, id_of, tell};
use gourd_plugin::*;
use std::cell::RefCell;
use std::rc::Rc;

pub fn add(server: &mut Setup, app: &Rc<RefCell<App>>) {
    server
        .command("voicechat", |ctx| {
            let mut lines = vec![
                "&6/voicechat join <group> [password]&7 - join a group",
                "&6/voicechat leave&7 - leave your group",
                "&6/voicechat invite <player>&7 - invite someone to your group",
            ];
            if ctx.is_console() || ctx.player()?.has_permission(ADMIN) {
                lines.extend([
                    "&6/voicechat status&7 - who is connected, and how much is going on",
                    "&6/voicechat test <player>&7 - measure a connection",
                    "&6/voicechat mute <player> [minutes]&7 - nobody hears them any more",
                    "&6/voicechat unmute <player>",
                ]);
            }
            ctx.reply(lines.join("\n"));
            Ok(())
        })
        .description(format!("Voice chat for players with the mod {MOD_NAME}"));

    let a = app.clone();
    server.command("voicechat join <group:text>", move |ctx| a.borrow_mut().join_command(ctx.player()?, &ctx.text("group")));
    let a = app.clone();
    server.command("voicechat leave", move |ctx| {
        let p = ctx.player()?;
        if !a.borrow_mut().leave(id_of(p)) {
            return Err("You are not in a group".into());
        }
        p.message(translated("message.voicechat.leave_successful", "You left the group"));
        Ok(())
    });
    let a = app.clone();
    server.command("voicechat invite <player>", move |ctx| a.borrow_mut().invite(ctx.player()?, ctx.arg("player")?));

    let a = app.clone();
    let status = move |ctx: &mut Ctx| {
        let mut a = a.borrow_mut();
        a.asked_for_counts.push(ctx.player().ok());
        a.order(&Order::Count);
    };
    server.command("voicechat status", status).permission(ADMIN);
    let a = app.clone();
    let test = move |ctx: &mut Ctx| a.borrow_mut().test(ctx.player().ok(), ctx.arg("player")?);
    server.command("voicechat test <player>", test).permission(ADMIN);
    let a = app.clone();
    let mute = move |ctx: &mut Ctx| {
        let (who, minutes): (Player, Option<u32>) = (ctx.arg("player")?, ctx.arg("minutes")?);
        let until = minutes.map(|m| unix_time() + u64::from(m) * 60);
        a.borrow_mut().mute(who, Some(Mute { name: who.name(), until }));
        ctx.reply(match minutes {
            Some(m) => format!("&aNobody hears {who} for {m} minutes"),
            None => format!("&aNobody hears {who} any more, until /voicechat unmute {who}"),
        });
        Ok(())
    };
    server.command("voicechat mute <player> [minutes:int]", mute).permission(ADMIN);
    let a = app.clone();
    let unmute = move |ctx: &mut Ctx| {
        let name = ctx.text("name");
        if !a.borrow_mut().unmute(&name) {
            return Err(format!("{name} is not muted").into());
        }
        ctx.reply(format!("&a{name} may speak again"));
        Ok(())
    };
    server.command("voicechat unmute <name>", unmute).permission(ADMIN);
}

impl App {
    /// Players with the mod only.
    fn with_mod(&self, p: Player) -> Result<u128> {
        let id = id_of(p);
        match self.members.get(&id) {
            Some(m) if m.version.is_some() => Ok(id),
            _ => Err(format!("{p} doesn't have the mod {MOD_NAME}").into()),
        }
    }
    /// `text` is the id of a group, or its name, and a password if it has one.
    fn join_command(&mut self, p: Player, text: &str) -> Result {
        let id = self.with_mod(p)?;
        if !self.groups_allowed(p) {
            return Err("You may not use voice chat groups".into());
        }
        let by_id = text.split_once(' ').unwrap_or((text, ""));
        let same = |g: &&crate::Group| format!("{:032x}", g.id) == by_id.0;
        let (group, password) = match self.groups.iter().find(same) {
            Some(g) => (g, by_id.1),
            None => {
                // names can have spaces, so the longest that fits is meant
                let rest = |g: &crate::Group| text.strip_prefix(g.name.as_str()).filter(|r| r.is_empty() || r.starts_with(' '));
                let fits: Vec<_> = self.groups.iter().filter_map(|g| Some((g, rest(g)?.trim_start()))).collect();
                let longest = fits.iter().map(|f| f.0.name.len()).max().ok_or("There is no such group")?;
                let mut best = fits.into_iter().filter(|f| f.0.name.len() == longest);
                let first = best.next().ok_or("There is no such group")?;
                if best.next().is_some() {
                    return Err("There are several groups with this name. Use the menu of the mod instead".into());
                }
                first
            }
        };
        let (group, name) = (group.id, plain(&group.name));
        self.join(id, group, Some(password).filter(|p| !p.is_empty()))?;
        p.message(translated("message.voicechat.join_successful", "You are in the group %s now").arg(format!("&7{name}")));
        Ok(())
    }
    fn invite(&mut self, from: Player, to: Player) -> Result {
        if from == to {
            return Err("You can't invite yourself".into());
        }
        let (me, them) = (self.with_mod(from)?, self.with_mod(to)?);
        let group = self.members[&me].state.group.and_then(|id| self.groups.iter().find(|g| g.id == id));
        let group = group.ok_or("You are not in a group")?;
        let (id, name) = (group.id, plain(&group.name));
        if let Some(m) = self.members.get_mut(&them)
            && !m.invited.contains(&id)
        {
            // the password stays secret
            m.invited.push(id);
        }
        let accept = translated("message.voicechat.accept_invite", "Join").command(format!("/voicechat join {id:032x}"));
        let text = translated("message.voicechat.invite", "%s invites you to the voice chat group %s. %s");
        to.message(text.arg(from).arg(format!("&7{name}")).arg(format!("&a[{accept}&a]")));
        from.message(translated("message.voicechat.invite_successful", "You invited %s").arg(to));
        Ok(())
    }
    fn test(&mut self, asker: Asker, who: Player) -> Result {
        let player = self.with_mod(who)?;
        self.next_test += 1;
        self.tests.insert(self.next_test, asker);
        self.order(&Order::Test { player, id: self.next_test });
        tell(asker, format!("Testing the connection of {who}, this takes up to 2 seconds..."));
        Ok(())
    }
    fn mute(&mut self, who: Player, mute: Option<Mute>) {
        match mute {
            Some(m) => drop(self.mutes.insert(who.uuid(), m)),
            None => drop(self.mutes.remove(&who.uuid())),
        }
        save("mutes", &self.mutes);
        self.check_rights();
    }
    /// By name, because they may be offline.
    fn unmute(&mut self, name: &str) -> bool {
        let before = self.mutes.len();
        self.mutes.retain(|_, m| !m.name.eq_ignore_ascii_case(name));
        save("mutes", &self.mutes);
        self.check_rights();
        self.mutes.len() < before
    }
    pub fn status(&self, who: Asker, c: &Counts) {
        let port = self.address.as_deref().map_or("&cthe port is not open".into(), |a| format!("UDP {a}"));
        let mut lines = vec![format!("&6Voice chat&7 on {port}")];
        for m in self.members.values() {
            let s = &m.state;
            let what = match m.version {
                None => "&8without the mod".into(),
                Some(_) if !s.connected => "&cnot connected".into(),
                Some(VERSION) => "&aconnected".into(),
                Some(v) => format!("&aconnected &7(mod {})", mod_version(v)),
            };
            let mut more = String::new();
            for (on, text) in
                [(s.force_muted, "muted by the server"), (s.force_disabled, "may not listen"), (s.muted, "muted"), (s.disabled, "sound off")]
            {
                more += &if on { format!("&7, {text}") } else { String::new() };
            }
            if let Some(g) = s.group.and_then(|id| self.groups.iter().find(|g| g.id == id)) {
                more += &format!("&7, in the group {}", plain(&g.name));
            }
            lines.push(format!("&f{} {what}{more}", s.name));
        }
        let muted: Vec<_> = self.mutes.values().map(|m| m.name.as_str()).collect();
        if !muted.is_empty() {
            lines.push(format!("&7Muted: {}", muted.join(", ")));
        }
        lines.push(format!("&7{} voice packets, passed on {} times", c.heard, c.sent));
        let bad =
            format!("&7Ignored: {} foreign, {} repeated, {} too many, {} broken, {} too late", c.foreign, c.repeated, c.flood, c.broken, c.late);
        lines.push(bad);
        tell(who, lines.join("\n"));
    }
}
