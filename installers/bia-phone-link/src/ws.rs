//! A WebSocket client on a rustls connection, with that connection's channel binding.
use crate::tlspipe::SharedTls;
use anyhow::{anyhow, bail, Result};
use bia_pki::client;
use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};

pub struct Ws {
    pub tls: SharedTls,
    reader: BufReader<SharedTls>,
    pub exporter: [u8; 32],
}

fn rnd<const N: usize>() -> [u8; N] {
    use ring::rand::SecureRandom;
    let mut b = [0u8; N];
    let _ = ring::rand::SystemRandom::new().fill(&mut b);
    b
}

/// One client frame (masked, as RFC 6455 asks of a client).
pub fn frame(op: u8, payload: &[u8]) -> Vec<u8> {
    let mask = rnd::<4>();
    let n = payload.len();
    let mut f = Vec::with_capacity(n + 14);
    f.push(0x80 | op);
    if n < 126 {
        f.push(0x80 | n as u8);
    } else if n < 65536 {
        f.push(0x80 | 126);
        f.extend_from_slice(&(n as u16).to_be_bytes());
    } else {
        f.push(0x80 | 127);
        f.extend_from_slice(&(n as u64).to_be_bytes());
    }
    f.extend_from_slice(&mask);
    f.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
    f
}

impl Ws {
    pub fn connect(url: &str, path: &str) -> Result<Ws> {
        let (conn, tcp) = client::connect(url)?;
        let exporter = client::exporter(&conn)?;
        let (host, port) = client::split_url(url)?;
        let tls = SharedTls::new(conn, tcp)?;
        let _ = tls.set_nodelay(true);
        let k = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, rnd::<16>());
        let host = if host.contains(':') { format!("[{host}]:{port}") } else { format!("{host}:{port}") };
        let mut w = tls.clone();
        write!(
            w,
            "GET {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: bia-phone-connect\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {k}\r\nSec-WebSocket-Version: 13\r\n\r\n"
        )?;
        w.flush()?;
        let mut reader = BufReader::new(tls.clone());
        let mut status = String::new();
        reader.read_line(&mut status)?;
        loop {
            let mut h = String::new();
            if reader.read_line(&mut h)? == 0 || h.trim().is_empty() {
                break;
            }
        }
        if !status.contains(" 101 ") {
            bail!("bia refused the link ({}): it may need an update", status.trim());
        }
        Ok(Ws { tls, reader, exporter })
    }

    /// The next message: (opcode, payload). bia sends whole frames, unmasked.
    pub fn recv(&mut self) -> Result<(u8, Vec<u8>)> {
        let mut first = None;
        let mut data = vec![];
        loop {
            let mut h = [0u8; 2];
            self.reader.read_exact(&mut h)?;
            let mut len = (h[1] & 0x7f) as u64;
            if len == 126 {
                let mut b = [0u8; 2];
                self.reader.read_exact(&mut b)?;
                len = u16::from_be_bytes(b) as u64;
            } else if len == 127 {
                let mut b = [0u8; 8];
                self.reader.read_exact(&mut b)?;
                len = u64::from_be_bytes(b);
            }
            if h[1] & 0x80 != 0 || len.saturating_add(data.len() as u64) > 16 << 20 {
                return Err(anyhow!("bad frame"));
            }
            let mut p = vec![0u8; len as usize];
            self.reader.read_exact(&mut p)?;
            let op = h[0] & 0x0f;
            if op >= 8 {
                if first.is_none() {
                    return Ok((op, p));
                }
                continue;
            }
            if op != 0 {
                first = Some(op);
            }
            data.extend_from_slice(&p);
            if h[0] & 0x80 != 0 {
                return Ok((first.unwrap_or(1), data));
            }
        }
    }

    /// The next JSON message (while signing in).
    pub fn json(&mut self) -> Result<Value> {
        loop {
            match self.recv()? {
                (1, b) => return Ok(serde_json::from_slice(&b)?),
                (8, _) => bail!("bia closed the connection"),
                _ => {}
            }
        }
    }
}
