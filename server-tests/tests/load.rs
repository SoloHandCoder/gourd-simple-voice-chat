//! How long voices take, and what many of them cost. Shows numbers with:
//! `cargo test --release --test load -- --nocapture --ignored`
use server_tests::*;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Computing time of all threads whose name begins so, in seconds: their own, and in the system for them.
fn cpu(thread: &str) -> [f64; 2] {
    let mut ticks = [0; 2];
    for t in std::fs::read_dir("/proc/self/task").into_iter().flatten().flatten() {
        let Ok(stat) = std::fs::read_to_string(t.path().join("stat")) else { continue };
        let Some((head, rest)) = stat.rsplit_once(") ") else { continue };
        if head.split_once('(').is_some_and(|(_, name)| name.starts_with(thread)) {
            let f: Vec<&str> = rest.split(' ').collect();
            (0..2).for_each(|i| ticks[i] += f[11 + i].parse::<u64>().unwrap());
        }
    }
    ticks.map(|t| t as f64 / 100.0)
}
fn threads() -> Vec<(String, [f64; 2])> {
    let names = std::fs::read_dir("/proc/self/task").into_iter().flatten().flatten();
    let mut names: Vec<String> = names.filter_map(|t| Some(std::fs::read_to_string(t.path().join("comm")).ok()?.trim().to_owned())).collect();
    names.sort();
    names.dedup();
    names.into_iter().map(|n| (n.clone(), cpu(&n))).collect()
}

#[test]
fn delay() {
    let h = host("");
    let mut a = Player::talker(&h, "Alice");
    let mut b = Player::talker(&h, "Bob");
    a.sync();
    let mut all = vec![];
    for _ in 0..200 {
        b.heard.clear();
        a.pump();
        let start = Instant::now();
        a.say(1);
        while b.heard.is_empty() {
            assert!(start.elapsed() < Duration::from_secs(20), "lost");
            b.pump();
        }
        all.push(b.heard[0].at - start);
        std::thread::sleep(Duration::from_millis(5));
    }
    all.sort();
    println!("delay: median {:?}, 95% under {:?}, worst {:?}", all[100], all[190], all[199]);
    // generous, because the computer may be busy; a wait for the next tick would be 25 ms on average
    assert!(all[100] < Duration::from_millis(10), "{:?}", all[100]);
}

#[test]
#[ignore = "takes long, and is only for its numbers"]
fn fifty_listeners() {
    for speakers in [5, 50] {
        measure(speakers);
    }
}
/// 50 people who all hear each other, and so many of them speak at the same time.
fn measure(speakers: usize) {
    const PEOPLE: usize = 50;
    const TIME: Duration = Duration::from_secs(10);
    let h = host_with("", |c| c.max_players = 100);
    let mut all: Vec<Player> = (0..PEOPLE).map(|i| Player::talker(&h, &format!("P{i}"))).collect();
    all.iter_mut().for_each(|p| {
        p.pump();
        p.heard.clear();
        p.udp.set_nonblocking(false).unwrap();
        p.udp.set_read_timeout(Some(Duration::from_millis(200))).unwrap();
    });
    let before = threads();
    let start = Instant::now();
    let (stop, heard) = (AtomicBool::new(false), AtomicU64::new(0));
    let ears: Vec<_> = all.iter().map(|p| p.udp.try_clone().unwrap()).collect();
    // when each packet was sent, and what the first player got when
    let (mut sent, first) = (vec![], Mutex::new(vec![]));
    let mut took = 0.0;
    std::thread::scope(|s| {
        for (i, udp) in ears.into_iter().enumerate() {
            let (stop, heard, first) = (&stop, &heard, &first);
            s.spawn(move || {
                let mut buf = [0; 4096];
                while !stop.load(Ordering::Relaxed) {
                    let Ok(n) = udp.recv(&mut buf) else { continue };
                    // voices are the only packets of this size
                    if n > 100 {
                        heard.fetch_add(1, Ordering::Relaxed);
                        if i == 0 {
                            first.lock().unwrap().push((Instant::now(), buf[..n].to_vec()));
                        }
                    }
                }
            });
        }
        // like real players, they don't all speak at the same moment
        let gap = Duration::from_millis(20) / speakers as u32;
        while start.elapsed() < TIME {
            let i = sent.len() % speakers;
            std::thread::sleep((start + gap * sent.len() as u32).saturating_duration_since(Instant::now()));
            sent.push(Instant::now());
            all[i].say(i as u8);
        }
        took = start.elapsed().as_secs_f64();
        std::thread::sleep(Duration::from_millis(500));
        stop.store(true, Ordering::Relaxed);
    });
    let wanted = sent.len() * (PEOPLE - 1);
    println!("{speakers} of {PEOPLE} speak: {} packets in {took:.1} s, heard {} of {wanted} times", sent.len(), heard.load(Ordering::Relaxed));
    let mut delays = vec![];
    for (at, packet) in first.into_inner().unwrap() {
        let p = &mut all[0];
        p.got_packet(&packet);
        if let Some(h) = p.heard.pop() {
            delays.push(at - sent[(h.number as usize - 1) * speakers + h.audio[1] as usize]);
        }
    }
    delays.sort();
    let at = |part: usize| delays[(delays.len() - 1) * part / 100];
    println!("delay: median {:?}, 99% under {:?}, worst {:?}", at(50), at(99), at(100));
    for (name, after) in threads() {
        let before = before.iter().find(|b| b.0 == name).map_or([0.0; 2], |b| b.1);
        let [own, system] = [0, 1].map(|i| (after[i] - before[i]) / took * 100.0);
        if own + system > 0.5 {
            println!("{name}: {:.0}% of a core, {system:.0}% of that in the system", own + system);
        }
    }
}
