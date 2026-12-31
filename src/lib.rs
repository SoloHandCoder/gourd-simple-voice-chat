//! Voices for players with the mod Simple Voice Chat.
//!
//! - `lib.rs`: the part that sees the game. It hands out keys, and knows who is who, the groups and the rights.
//! - `commands.rs`: `/voicechat`
//! - `voice.rs`: the worker with the UDP port, which passes the voices on. `route.rs` decides who hears whom.
//! - `wire.rs`, `opus.rs`, `guard.rs`: the bytes, and what is wrong with them
//!
//! `docs/PROTOCOL.md` describes how mod and server talk.
mod commands;
mod config;
mod guard;
mod opus;
mod route;
mod voice;
mod wire;

use config::Config;
use gourd_plugin::*;
use guard::Bucket;
use route::Person;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::time::Duration;
use voice::{News, Order, Settings};
use wire::{GroupType, MOD_NAME, OLDER, OLDEST, State, VERSION, channel, mod_version};

const SPEAK: &str = "voicechat.speak";
const LISTEN: &str = "voicechat.listen";
const GROUPS: &str = "voicechat.groups";
pub const ADMIN: &str = "voicechat.admin";

/// Payloads per second a client may send, and at once.
const PAYLOADS: (u32, u32) = (16, 80);
/// Wrong passwords until someone has to wait.
const WRONG_PASSWORDS: (u32, u32) = (1, 8);
/// If the first packets don't come within this time, something blocks them.
const NO_UDP: Duration = Duration::from_secs(20);

#[plugin(name = "Simple Voice Chat")]
fn main(server: &mut Setup) -> Result {
    let config = Config::load().clone().check();
    if !server.needs([Permit::ListenUdp(config.port)]) {
        return Ok(()); // the log tells the owner what to do
    }
    let settings = Settings {
        port: config.port,
        bind: config.bind()?,
        distance: config.max_voice_distance,
        whisper: config.whisper_distance,
        keep_alive: config.keep_alive,
        spectators_talk: config.spectator_interaction,
        tool_pings: config.allow_pings,
    };
    let worker = start_worker(voice::work, settings)?;
    let app = Rc::new(RefCell::new(App::new(config, worker)));

    let a = app.clone();
    worker.on_message(move |news: News| a.borrow_mut().news(news));
    let a = app.clone();
    worker.on_restart(move || a.borrow_mut().worker_restarted());

    let a = app.clone();
    server.on_join(move |e| a.borrow_mut().joined(e.player));
    let a = app.clone();
    server.on_quit(move |e| a.borrow_mut().left(e.player));
    let a = app.clone();
    server.on_tick(move |e| a.borrow_mut().tick(e.tick));
    let a = app.clone();
    server.on_stop(move || a.borrow_mut().stop());

    use channel::*;
    for name in [REQUEST_SECRET, CLIENT_STATE, UPDATE_STATE, CREATE_GROUP, SET_GROUP, LEAVE_GROUP] {
        let a = app.clone();
        server.channel(name, move |player, data| a.borrow_mut().payload(name, player, data));
    }
    commands::add(server, &app);
    // after a reload everybody is there already
    let a = app.clone();
    server.on_start(move || a.borrow_mut().start());
    Ok(())
}

/// Someone on the server.
struct Member {
    player: Player,
    state: State,
    /// What the mod said when it asked for a key.
    version: Option<i32>,
    since: Duration,
    /// Got a key, but no packet came yet. `None` after a warning.
    waiting: Option<Duration>,
    payloads: Bucket,
    passwords: Bucket,
    /// Groups they may join without a password.
    invited: Vec<u128>,
}
struct Group {
    id: u128,
    name: String,
    password: Option<String>,
    permanent: bool,
    kind: GroupType,
}
/// Someone an operator has silenced.
#[data]
struct Mute {
    name: String,
    /// Unix time; `None` means for good.
    until: Option<u64>,
}
/// Who wants to know how a test went; `None` is the console.
type Asker = Option<Player>;

pub struct App {
    config: Config,
    worker: WorkerHandle,
    /// Where the port is open.
    address: Option<String>,
    members: BTreeMap<u128, Member>,
    groups: Vec<Group>,
    mutes: BTreeMap<String, Mute>,
    /// What the worker was told last.
    told: Vec<Person>,
    tests: HashMap<u32, Asker>,
    next_test: u32,
    asked_for_counts: Vec<Asker>,
}

fn id_of(p: Player) -> u128 {
    u128::from_str_radix(&p.uuid(), 16).unwrap_or_default()
}
fn new_id() -> u128 {
    u128::from_be_bytes(random_bytes())
}
fn tell(who: Asker, text: impl std::fmt::Display) {
    match who {
        Some(p) => p.message(text),
        None => log!("{text}"),
    }
}

impl App {
    fn new(config: Config, worker: WorkerHandle) -> Self {
        let mut groups: Vec<Group> = vec![];
        for g in &config.permanent_groups {
            let password = Some(g.password.clone()).filter(|p| !p.is_empty());
            if !wire::is_group_name(&g.name) || password.as_ref().is_some_and(|p| !wire::is_password(p)) {
                warn!("The permanent group {:?} in config.toml is left out: a name has 1 to 24 letters, a password up to 256", g.name);
            } else if groups.iter().any(|o| o.name == g.name) {
                warn!("There are two permanent groups with the name {:?} in config.toml", g.name);
            } else {
                groups.push(Group { id: new_id(), name: g.name.clone(), password, permanent: true, kind: g.kind });
            }
        }
        let mutes = load("mutes").unwrap_or_default();
        let (members, told, tests) = (BTreeMap::new(), vec![], HashMap::new());
        Self { config, worker, address: None, members, groups, mutes, told, tests, next_test: 0, asked_for_counts: vec![] }
    }

    // ---- coming and going ----

    /// Everybody who is online when the plugin starts. The mod asks for a key only when a player joins, so we remember
    /// across a reload who has it.
    fn start(&mut self) {
        let known: BTreeMap<String, i32> = load("clients").unwrap_or_default();
        delete("clients");
        for p in players() {
            self.joined(p);
            if let Some(v) = known.get(&p.uuid()).filter(|_| p.has_channel(channel::SECRET)) {
                self.begin(p, *v);
            }
        }
    }
    fn stop(&mut self) {
        let clients: BTreeMap<String, i32> = self.members.values().filter_map(|m| Some((m.player.uuid(), m.version?))).collect();
        if !clients.is_empty() {
            save("clients", &clients);
        }
        // the clients keep what they know, and the groups are gone
        for g in &self.groups {
            self.send_all(channel::REMOVE_GROUP, &PacketWriter::new().uuid(g.id).finish());
        }
        for m in self.members.values().filter(|m| m.state.group.is_some()) {
            m.send(channel::JOINED_GROUP, &wire::joined_group(None, false));
        }
    }
    fn joined(&mut self, player: Player) {
        let uuid = id_of(player);
        if self.members.get(&uuid).is_some_and(|m| m.player == player) {
            return; // someone who was faster than the start of the plugin
        }
        let mut m = Member {
            player,
            state: State { uuid, name: player.name(), ..State::default() },
            version: None,
            since: clock(),
            waiting: None,
            payloads: Bucket::new(PAYLOADS.0, PAYLOADS.1),
            passwords: Bucket::new(WRONG_PASSWORDS.0, WRONG_PASSWORDS.1),
            invited: vec![],
        };
        (m.state.force_muted, m.state.force_disabled) = self.forced(player);
        self.members.insert(uuid, m);
        self.show(uuid);
    }
    fn left(&mut self, player: Player) {
        let uuid = id_of(player);
        // someone who logs in again replaces themself
        if self.members.get(&uuid).is_none_or(|m| m.player != player) {
            return;
        }
        self.members.remove(&uuid);
        self.order(&Order::Remove(uuid));
        let (id, gone) = (PacketWriter::new().uuid(uuid).finish(), State { uuid, name: player.name(), ..State::default() });
        for m in self.members.values() {
            match m.version {
                // knows only that someone isn't connected
                Some(OLDEST) => m.send(channel::OLD_STATE, &gone.write(PacketWriter::new(), OLDEST).finish()),
                Some(_) => m.send(channel::REMOVE_STATE, &id),
                None => {}
            }
        }
        self.clean_groups();
    }
    /// The client said that it has the mod.
    fn begin(&mut self, player: Player, version: i32) {
        let uuid = id_of(player);
        let fits = matches!(version, OLDER | VERSION) || version == OLDEST && self.config.backwards_compatibility;
        let Some(m) = self.members.get_mut(&uuid) else { return };
        if m.version.is_some() {
            return; // once is enough
        }
        if !fits {
            let (theirs, good) = (mod_version(version), self.good_versions());
            log!("{player} can't use the voice chat: they have {MOD_NAME} {theirs} (protocol {version}), but need {good}");
            // the mod knows this text in the language of the player
            let text = "Your version of the voice chat doesn't work on this server. Please install version %s of %s.";
            player.message(translated("message.voicechat.incompatible_version", text).arg(format!("&l{good}")).arg(format!("&l{MOD_NAME}")));
            if version == OLDEST {
                log!("Version {theirs} is let in only with backwards_compatibility = true in config.toml. Read the comment there first.");
                player.message(format!(
                    "&7You have {theirs}. Its encryption is weak, so the owner of the server has to allow it. \
                     Minecraft 1.21.2, 1.21.3 and 1.21.6 have no newer one: take another version of Minecraft, or ask the owner."
                ));
            }
            return;
        }
        m.version = Some(version);
        let m = &self.members[&uuid];
        let all = self.members.values().map(|m| &m.state).collect::<Vec<_>>();
        m.send(if version == OLDEST { channel::OLD_STATES } else { channel::STATES }, &wire::states(all.into_iter(), version));
        self.groups.iter().for_each(|g| m.send(channel::ADD_GROUP, &g.write()));
        self.send_secret(uuid);
    }
    /// Those that can connect.
    fn good_versions(&self) -> &'static str {
        if self.config.backwards_compatibility { "2.5.x, 2.6.x or 2.7.x" } else { "2.6.x or 2.7.x" }
    }
    /// Gives someone a new key, with which they can connect.
    fn send_secret(&mut self, uuid: u128) {
        if self.address.is_none() {
            return; // later, when the port is open
        }
        let Some((m, version)) = self.members.get_mut(&uuid).and_then(|m| m.version.map(|v| (m, v))) else { return };
        let (key, connection) = (random_bytes(), new_id());
        m.waiting = Some(clock());
        m.send(channel::SECRET, &self.config.secret(key, connection, uuid, version));
        self.order(&Order::Add { player: uuid, connection, key, version });
        self.told.clear(); // so that the worker is told about them, too
    }

    // ---- the worker ----

    fn order(&self, o: &Order) {
        // fails only when the worker is gone, which is in the log already
        let _ = self.worker.send(o);
    }
    fn news(&mut self, news: News) {
        match news {
            News::Open(address) => {
                log!("Voices go over UDP {address}. That port must be open for UDP in the firewall and the router.");
                self.config.port = address.port(); // 0 in the settings means any
                self.address = Some(address.to_string());
                self.all_secrets();
            }
            News::Failed(why) => error!("There is no voice chat, because the port could not be opened: {why}"),
            News::Connected(uuid) => {
                let Some(m) = self.members.get_mut(&uuid) else { return };
                (m.waiting, m.state.connected) = (None, true);
                log!("{} is connected to the voice chat", m.state.name);
                self.show(uuid);
            }
            News::TimedOut(uuid) => {
                self.end_tests(uuid);
                let Some(m) = self.members.get_mut(&uuid) else { return };
                m.state.connected = false;
                log!("{} lost the connection to the voice chat and is connected anew", m.state.name);
                self.show(uuid);
                self.send_secret(uuid);
            }
            News::Flood(uuid) => {
                let name = self.members.get(&uuid).map_or("Someone", |m| &m.state.name);
                warn!("{name} sends far too many voice packets. The rest is ignored.");
            }
            News::TooSlow => warn!(
                "More people talk near each other than this computer can keep up with. Some of what they say is left out. \
                 Lower max_voice_distance in config.toml if that happens often."
            ),
            News::Tested { player, id, sent, received, ms } => {
                let Some(asker) = self.tests.remove(&id) else { return };
                let name = self.members.get(&player).map_or("They", |m| &m.state.name);
                match (sent, received) {
                    (0, _) => tell(asker, format!("&c{name} is not connected to the voice chat")),
                    (_, 0) => tell(asker, format!("&c{name} answered none of {sent} packets")),
                    _ => tell(asker, format!("&a{name}: {ms:.1} ms there and back, {received} of {sent} packets came back")),
                }
            }
            News::Counts(c) => {
                for who in std::mem::take(&mut self.asked_for_counts) {
                    self.status(who, &c);
                }
            }
        }
    }
    /// It knows nothing any more, so everybody starts again.
    fn worker_restarted(&mut self) {
        self.address = None;
        for uuid in self.members.keys().copied().collect::<Vec<_>>() {
            self.end_tests(uuid);
            if let Some(m) = self.members.get_mut(&uuid).filter(|m| m.state.connected) {
                m.state.connected = false;
                self.show(uuid);
            }
        }
    }
    fn all_secrets(&mut self) {
        self.members.keys().copied().collect::<Vec<_>>().into_iter().for_each(|m| self.send_secret(m));
    }
    fn end_tests(&mut self, uuid: u128) {
        // rare enough to end all of them
        let name = self.members.get(&uuid).map_or("Someone", |m| &m.state.name);
        self.tests.drain().for_each(|(_, asker)| tell(asker, format!("&c{name} lost the connection to the voice chat, please test again")));
    }

    fn tick(&mut self, tick: u64) {
        // rights can change at any time
        if tick.is_multiple_of(10) {
            self.check_rights();
        }
        if tick.is_multiple_of(20) {
            self.watch_the_waiting();
        }
        let people = self.members.values().filter(|m| m.waiting.is_some() || m.state.connected).map(|m| self.person(m)).collect::<Vec<_>>();
        if people != self.told {
            self.told.clone_from(&people);
            self.order(&Order::People(people));
        }
    }
    fn person(&self, m: &Member) -> Person {
        let at = m.player.location();
        let spectator = m.player.gamemode() == GameMode::Spectator;
        let watching = (spectator && self.config.spectator_player_possession).then(|| m.player.spectating()?.as_player());
        let group = m.state.group.and_then(|id| self.groups.iter().find(|g| g.id == id));
        Person {
            player: m.state.uuid,
            world: at.world,
            pos: at.pos,
            eye: if spectator { m.player.eye_position() } else { at.pos },
            spectator,
            watching: watching.flatten().map(id_of),
            may_speak: !m.state.force_muted,
            hears: !m.state.disabled && !m.state.force_disabled,
            group: group.map(|g| (g.id, g.kind)),
        }
    }
    fn watch_the_waiting(&mut self) {
        let (now, port, good) = (clock(), self.config.port, self.good_versions());
        for m in self.members.values_mut() {
            if m.waiting.is_some_and(|w| now.saturating_sub(w) > NO_UDP) {
                m.waiting = None;
                let name = &m.state.name;
                warn!("{name} has the mod, but no voice packets of theirs arrive. Is UDP port {port} open in the firewall and the router?");
            }
            let time = Duration::from_secs(self.config.login_timeout.into());
            if self.config.force_voice_chat && m.version.is_none() && now.saturating_sub(m.since) > time {
                m.player.kick(format!("You need the mod {MOD_NAME} {good} to play here"));
            }
        }
        if self.mutes.values().any(|m| m.until.is_some_and(|t| t <= unix_time())) {
            self.mutes.retain(|_, m| m.until.is_none_or(|t| t > unix_time()));
            save("mutes", &self.mutes);
        }
    }

    // ---- states and rights ----

    /// Tells all clients about a changed state.
    fn show(&self, uuid: u128) {
        let Some(m) = self.members.get(&uuid) else { return };
        for to in self.members.values() {
            if let Some(v) = to.version {
                to.send(if v == OLDEST { channel::OLD_STATE } else { channel::STATE }, &m.state.write(PacketWriter::new(), v).finish());
            }
        }
    }
    fn send_all(&self, channel: &str, data: &[u8]) {
        self.members.values().filter(|m| m.version.is_some()).for_each(|m| m.send(channel, data));
    }
    /// Not allowed to speak, not allowed to listen.
    fn forced(&self, p: Player) -> (bool, bool) {
        let c = &self.config;
        let muted = self.mutes.contains_key(&p.uuid()) || !c.everyone_may_speak && !p.has_permission(SPEAK);
        (muted, !c.everyone_may_listen && !p.has_permission(LISTEN))
    }
    fn check_rights(&mut self) {
        let mut changed = vec![];
        let now: Vec<_> = self.members.iter().map(|(id, m)| (*id, self.forced(m.player))).collect();
        for (uuid, (muted, disabled)) in now {
            let Some(m) = self.members.get_mut(&uuid) else { continue };
            if (m.state.force_muted, m.state.force_disabled) != (muted, disabled) {
                (m.state.force_muted, m.state.force_disabled) = (muted, disabled);
                changed.push(uuid);
            }
        }
        changed.into_iter().for_each(|c| self.show(c));
    }

    // ---- what clients want ----

    fn payload(&mut self, name: &str, player: Player, data: &[u8]) {
        self.joined(player); // usually long ago
        let uuid = id_of(player);
        let Some(m) = self.members.get_mut(&uuid) else { return };
        if !m.payloads.take(clock()) {
            log!("{player} was kicked for sending too many voice chat payloads");
            return player.kick(translated("disconnect.exceeded_packet_rate", "Kicked for exceeding packet rate limit"));
        }
        let version = m.version;
        let done = match version {
            _ if name == channel::REQUEST_SECRET => wire::read_version(data).map(|v| self.begin(player, v)),
            // those with another version have been told
            None => Ok(()),
            Some(v) => self.wish(name, player, v, data),
        };
        if let Err(e) = done {
            log!("{player} was kicked for a wrong payload on {name}: {}", e.message());
            player.kick("Your voice chat sent something this server doesn't understand");
        }
    }

    fn wish(&mut self, name: &str, player: Player, version: i32, data: &[u8]) -> Result {
        let uuid = id_of(player);
        match name {
            channel::CLIENT_STATE | channel::UPDATE_STATE => {
                let new = wire::read_client_state(data, version)?;
                let Some(m) = self.members.get_mut(&uuid) else { return Ok(()) };
                if new != (m.state.muted, m.state.disabled) {
                    (m.state.muted, m.state.disabled) = new;
                    self.show(uuid);
                }
            }
            channel::CREATE_GROUP => {
                let (name, password, kind) = wire::read_create_group(data)?;
                if self.groups_allowed(player) && wire::is_group_name(&name) && password.as_ref().is_none_or(|p| wire::is_password(p)) {
                    let g = Group { id: new_id(), name, password, permanent: false, kind };
                    self.send_all(channel::ADD_GROUP, &g.write());
                    let id = g.id;
                    self.groups.push(g);
                    self.enter(uuid, id);
                }
            }
            channel::SET_GROUP => {
                let (id, password) = wire::read_set_group(data)?;
                if self.groups_allowed(player) {
                    // a wrong password has an answer of its own, and a group that is gone needs none
                    let _ = self.join(uuid, id, password.as_deref());
                }
            }
            channel::LEAVE_GROUP => drop(self.leave(uuid)),
            _ => {}
        }
        Ok(())
    }

    // ---- groups ----

    fn groups_allowed(&self, p: Player) -> bool {
        let may = self.config.everyone_may_use_groups || p.has_permission(GROUPS);
        if self.config.enable_groups && !may {
            p.action_bar(translated("message.voicechat.no_group_permission", "You may not use voice chat groups"));
        }
        self.config.enable_groups && may
    }
    /// Puts someone into a group, if they know the password or are invited.
    fn join(&mut self, uuid: u128, id: u128, password: Option<&str>) -> Result {
        let Some(m) = self.members.get_mut(&uuid) else { return Ok(()) };
        let group = self.groups.iter().find(|g| g.id == id).ok_or("There is no such group")?;
        if m.state.group == Some(id) {
            return Ok(());
        }
        let known = group.password.is_none() || m.invited.contains(&id);
        // right or wrong, after many attempts there is a break
        if !known && (!m.passwords.take(clock()) || group.password.as_deref() != password) {
            m.send(channel::JOINED_GROUP, &wire::joined_group(None, true));
            return Err("That is not the password of this group".into());
        }
        self.enter(uuid, id);
        Ok(())
    }
    fn enter(&mut self, uuid: u128, id: u128) {
        let Some(m) = self.members.get_mut(&uuid) else { return };
        m.invited.retain(|i| *i != id);
        m.state.group = Some(id);
        self.show(uuid);
        self.members[&uuid].send(channel::JOINED_GROUP, &wire::joined_group(Some(id), false));
        self.clean_groups();
    }
    fn leave(&mut self, uuid: u128) -> bool {
        let Some(m) = self.members.get_mut(&uuid).filter(|m| m.state.group.is_some()) else { return false };
        m.state.group = None;
        self.show(uuid);
        self.members[&uuid].send(channel::JOINED_GROUP, &wire::joined_group(None, false));
        self.clean_groups();
        true
    }
    /// Removes groups without members.
    fn clean_groups(&mut self) {
        let used = |g: &Group| g.permanent || self.members.values().any(|m| m.state.group == Some(g.id));
        let (keep, gone) = std::mem::take(&mut self.groups).into_iter().partition(used);
        self.groups = keep;
        for g in gone {
            self.members.values_mut().for_each(|m| m.invited.retain(|i| *i != g.id));
            self.send_all(channel::REMOVE_GROUP, &PacketWriter::new().uuid(g.id).finish());
        }
    }
}

impl Member {
    fn send(&self, channel: &str, data: &[u8]) {
        self.player.send_payload(channel, data);
    }
}
impl Group {
    fn write(&self) -> Vec<u8> {
        let w = PacketWriter::new().uuid(self.id).string(&self.name).bool(self.password.is_some()).bool(self.permanent);
        w.bool(false).i16(self.kind as i16).finish()
    }
}
