//! The sound of a call on a connected phone: one two-way stream over the phone's link
//! (`POST /call/audio`, frames as in installers/android-phone/native/callaudio.c), in place of
//! the sound card call.rs drives when bia runs on the phone itself. The phone keeps what bia
//! says until it is played, so the link may stutter; it hangs up when the stream is gone for
//! 12 s, and this side comes back to it as long as the call is on.

use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{mpsc, Condvar, Mutex};
use std::time::{Duration, Instant};

const SOUND: u8 = 0;
const FLUSH: u8 = 1;
const MARK: u8 = 2;
const ALIVE: u8 = 3;
const PROBLEM: u8 = 4;

/// Longer than this without the stream: the phone has hung up.
const GONE: Duration = Duration::from_secs(15);

#[derive(Default)]
struct Line {
    /// The call this belongs to; 0 = none.
    call: u32,
    w: Option<TcpStream>,
    /// Without the stream since then, in a call.
    lost: Option<Instant>,
    /// The last mark whose sound has played.
    played: u32,
}

static LINE: Mutex<Line> = Mutex::new(Line { call: 0, w: None, lost: None, played: 0 });
static CHANGED: Condvar = Condvar::new();
static CALLS: AtomicU32 = AtomicU32::new(0);
static MARKS: AtomicU32 = AtomicU32::new(0);

fn log(msg: impl AsRef<str>) {
    bia_speech::diag::log("phone", msg);
}

fn frame(kind: u8, b: &[u8]) -> Vec<u8> {
    let mut f = vec![kind, (b.len() >> 8) as u8, b.len() as u8];
    f.extend_from_slice(b);
    f
}

fn send(kind: u8, b: &[u8]) -> bool {
    let mut l = LINE.lock().unwrap();
    let ok = l.w.as_mut().is_some_and(|w| w.write_all(&frame(kind, b)).is_ok());
    if !ok {
        if let Some(w) = l.w.take() {
            let _ = w.shutdown(Shutdown::Both);
        }
    }
    ok
}

/// The caller's sound as a stream of 16 kHz s16le; ends with the call.
pub struct Ear {
    rx: mpsc::Receiver<Vec<u8>>,
    rest: Vec<u8>,
}

impl Read for Ear {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if self.rest.is_empty() {
            match self.rx.recv() {
                Ok(b) => self.rest = b,
                Err(_) => return Ok(0),
            }
        }
        let n = out.len().min(self.rest.len());
        out[..n].copy_from_slice(&self.rest[..n]);
        self.rest.drain(..n);
        Ok(n)
    }
}

/// The call is up: connect its sound, and again whenever it breaks. `routed` hears of the
/// first time, `problem` of what the phone reports, `gone` when the sound stayed away so long
/// that the phone has hung up.
pub fn open(
    routed: impl Fn() + Send + 'static,
    problem: impl Fn(String) + Send + 'static,
    gone: impl FnOnce() + Send + 'static,
) -> Ear {
    let call = CALLS.fetch_add(1, Ordering::SeqCst) + 1;
    *LINE.lock().unwrap() = Line { call, w: None, lost: Some(Instant::now()), played: 0 };
    let (tx, rx) = mpsc::channel();
    let _ = std::thread::Builder::new().name("call-line".into()).spawn(move || {
        let on = || LINE.lock().unwrap().call == call;
        let mut before = false;
        while on() {
            if LINE.lock().unwrap().lost.is_some_and(|t| t.elapsed() > GONE) {
                return gone();
            }
            match connect() {
                Ok(s) => {
                    let Ok(w) = s.try_clone() else { break };
                    {
                        let mut l = LINE.lock().unwrap();
                        if l.call != call {
                            break;
                        }
                        l.w = Some(w);
                        l.lost = None;
                    }
                    CHANGED.notify_all();
                    log(if before { "the call's sound is back" } else { "the call's sound is connected" });
                    if !std::mem::replace(&mut before, true) {
                        routed();
                    }
                    let why = hear(s, &tx, &problem);
                    let mut l = LINE.lock().unwrap();
                    if l.call != call {
                        break;
                    }
                    l.w = None;
                    l.lost = Some(Instant::now());
                    drop(l);
                    CHANGED.notify_all();
                    log(format!("the call's sound broke: {why}"));
                }
                Err(e) => log(format!("the call's sound: {e}")),
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    });
    // the phone knows by it that bia is still there while she says nothing
    let _ = std::thread::Builder::new().name("call-alive".into()).spawn(move || {
        while LINE.lock().unwrap().call == call {
            send(ALIVE, &[]);
            std::thread::sleep(Duration::from_secs(1));
        }
    });
    Ear { rx, rest: vec![] }
}

fn connect() -> Result<TcpStream, String> {
    let (host, token) = crate::link()?;
    let mut s = TcpStream::connect(&host).map_err(|e| e.to_string())?;
    let _ = s.set_nodelay(true);
    s.set_read_timeout(Some(Duration::from_secs(6))).map_err(|e| e.to_string())?;
    // a phone that takes nothing for this long is gone
    let _ = s.set_write_timeout(Some(Duration::from_secs(5)));
    write!(
        s,
        "POST /call/audio HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nUpgrade: bia-stream\r\nContent-Length: 0\r\n\r\n"
    )
    .map_err(|e| e.to_string())?;
    let mut head = vec![];
    let mut b = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() > 8192 || s.read(&mut b).map_err(|e| e.to_string())? == 0 {
            return Err("no answer".into());
        }
        head.push(b[0]);
    }
    let head = String::from_utf8_lossy(&head);
    if head.split_whitespace().nth(1) != Some("200") {
        let mut why = String::new();
        let _ = s.take(4096).read_to_string(&mut why);
        return Err(why);
    }
    Ok(s)
}

/// Frames until the stream ends; the caller's sound never pauses, so silence is a break.
fn hear(mut s: TcpStream, tx: &mpsc::Sender<Vec<u8>>, problem: &impl Fn(String)) -> String {
    loop {
        let mut h = [0u8; 3];
        if let Err(e) = s.read_exact(&mut h) {
            return e.to_string();
        }
        let mut b = vec![0u8; (h[1] as usize) << 8 | h[2] as usize];
        if let Err(e) = s.read_exact(&mut b) {
            return e.to_string();
        }
        match h[0] {
            SOUND => {
                // speech may be unavailable: the line stays up without a listener
                let _ = tx.send(b);
            }
            MARK if b.len() == 4 => {
                LINE.lock().unwrap().played = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
                CHANGED.notify_all();
            }
            PROBLEM => problem(String::from_utf8_lossy(&b).into_owned()),
            _ => {}
        }
    }
}

/// The call is over.
pub fn close() {
    let mut l = LINE.lock().unwrap();
    if let Some(w) = l.w.take() {
        let _ = w.shutdown(Shutdown::Both);
    }
    l.call = 0;
    l.lost = None;
    drop(l);
    CHANGED.notify_all();
}

/// Speak what comes from `rx` into the call and wait until it has been played. `cut` turns
/// true: stop at once. Err: (part of) it was not heard.
pub fn speak(rx: mpsc::Receiver<Vec<u8>>, cut: impl Fn() -> bool) -> Result<(), String> {
    let broke = || Err("the link to the phone broke".to_string());
    loop {
        if cut() {
            send(FLUSH, &[]);
            return Ok(());
        }
        match rx.recv_timeout(Duration::from_millis(30)) {
            Ok(b) => {
                for p in b.chunks(3200) {
                    if !send(SOUND, p) {
                        return broke();
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    let id = MARKS.fetch_add(1, Ordering::SeqCst) + 1;
    if !send(MARK, &id.to_be_bytes()) {
        return broke();
    }
    let mut l = LINE.lock().unwrap();
    loop {
        if l.played == id {
            return Ok(());
        }
        if l.w.is_none() {
            return broke();
        }
        l = CHANGED.wait_timeout(l, Duration::from_millis(30)).unwrap().0;
        if cut() {
            drop(l);
            send(FLUSH, &[]);
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ear_joins_pieces_and_ends() {
        let (tx, rx) = mpsc::channel();
        let mut e = Ear { rx, rest: vec![] };
        tx.send(vec![1, 2, 3]).unwrap();
        tx.send(vec![4]).unwrap();
        drop(tx);
        let mut all = vec![];
        e.read_to_end(&mut all).unwrap();
        assert_eq!(all, [1, 2, 3, 4]);
        assert_eq!(frame(SOUND, &[7; 300])[..3], [0, 1, 44]);
    }
}
