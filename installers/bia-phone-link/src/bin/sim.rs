//! A phone without a phone (tests): `bia-phone-sim <dir> <api port> <token> [qr text]`.
//! Prints `state <state> <detail>` lines; stdin takes `status <json>`, `network`, `unlink`,
//! `pair <qr>`, `quit`.
use bia_phone_link::{Listener, PhoneLink};
use std::io::BufRead;

struct Out;
impl Listener for Out {
    fn on_state(&self, state: String, detail: String) {
        println!("state {state} {detail}");
    }
}

fn pair(l: &PhoneLink, qr: &str) {
    match l.pair(qr.to_string(), "Test Phone".into()) {
        Ok(b) => println!("paired {b}"),
        Err(e) => println!("refused {e}"),
    }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let l = PhoneLink::new(a[0].clone(), a[1].parse().expect("port"), a[2].clone(), Box::new(Out));
    l.set_status(r#"{"battery":80,"charging":true,"wifi":{"ssid":"Test"}}"#.into());
    match a.get(3) {
        Some(q) => pair(&l, q),
        None => l.start(),
    }
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        match line.split_once(' ').unwrap_or((&line, "")) {
            ("status", v) => l.set_status(v.into()),
            ("network", _) => l.network_changed(),
            ("unlink", _) => l.unlink(),
            ("pair", q) => pair(&l, q),
            _ => break,
        }
    }
}
