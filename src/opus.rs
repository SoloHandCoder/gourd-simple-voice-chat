//! Looks at the outside of Opus packets (RFC 6716, section 3) without decoding them. Audio that isn't Opus would stop the
//! player of the listeners, so it isn't passed on.

/// The most samples at 48 kHz a client expects in a packet: 20 ms.
const MAX_SAMPLES: usize = 960;
/// The most bytes one frame can have.
const MAX_FRAME: usize = 1275;

/// Is this a well-formed Opus packet of at most 20 ms?
pub fn is_valid(packet: &[u8]) -> bool {
    let Some((&toc, rest)) = packet.split_first() else { return false };
    let config = toc >> 3;
    // Three families of modes, each with its own list of lengths
    let samples = match config {
        0..12 => [480, 960, 1920, 2880][config as usize % 4],
        12..16 => [480, 960][config as usize % 2],
        _ => [120, 240, 480, 960][config as usize % 4],
    };
    let (frames, fits) = match toc & 3 {
        0 => (1, rest.len() <= MAX_FRAME),
        1 => (2, rest.len() % 2 == 0 && rest.len() / 2 <= MAX_FRAME),
        2 => (2, length(rest).is_some_and(|(first, rest)| first <= rest.len() && rest.len() - first <= MAX_FRAME)),
        _ => match many(rest) {
            Some(n) => (n, true),
            None => return false,
        },
    };
    fits && frames * samples <= MAX_SAMPLES
}

/// The length of a frame, and what comes after it.
fn length(b: &[u8]) -> Option<(usize, &[u8])> {
    match *b {
        [n @ 0..252, ref rest @ ..] => Some((n as usize, rest)),
        [a, b, ref rest @ ..] => Some((a as usize + 4 * b as usize, rest)),
        _ => None,
    }
}

/// Packets that say themselves how many frames they have. Returns that number if the lengths fit together.
fn many(b: &[u8]) -> Option<usize> {
    let (&head, mut rest) = b.split_first()?;
    let (same_length, padded, frames) = (head & 128 == 0, head & 64 != 0, head as usize & 63);
    if frames == 0 {
        return None;
    }
    if padded {
        let mut padding = 0;
        loop {
            let (&n, r) = rest.split_first()?;
            rest = r;
            // 255 means 254 bytes, and that another number follows
            padding += n.min(254) as usize;
            if n < 255 {
                break;
            }
        }
        rest = rest.get(..rest.len().checked_sub(padding)?)?;
    }
    if same_length {
        return (rest.len() % frames == 0 && rest.len() / frames <= MAX_FRAME).then_some(frames);
    }
    let mut all = 0;
    for _ in 1..frames {
        let (n, r) = length(rest)?;
        (all, rest) = (all + n, r);
    }
    rest.len().checked_sub(all).filter(|last| *last <= MAX_FRAME).map(|_| frames)
}

#[cfg(test)]
mod tests {
    use super::is_valid;

    #[test]
    fn shapes() {
        let packet = |head: &[u8], body: usize| [head, &vec![7; body]].concat();
        // one frame of 20 ms: speech, both, music
        for config in [1, 5, 9, 13, 15, 19, 31] {
            assert!(is_valid(&packet(&[config << 3], 100)), "{config}");
            assert!(is_valid(&packet(&[config << 3], 1275)) && !is_valid(&packet(&[config << 3], 1276)));
        }
        // 40 and 60 ms are too long, 10 ms isn't
        assert!(!is_valid(&packet(&[2 << 3], 100)) && !is_valid(&packet(&[3 << 3], 100)) && is_valid(&packet(&[0], 100)));
        // two frames of the same length
        assert!(is_valid(&packet(&[1], 100)) && !is_valid(&packet(&[1], 101)) && !is_valid(&packet(&[1 << 3 | 1], 100)));
        // two frames, the first with a length
        assert!(is_valid(&packet(&[2, 40], 100)) && !is_valid(&packet(&[2, 101], 100)) && is_valid(&packet(&[2, 252, 1], 256)));
        assert!(!is_valid(&[2]) && !is_valid(&[2, 252]));
        // many frames of 2.5 ms
        let short = 16 << 3 | 3;
        assert!(is_valid(&packet(&[short, 8], 80)) && !is_valid(&packet(&[short, 9], 81)) && !is_valid(&packet(&[short, 8], 81)));
        assert!(!is_valid(&[short]) && !is_valid(&[short, 0]));
        // with padding
        assert!(is_valid(&packet(&[short, 64 | 2, 5], 25)) && !is_valid(&packet(&[short, 64 | 2, 50], 25)));
        assert!(!is_valid(&packet(&[short, 64 | 2, 255, 255], 0)));
        // with lengths
        assert!(is_valid(&packet(&[short, 128 | 2, 10], 25)) && !is_valid(&packet(&[short, 128 | 2, 30], 25)));
        assert!(!is_valid(b""));
    }
    #[test]
    fn never_panics() {
        let mut x = 1u32;
        for len in 0..2000 {
            let bytes: Vec<u8> = std::iter::repeat_with(|| {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (x >> 24) as u8
            })
            .take(len % 40)
            .collect();
            is_valid(&bytes);
        }
    }
}
