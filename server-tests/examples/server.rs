//! Only for trying things: a server with the plugin on 127.0.0.1:25711, voices on 25712, until it is stopped.
use server_tests::*;

fn main() {
    let h = host_with("port = 25712", |c| {
        c.address = "127.0.0.1:25711".into();
        c.plugins.insert("Simple Voice Chat".into(), "listen = [\"udp:25712\"]".parse::<toml::Table>().unwrap().into());
    });
    println!("{}", h.server.addr);
    loop {
        std::thread::park();
    }
}
