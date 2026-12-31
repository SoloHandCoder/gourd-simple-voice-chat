//! What the bytes mean, see `docs/PROTOCOL.md`.
use gourd_plugin::*;

/// The version of the protocol. Those before are for clients with an older mod; 19 was only used while 2.6.0 was being made.
pub const VERSION: i32 = 21;
pub const OLDER: i32 = 20;
/// Optional, because its encryption doesn't notice changes.
pub const OLDEST: i32 = 18;
pub const MOD_NAME: &str = "Simple Voice Chat";

/// What the mod calls itself where this version is spoken.
pub fn mod_version(version: i32) -> &'static str {
    match version {
        ..OLDEST => "before 2.5",
        OLDEST => "2.5.x",
        19 => "a test version of 2.6.0",
        OLDER => "2.6.x",
        VERSION => "2.7.x",
        _ => "after 2.7",
    }
}

/// Names of the channels.
pub mod channel {
    // from clients
    pub const REQUEST_SECRET: &str = "voicechat:request_secret";
    pub const CLIENT_STATE: &str = "voicechat:client_state";
    /// The same before version 21.
    pub const UPDATE_STATE: &str = "voicechat:update_state";
    pub const CREATE_GROUP: &str = "voicechat:create_group";
    pub const SET_GROUP: &str = "voicechat:set_group";
    pub const LEAVE_GROUP: &str = "voicechat:leave_group";
    // to clients
    pub const SECRET: &str = "voicechat:secret";
    pub const STATE: &str = "voicechat:state";
    pub const STATES: &str = "voicechat:states";
    pub const REMOVE_STATE: &str = "voicechat:remove_state";
    // the same two in version 18, which has none to remove one
    pub const OLD_STATE: &str = "voicechat:player_state";
    pub const OLD_STATES: &str = "voicechat:player_states";
    pub const ADD_GROUP: &str = "voicechat:add_group";
    pub const REMOVE_GROUP: &str = "voicechat:remove_group";
    pub const JOINED_GROUP: &str = "voicechat:joined_group";
}

/// Who hears whom in a group.
#[data]
#[derive(Copy, Default)]
#[serde(rename_all = "lowercase")]
pub enum GroupType {
    /// Members hear others nearby, but only the group hears them.
    #[default]
    Normal,
    /// Others nearby hear them, too.
    Open,
    /// Members hear only the group.
    Isolated,
}
impl GroupType {
    pub fn from_number(n: i16) -> Self {
        match n {
            1 => Self::Open,
            2 => Self::Isolated,
            _ => Self::Normal,
        }
    }
}

/// How somebody looks to others.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub uuid: u128,
    pub name: String,
    pub muted: bool,
    pub force_muted: bool,
    /// Doesn't want to hear anything.
    pub disabled: bool,
    pub force_disabled: bool,
    pub connected: bool,
    pub group: Option<u128>,
}
impl State {
    pub fn write(&self, w: PacketWriter, version: i32) -> PacketWriter {
        if version < VERSION {
            let w = w.bool(self.disabled || self.force_disabled).bool(!self.connected).uuid(self.uuid).string(&self.name);
            return optional(w, self.group);
        }
        let flags = [self.muted, self.force_muted, self.disabled, self.force_disabled, !self.connected, self.group.is_some()];
        let flags = flags.iter().enumerate().map(|(i, on)| (*on as u8) << i).sum();
        let w = w.u8(flags).uuid(self.uuid).string(&self.name);
        self.group.into_iter().fold(w, PacketWriter::uuid)
    }
}
fn optional(w: PacketWriter, id: Option<u128>) -> PacketWriter {
    id.into_iter().fold(w.bool(id.is_some()), PacketWriter::uuid)
}
pub fn states<'a>(all: impl ExactSizeIterator<Item = &'a State>, version: i32) -> Vec<u8> {
    let w = PacketWriter::new().i32(all.len() as i32);
    all.fold(w, |w, s| s.write(w, version)).finish()
}
pub fn joined_group(group: Option<u128>, wrong_password: bool) -> Vec<u8> {
    optional(PacketWriter::new(), group).bool(wrong_password).finish()
}

/// The end of a payload. Whatever comes after what we know is a mistake, or an attempt at something.
fn end<T>(r: PacketReader, value: T) -> Result<T> {
    if r.rest().is_empty() { Ok(value) } else { Err("the payload is too long".into()) }
}
fn password(r: &mut PacketReader) -> Result<Option<String>> {
    Ok(if r.bool()? { Some(short(r.string()?, 256)?) } else { None })
}
fn short(s: &str, max: usize) -> Result<String> {
    if s.encode_utf16().count() > max { Err("a text is too long".into()) } else { Ok(s.into()) }
}
pub fn read_version(data: &[u8]) -> Result<i32> {
    let mut r = PacketReader::new(data);
    let v = r.i32()?;
    end(r, v)
}
/// Muted and disabled.
pub fn read_client_state(data: &[u8], version: i32) -> Result<(bool, bool)> {
    let mut r = PacketReader::new(data);
    let v = (version == VERSION && r.bool()?, r.bool()?);
    end(r, v)
}
pub fn read_create_group(data: &[u8]) -> Result<(String, Option<String>, GroupType)> {
    let mut r = PacketReader::new(data);
    let v = (short(r.string()?, 24)?, password(&mut r)?, GroupType::from_number(r.i16()?));
    end(r, v)
}
pub fn read_set_group(data: &[u8]) -> Result<(u128, Option<String>)> {
    let mut r = PacketReader::new(data);
    let v = (r.uuid()?, password(&mut r)?);
    end(r, v)
}

/// Letters that can't be seen, change the direction of writing or mean something special to clients.
fn odd(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{AD}' | '\u{600}'..='\u{605}' | '\u{61C}' | '\u{6DD}' | '\u{70F}' | '\u{180E}' | '\u{200B}'..='\u{200F}'
            | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{E000}'..='\u{F8FF}' | '\u{FEFF}' | '\u{FFF0}'..='\u{FFFB}'
            | '\u{FFFE}'..='\u{FFFF}' | '\u{E0000}'..)
}
pub fn is_group_name(s: &str) -> bool {
    !s.is_empty() && s.encode_utf16().count() <= 24 && !s.starts_with(char::is_whitespace) && !s.contains(odd)
}
pub fn is_password(s: &str) -> bool {
    !s.is_empty() && s.encode_utf16().count() <= 256 && !s.contains(odd)
}

/// Types of messages over UDP.
pub mod udp {
    pub const MIC: u8 = 1;
    pub const PLAYER: u8 = 2;
    pub const GROUP: u8 = 3;
    pub const PLACE: u8 = 4;
    pub const AUTHENTICATE: u8 = 5;
    pub const AUTHENTICATED: u8 = 6;
    pub const PING: u8 = 7;
    pub const KEEP_ALIVE: u8 = 8;
    pub const CHECK: u8 = 9;
    pub const CHECKED: u8 = 10;
    /// First byte of every packet.
    pub const MAGIC: u8 = 255;
    /// Instead of a connection, for tools that want to know whether a server answers.
    pub const TOOL_PING: u128 = 0x58bc9ae9_c7a8_45e4_a11c_efbb67199425;
    /// The most a sealed message has.
    pub const MAX_SEALED: usize = 2048;
    pub const MAX_AUDIO: usize = 1275;
}

/// What a microphone sent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mic<'a> {
    /// Empty when someone stops talking.
    pub audio: &'a [u8],
    pub number: i64,
    pub whispering: bool,
}
impl<'a> Mic<'a> {
    pub fn read(r: &mut PacketReader<'a>) -> Result<Self> {
        Ok(Self { audio: r.byte_array()?, number: r.i64()?, whispering: r.bool()? })
    }
    fn begin(&self, kind: u8, speaker: u128) -> PacketWriter {
        // every speaker is a channel of their own
        PacketWriter::new().u8(kind).uuid(speaker).uuid(speaker)
    }
    /// The same volume everywhere.
    pub fn to_group(self, speaker: u128) -> Vec<u8> {
        self.begin(udp::GROUP, speaker).byte_array(self.audio).i64(self.number).u8(0).finish()
    }
    /// It comes from the speaker, whom the listener's client has to see.
    pub fn near_player(self, speaker: u128, distance: f32) -> Vec<u8> {
        let w = self.begin(udp::PLAYER, speaker).byte_array(self.audio).i64(self.number);
        w.f32(distance).u8(self.whispering as u8).finish()
    }
    /// It comes from a place, where there needn't be anyone to see.
    pub fn at_place(self, speaker: u128, at: Pos, distance: f32) -> Vec<u8> {
        let w = self.begin(udp::PLACE, speaker).f64(at.x).f64(at.y).f64(at.z);
        w.byte_array(self.audio).i64(self.number).f32(distance).u8(0).finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        for good in ["a", "Bob's group", "Grüße 🎤", "&cred", "123456789012345678901234"] {
            assert!(is_group_name(good), "{good}");
        }
        for bad in ["", " a", "a\nb", "a\u{E000}b", "a\u{202E}b", "1234567890123456789012345", "\u{3000}x", "a\u{200B}"] {
            assert!(!is_group_name(bad), "{bad:?}");
        }
        assert!(is_password(" x ") && !is_password("") && !is_password("a\0"));
    }
    #[test]
    fn payloads_are_read_exactly() {
        assert_eq!(read_version(&[0, 0, 0, 21]).unwrap(), 21);
        assert!(read_version(&[0, 0, 21]).is_err() && read_version(&[0, 0, 0, 21, 0]).is_err());
        assert_eq!(read_client_state(&[1, 0], VERSION).unwrap(), (true, false));
        assert_eq!(read_client_state(&[1], OLDER).unwrap(), (false, true));
        assert_eq!(read_client_state(&[1], OLDEST).unwrap(), (false, true));
        let group = PacketWriter::new().string("Hi").bool(true).string("pw").i16(2).finish();
        assert_eq!(read_create_group(&group).unwrap(), ("Hi".into(), Some("pw".into()), GroupType::Isolated));
        for cut in 0..group.len() {
            assert!(read_create_group(&group[..cut]).is_err());
        }
        // a length that isn't there
        assert!(read_create_group(&[255, 255, 255, 255, 7]).is_err() && read_create_group(&[255; 9]).is_err());
        let long = PacketWriter::new().string(&"x".repeat(25)).bool(false).i16(0).finish();
        assert!(read_create_group(&long).is_err());
    }
    #[test]
    fn states_of_all_versions() {
        let s = State { uuid: 5, name: "Al".into(), muted: true, force_disabled: true, group: Some(9), ..State::default() };
        let id = |n: u8| [vec![0; 15], vec![n]].concat();
        assert_eq!(s.write(PacketWriter::new(), VERSION).finish(), [vec![1 | 8 | 16 | 32], id(5), vec![2, b'A', b'l'], id(9)].concat());
        for old in [OLDEST, OLDER] {
            assert_eq!(s.write(PacketWriter::new(), old).finish(), [vec![1, 1], id(5), vec![2, b'A', b'l', 1], id(9)].concat());
        }
    }
}
