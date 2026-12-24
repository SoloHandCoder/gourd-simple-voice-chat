//! Who hears whom.
use crate::wire::GroupType;
use gourd_plugin::*;

/// What matters about a player for hearing and being heard. The game sends it every tick when something changed.
#[data]
#[derive(Copy)]
pub struct Person {
    pub player: u128,
    pub world: World,
    pub pos: Pos,
    /// Where a voice comes from if there is nobody to be seen.
    pub eye: Pos,
    pub spectator: bool,
    /// The player a spectator looks through, if they may talk to them.
    pub watching: Option<u128>,
    pub may_speak: bool,
    pub hears: bool,
    pub group: Option<(u128, GroupType)>,
}

/// In which form a voice reaches someone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    /// Equally loud everywhere.
    Group,
    /// From the player.
    Player,
    /// From a place, because the listener can't see the speaker.
    Place,
}

/// Does `ear` hear `mouth`, whose voice reaches `distance` blocks far?
pub fn hears(ear: &Person, mouth: &Person, distance: f64, spectators_talk: bool) -> Option<Sound> {
    if !ear.hears || !mouth.may_speak || ear.player == mouth.player {
        return None;
    }
    if mouth.group.is_some() && ear.group.map(|g| g.0) == mouth.group.map(|g| g.0) {
        return Some(Sound::Group);
    }
    if mouth.group.is_some_and(|g| g.1 != GroupType::Open) {
        return None;
    }
    if mouth.spectator && mouth.watching.is_some() {
        return (mouth.watching == Some(ear.player)).then_some(Sound::Group);
    }
    if ear.group.is_some_and(|g| g.1 == GroupType::Isolated) {
        return None;
    }
    // clients play one block more than the distance, because they measure from other points
    let (d, far) = (ear.pos - mouth.pos, distance + 1.0);
    let near = d.x * d.x + d.y * d.y + d.z * d.z <= far * far;
    if ear.world != mouth.world || !near {
        return None;
    }
    match (mouth.spectator, spectators_talk) {
        (false, _) => Some(Sound::Player),
        (true, true) => Some(Sound::Place),
        // normal clients can't see spectators and wouldn't play it, changed ones shouldn't get it
        (true, false) => ear.spectator.then_some(Sound::Player),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(player: u128, x: f64) -> Person {
        let pos = Pos::new(x, 64.0, 0.0);
        let (eye, world) = (Pos::new(x, 65.6, 0.0), overworld());
        Person { player, world, pos, eye, spectator: false, watching: None, may_speak: true, hears: true, group: None }
    }
    fn go(ear: Person, mouth: Person) -> Option<Sound> {
        hears(&ear, &mouth, 48.0, false)
    }

    #[test]
    fn distance_and_worlds() {
        let me = at(1, 0.0);
        assert_eq!(go(at(2, 48.9), me), Some(Sound::Player));
        assert_eq!(go(at(2, 49.1), me), None);
        assert_eq!(hears(&at(2, 25.5), &me, 24.0, false), None, "a whisper");
        assert_eq!(go(me, me), None, "oneself");
        assert_eq!(go(Person { world: nether(), ..at(2, 1.0) }, me), None);
        assert_eq!(go(Person { hears: false, ..at(2, 1.0) }, me), None);
        assert_eq!(go(at(2, 1.0), Person { may_speak: false, ..me }), None);
        assert_eq!(go(Person { pos: Pos::new(f64::NAN, 0.0, 0.0), ..at(2, 1.0) }, me).is_some(), false, "nowhere");
    }
    #[test]
    fn groups() {
        use GroupType::*;
        let member = |p: Person, id, kind| Person { group: Some((id, kind)), ..p };
        let far = Person { world: the_end(), ..at(2, 9999.0) };
        // (how far apart they are, their groups) -> what is heard
        for kind in [Normal, Open, Isolated] {
            assert_eq!(go(member(far, 7, kind), member(at(1, 0.0), 7, kind)), Some(Sound::Group));
            assert_eq!(go(member(at(2, 1.0), 7, kind), member(at(1, 0.0), 7, kind)), Some(Sound::Group));
            let outside = (kind == Open).then_some(Sound::Player);
            assert_eq!(go(at(2, 1.0), member(at(1, 0.0), 7, kind)), outside);
            assert_eq!(go(member(at(2, 1.0), 8, Normal), member(at(1, 0.0), 7, kind)), outside);
            assert_eq!(go(member(at(2, 1.0), 8, Isolated), member(at(1, 0.0), 7, kind)), None);
            assert_eq!(go(far, member(at(1, 0.0), 7, kind)), None);
            // members of all but isolated groups hear others
            assert_eq!(go(member(at(2, 1.0), 7, kind), at(1, 0.0)), (kind != Isolated).then_some(Sound::Player));
        }
    }
    #[test]
    fn spectators() {
        let ghost = Person { spectator: true, ..at(1, 0.0) };
        let other = Person { spectator: true, ..at(3, 1.0) };
        assert_eq!((go(at(2, 1.0), ghost), go(other, ghost), go(ghost, at(2, 1.0))), (None, Some(Sound::Player), Some(Sound::Player)));
        assert_eq!(hears(&at(2, 1.0), &ghost, 48.0, true), Some(Sound::Place));
        assert_eq!(hears(&at(2, 99.0), &ghost, 48.0, true), None);
        let inside = Person { watching: Some(2), ..ghost };
        assert_eq!((go(at(2, 1.0), inside), go(other, inside), go(at(4, 1.0), inside)), (Some(Sound::Group), None, None));
        assert_eq!(go(Person { hears: false, ..at(2, 1.0) }, inside), None);
    }
}
