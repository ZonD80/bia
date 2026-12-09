//! A small HTTPS client for talking to another bia's web API. There is no client
//! certificate in TLS (since 2.3.0): a request with an identity carries a `Bia`
//! Authorization header bound to this TLS connection (signin.rs). The server's TLS
//! certificate is not checked (it is Let's Encrypt or self-signed, and bias are reached by
//! addresses that change): a long-lived link checks the server's `bind` against the pinned
//! CA instead, and what a request downloads (certificates) is checked against that CA.
use anyhow::{anyhow, bail, Context, Result};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, SignatureScheme};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::Duration;

/// How the server is trusted. TLS takes any certificate either way; `Ca` is the CA the
/// caller checks `bind` and downloads against.
pub enum ServerTrust<'a> {
    /// First contact; the caller checks the CA it downloads.
    Any,
    /// This bia's CA (PEM).
    Ca(&'a str),
    /// The server's TLS certificate must be valid for its address under the public web
    /// roots (a bia on a public IP has a Let's Encrypt one): for a request whose body or
    /// answer is a secret, so nobody in between can read it.
    Public,
}

pub struct Response {
    pub status: u16,
    pub body: Vec<u8>,
    /// This side's address on the connection (what the peer sees unless there is NAT).
    pub local: Option<SocketAddr>,
    /// The server's certificate chain as presented.
    pub server_chain: Vec<CertificateDer<'static>>,
}

impl Response {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
    pub fn json(&self) -> Result<serde_json::Value> {
        serde_json::from_slice(&self.body).with_context(|| {
            format!(
                "HTTP {}: not JSON: {}",
                self.status,
                first(&self.text(), 200)
            )
        })
    }
}

fn first(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// `https://host[:port]` → (host, port).
/// The same `https://host` address on another port (443 is left out). None when it already
/// says that port.
pub fn with_port(url: &str, port: u16) -> Result<Option<String>> {
    let (host, old) = split_url(url)?;
    if old == port || port == 0 {
        return Ok(None);
    }
    let host = if host.contains(':') {
        format!("[{host}]")
    } else {
        host
    };
    Ok(Some(if port == 443 {
        format!("https://{host}")
    } else {
        format!("https://{host}:{port}")
    }))
}

pub fn split_url(url: &str) -> Result<(String, u16)> {
    let rest = url
        .trim()
        .strip_prefix("https://")
        .ok_or_else(|| anyhow!("{url}: use an https:// address"))?;
    let hostport = rest.split('/').next().unwrap_or("");
    if hostport.is_empty() {
        bail!("{url}: no host");
    }
    if let Some(v6) = hostport.strip_prefix('[') {
        let (h, tail) = v6
            .split_once(']')
            .ok_or_else(|| anyhow!("{url}: bad IPv6 address"))?;
        let port = match tail.strip_prefix(':') {
            Some(p) => p.parse().map_err(|_| anyhow!("{url}: bad port"))?,
            None => 443,
        };
        return Ok((h.to_string(), port));
    }
    match hostport.rsplit_once(':') {
        Some((h, p)) => Ok((
            h.to_string(),
            p.parse().map_err(|_| anyhow!("{url}: bad port"))?,
        )),
        None => Ok((hostport.to_string(), 443)),
    }
}

/// The origin part of `url` (`https://host[:port]`), normalised.
pub fn origin(url: &str) -> Result<String> {
    let (h, p) = split_url(url)?;
    let host = if h.contains(':') { format!("[{h}]") } else { h };
    Ok(if p == 443 {
        format!("https://{host}")
    } else {
        format!("https://{host}:{p}")
    })
}

fn client_config() -> Result<ClientConfig> {
    crate::install_crypto_provider();
    let mut cfg = ClientConfig::builder_with_protocol_versions(&[&rustls::version::TLS13])
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(AnyServer(provider_schemes())))
        .with_no_client_auth();
    cfg.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(cfg)
}

/// TLS 1.3 that checks the server's certificate against the public web roots.
fn public_config() -> Result<ClientConfig> {
    crate::install_crypto_provider();
    let roots = rustls::RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    let mut cfg = ClientConfig::builder_with_protocol_versions(&[&rustls::version::TLS13])
        .with_root_certificates(roots)
        .with_no_client_auth();
    cfg.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(cfg)
}

/// This connection's channel binding (RFC 9266), 32 bytes.
pub fn exporter(conn: &rustls::ClientConnection) -> Result<[u8; 32]> {
    conn.export_keying_material([0u8; 32], crate::signin::EXPORTER_LABEL, None)
        .map_err(|e| anyhow!("tls exporter: {e}"))
}

/// TCP + TLS to `url` (connect timeout 10 s, handshake done). For long-lived links.
pub fn connect(url: &str) -> Result<(rustls::ClientConnection, TcpStream)> {
    let (host, port) = split_url(url)?;
    let (mut conn, mut tcp) = open(&host, port, client_config()?)?;
    while conn.is_handshaking() {
        conn.complete_io(&mut tcp)
            .map_err(|e| anyhow!("tls with {host}:{port}: {e}"))?;
    }
    Ok((conn, tcp))
}

fn open(host: &str, port: u16, cfg: ClientConfig) -> Result<(rustls::ClientConnection, TcpStream)> {
    let name = match crate::parse_ip(host) {
        Ok(ip) => ServerName::IpAddress(ip.into()),
        Err(_) => ServerName::try_from(host.to_string()).map_err(|_| anyhow!("bad host {host}"))?,
    };
    let addr = (host, port)
        .to_socket_addrs()
        .with_context(|| format!("resolve {host}"))?
        .next()
        .ok_or_else(|| anyhow!("{host}: no address"))?;
    let tcp = TcpStream::connect_timeout(&addr, Duration::from_secs(10))
        .with_context(|| format!("connect {addr}"))?;
    tcp.set_read_timeout(Some(Duration::from_secs(30)))?;
    tcp.set_write_timeout(Some(Duration::from_secs(30)))?;
    let conn =
        rustls::ClientConnection::new(Arc::new(cfg), name).map_err(|e| anyhow!("tls: {e}"))?;
    Ok((conn, tcp))
}

/// One request (`Connection: close`). `client` is (certificate chain PEM, key PEM).
pub fn request(
    url: &str,
    method: &str,
    path: &str,
    body: Option<&serde_json::Value>,
    trust: ServerTrust<'_>,
    client: Option<(&str, &str)>,
) -> Result<Response> {
    let payload = body.map(|v| v.to_string());
    request_raw(
        url,
        method,
        path,
        payload
            .as_deref()
            .map(|p| (p.as_bytes(), "application/json")),
        trust,
        client,
    )
}

/// [`request`] with any body: `(bytes, content type)` (uploads).
pub fn request_raw(
    url: &str,
    method: &str,
    path: &str,
    body: Option<(&[u8], &str)>,
    trust: ServerTrust<'_>,
    client: Option<(&str, &str)>,
) -> Result<Response> {
    let (host, port) = split_url(url)?;
    let cfg = match trust {
        ServerTrust::Public => public_config()?,
        _ => client_config()?,
    };
    let (mut conn, mut tcp) = open(&host, port, cfg)?;
    while conn.is_handshaking() {
        conn.complete_io(&mut tcp)
            .map_err(|e| anyhow!("tls with {host}:{port}: {e}"))?;
    }
    let auth = match client {
        Some((chain, key)) => {
            let ts = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            let h = crate::signin::request_header(chain, key, method, path, ts, &exporter(&conn)?)?;
            format!("Authorization: {h}\r\n")
        }
        None => String::new(),
    };
    let local = tcp.local_addr().ok();
    let mut tls = rustls::Stream::new(&mut conn, &mut tcp);
    let hosthdr = if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {hosthdr}\r\nUser-Agent: bia-peer\r\nAccept: application/json\r\nConnection: close\r\n{auth}"
    );
    if let Some((b, ctype)) = body {
        req.push_str(&format!(
            "Content-Type: {ctype}\r\nContent-Length: {}\r\n",
            b.len()
        ));
    }
    req.push_str("\r\n");
    tls.write_all(req.as_bytes()).context("send request")?;
    if let Some((b, _)) = body {
        tls.write_all(b).context("send body")?;
    }
    tls.flush()?;
    let mut raw = Vec::new();
    // a peer that closes without close_notify still sent the whole response
    if let Err(e) = tls.read_to_end(&mut raw) {
        if raw.is_empty() {
            return Err(anyhow!("read response: {e}"));
        }
    }
    let server_chain: Vec<CertificateDer<'static>> = conn
        .peer_certificates()
        .map(|c| c.iter().map(|d| d.clone().into_owned()).collect())
        .unwrap_or_default();
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| anyhow!("{url}{path}: no HTTP response"))?;
    let head = String::from_utf8_lossy(&raw[..split]).to_string();
    let mut body = raw[split + 4..].to_vec();
    let status: u16 = head
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| anyhow!("bad status line"))?;
    let lower = head.to_ascii_lowercase();
    if lower.contains("transfer-encoding: chunked") {
        body = dechunk(&body);
    } else if let Some(n) = lower
        .lines()
        .find_map(|l| l.strip_prefix("content-length:"))
        .and_then(|v| v.trim().parse::<usize>().ok())
    {
        body.truncate(n);
    }
    Ok(Response {
        status,
        body,
        local,
        server_chain,
    })
}

fn dechunk(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let Some(nl) = b[i..].windows(2).position(|w| w == b"\r\n") else {
            break;
        };
        let size = usize::from_str_radix(
            String::from_utf8_lossy(&b[i..i + nl])
                .trim()
                .split(';')
                .next()
                .unwrap_or(""),
            16,
        )
        .unwrap_or(0);
        i += nl + 2;
        if size == 0 || i + size > b.len() {
            break;
        }
        out.extend_from_slice(&b[i..i + size]);
        i += size + 2;
    }
    out
}

fn provider_schemes() -> Vec<SignatureScheme> {
    rustls::crypto::ring::default_provider()
        .signature_verification_algorithms
        .supported_schemes()
}

/// First contact: accept the server's certificate; the caller pins the CA afterwards.
#[derive(Debug)]
struct AnyServer(Vec<SignatureScheme>);

impl ServerCertVerifier for AnyServer {
    fn verify_server_cert(
        &self,
        _end: &CertificateDer<'_>,
        _inter: &[CertificateDer<'_>],
        _name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        d: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            m,
            c,
            d,
            &rustls::crypto::ring::default_provider().signature_verification_algorithms,
        )
    }
    fn verify_tls13_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        d: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            m,
            c,
            d,
            &rustls::crypto::ring::default_provider().signature_verification_algorithms,
        )
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_on_another_port() {
        assert_eq!(
            with_port("https://bia.example", 8444).unwrap().as_deref(),
            Some("https://bia.example:8444")
        );
        assert_eq!(
            with_port("https://bia.example:8444/", 443)
                .unwrap()
                .as_deref(),
            Some("https://bia.example")
        );
        assert_eq!(
            with_port("https://[2001:db8::1]:8443", 9000)
                .unwrap()
                .as_deref(),
            Some("https://[2001:db8::1]:9000")
        );
        assert_eq!(with_port("https://10.0.0.5:8444", 8444).unwrap(), None);
        assert_eq!(with_port("https://10.0.0.5", 443).unwrap(), None);
        assert!(with_port("http://10.0.0.5", 8444).is_err());
    }

    #[test]
    fn urls() {
        assert_eq!(
            split_url("https://10.0.0.5").unwrap(),
            ("10.0.0.5".into(), 443)
        );
        assert_eq!(
            split_url("https://10.0.0.5:8443/x").unwrap(),
            ("10.0.0.5".into(), 8443)
        );
        assert_eq!(
            split_url("https://[2001:db8::1]:8443").unwrap(),
            ("2001:db8::1".into(), 8443)
        );
        assert!(split_url("http://10.0.0.5").is_err());
        assert_eq!(
            origin("https://10.0.0.5:443/v1").unwrap(),
            "https://10.0.0.5"
        );
        assert_eq!(dechunk(b"3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n"), b"abcde");
    }
}
