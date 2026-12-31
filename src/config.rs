//! `plugins/<name>/config.toml`. The names are those of the mod's own server settings, so that they can be copied.
use crate::wire::{GroupType, OLDEST, VERSION};
use gourd_plugin::*;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// What the voices should sound like. The number is sent to clients.
#[data]
#[derive(Copy, Default)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Codec {
    #[default]
    Voip,
    Audio,
    RestrictedLowdelay,
}
/// A group that is always there.
#[data]
pub struct Permanent {
    pub name: String,
    #[serde(default)]
    pub password: String,
    #[serde(default, rename = "type")]
    pub kind: GroupType,
}

config! {
    pub struct Config {
        /// The UDP port for voices. Open it in your router and firewall, for UDP and not TCP. If you change it, also change it in
        /// gourd.toml: listen = ["udp:24454"]
        pub port: u16 = 24454,
        /// The address of this computer the port is opened on. "" means the same as the game, "*" means all.
        pub bind_address: String = "",
        /// Where players find the voice port, if not at the address of the game. An address, an address with a port such as
        /// "voice.example.com:24454", or only a port. Leave it empty unless a proxy or tunnel is in between.
        pub voice_host: String = "",
        /// How many blocks away voices can be heard. They get quieter evenly on the way.
        pub max_voice_distance: f64 = 48.0,
        /// The same for whispering.
        pub whisper_distance: f64 = 24.0,
        /// How voices are packed: "VOIP" is best for speech, "AUDIO" for music, "RESTRICTED_LOWDELAY" has a little less delay.
        pub codec: Codec = Codec::Voip,
        /// The largest audio packet in bytes, 512 to 2048. Lower it only if packets get lost on the way.
        pub mtu_size: i32 = 1275,
        /// Milliseconds between two signs of life, at least 1000. After ten without an answer a player is connected anew.
        pub keep_alive: u64 = 1000,

        /// May players make groups, whose members hear each other everywhere?
        pub enable_groups: bool = true,
        /// Groups that are always there. type is "normal", "open" (others nearby hear members, too) or "isolated" (members hear
        /// only the group). Example: [{ name = "Lobby", type = "open" }, { name = "Team", password = "secret" }]
        pub permanent_groups: Vec<Permanent>,

        /// May everybody speak? If false, only operators and players with the permission "voicechat.speak".
        pub everyone_may_speak: bool = true,
        /// May everybody hear others? If false, only those with the permission "voicechat.listen".
        pub everyone_may_listen: bool = true,
        /// May everybody use groups? If false, only those with the permission "voicechat.groups".
        pub everyone_may_use_groups: bool = true,
        /// May players record what they hear with the mod? Other programs can't be stopped by this.
        pub allow_recording: bool = true,

        /// Do others hear spectators? If false, only other spectators hear them.
        pub spectator_interaction: bool = false,
        /// Can a spectator who looks through the eyes of a player talk to that player?
        pub spectator_player_possession: bool = false,

        /// Only let in players who have the mod.
        pub force_voice_chat: bool = false,
        /// How many seconds the mod has to say that it is there, if force_voice_chat is true.
        pub login_timeout: u32 = 10,

        /// Versions 2.6.x and 2.7.x of the mod always work. If true, 2.5.x does, too. Its encryption is weaker: nobody can simply
        /// listen in, but somebody who controls the line of such a player, for example a strange Wi-Fi, could disturb what they
        /// say, and with a lot of effort find out what they hear, also from others. Only Minecraft 1.21.2, 1.21.3 and 1.21.6 have
        /// no newer mod.
        pub backwards_compatibility: bool = false,
        /// Answer tools that ask whether the voice port can be reached.
        pub allow_pings: bool = true,
    }
}

impl Config {
    /// Puts numbers into the range that works, and tells the owner about it.
    pub fn check(mut self) -> Self {
        fn fit<T: PartialOrd + Copy + std::fmt::Display>(name: &str, v: &mut T, min: T, max: T) {
            // written so that NaN is wrong, too
            if !(*v >= min && *v <= max) {
                let new = if *v > max { max } else { min };
                warn!("{name} = {v} in config.toml doesn't work, it must be between {min} and {max}. Using {new}.");
                *v = new;
            }
        }
        fit("max_voice_distance", &mut self.max_voice_distance, 1.0, 1_000_000.0);
        fit("whisper_distance", &mut self.whisper_distance, 1.0, 1_000_000.0);
        fit("mtu_size", &mut self.mtu_size, 512, 2048);
        fit("keep_alive", &mut self.keep_alive, 1000, 60_000);
        fit("login_timeout", &mut self.login_timeout, 1, 600);
        self.voice_host = self.voice_host.trim().into();
        self
    }
    /// `None`: where the game listens.
    pub fn bind(&self) -> Result<Vec<IpAddr>> {
        Ok(match self.bind_address.trim() {
            "" => vec![],
            // some computers have no IPv6
            "*" => vec![Ipv6Addr::UNSPECIFIED.into(), Ipv4Addr::UNSPECIFIED.into()],
            a => vec![a.trim_matches(['[', ']']).parse().map_err(|_| format!("bind_address = {a:?} in config.toml is not an IP address"))?],
        })
    }
    /// What the client is told when it asks for its key.
    pub fn secret(&self, key: [u8; 16], connection: u128, player: u128, version: i32) -> Vec<u8> {
        let w = PacketWriter::new().bytes(&key);
        let w = if version < VERSION { w } else { w.uuid(connection) };
        let (mut port, mut host) = (self.port, self.voice_host.as_str());
        // that one doesn't know that the host can be only a port
        if let (OLDEST, Ok(p)) = (version, host.parse()) {
            (port, host) = (p, "");
        }
        let w = w.i32(port.into()).uuid(player).u8(self.codec as u8).i32(self.mtu_size).f64(self.max_voice_distance);
        w.i32(self.keep_alive as i32).bool(self.enable_groups).string(host).bool(self.allow_recording).finish()
    }
}
