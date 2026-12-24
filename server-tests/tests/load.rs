//! How long voices take, and what many of them cost. Shows numbers with:
//! `cargo test --release --test load -- --nocapture --ignored`
use server_tests::*;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Computing time of all threads whose name begins so, in seconds.
fn cpu(thread: &str) -> f64 {
    let mut ticks = 0;
    for t in std::fs::read_dir("/proc/self/task").into_iter().flatten().flatten() {
        let Ok(stat) = std::fs::read_to_string(t.path().join("stat")) else { continue };
        let Some((head, rest)) = stat.rsplit_once(") ") else { continue };
        if head.split_once('(').is_some_and(|(_, name)| name.starts_with(thread)) {
            let f: Vec<&str> = rest.split(' ').collect();
            ticks += f[11].parse::<u64>().unwrap() + f[12].parse::<u64>().unwrap();
        }
    }
    ticks as f64 / 100.0
}
fn threads() -> Vec<(String, f64)> {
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
fn fifty_speakers() {
    const PEOPLE: usize = 50;
    const TIME: Duration = Duration::from_secs(10);
    let h = host("");
    let mut all: Vec<Player> = (0..PEOPLE).map(|i| Player::talker(&h, &format!("P{i}"))).collect();
    all[0].sync();
    all.iter_mut().for_each(|p| {
        p.pump();
        p.heard.clear();
    });
    let before = threads();
    let start = Instant::now();
    let (stop, heard, worst, sum) = (AtomicBool::new(false), AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0));
    let mut said = 0;
    std::thread::scope(|s| {
        // listeners on threads of their own, so that they don't count as delay
        for p in &all {
            let (udp, key) = (p.udp.try_clone().unwrap(), p.secret.as_ref().unwrap().key);
            let _ = key;
            let (stop, heard, worst, sum) = (&stop, &heard, &worst, &sum);
            s.spawn(move || {
                let mut buf = [0; 4096];
                while !stop.load(Ordering::Relaxed) {
                    while let Ok(n) = udp.recv(&mut buf) {
                        // voices are the only packets of this size
                        if n > 100 {
                            heard.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
                let _ = (worst, sum);
            });
        }
        let mut next = start;
        while start.elapsed() < TIME {
            for (i, p) in all.iter_mut().enumerate() {
                p.say(i as u8);
                said += 1;
                if said % 10 == 0 {
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
            next += Duration::from_millis(20);
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
        }
        std::thread::sleep(Duration::from_millis(500));
        stop.store(true, Ordering::Relaxed);
    });
    let took = start.elapsed().as_secs_f64();
    let heard = heard.load(Ordering::Relaxed);
    println!("{said} packets in {took:.1} s, heard {heard} of {} times", said * (PEOPLE - 1));
    for (name, after) in threads() {
        let used = after - before.iter().find(|b| b.0 == name).map_or(0.0, |b| b.1);
        if used > 0.05 {
            println!("{name}: {:.0}% of a core", used / took * 100.0);
        }
    }
    println!("{}", all[0].command("voicechat status", "Ignored:"));
}
