//! SSH proxy transports: SOCKS5 (RFC 1928, no-auth & username/password),
//! HTTP CONNECT (with optional Basic auth), and OpenSSH-style `ProxyCommand`.

use std::io::{Read, Write};
use std::pin::Pin;
use std::process::{Command, Stdio};
use std::task::{Context, Poll};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream, ReadBuf};
use tokio::net::TcpStream;

use crate::settings::{HostProfile, ProxyKind};

pub(super) enum ProxyStream {
    Tcp(TcpStream),
    Duplex(DuplexStream),
}

impl AsyncRead for ProxyStream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Tcp(s) => Pin::new(s).poll_read(cx, buf),
            Self::Duplex(s) => Pin::new(s).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for ProxyStream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        match self.get_mut() {
            Self::Tcp(s) => Pin::new(s).poll_write(cx, buf),
            Self::Duplex(s) => Pin::new(s).poll_write(cx, buf),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Tcp(s) => Pin::new(s).poll_flush(cx),
            Self::Duplex(s) => Pin::new(s).poll_flush(cx),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Tcp(s) => Pin::new(s).poll_shutdown(cx),
            Self::Duplex(s) => Pin::new(s).poll_shutdown(cx),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedProxyEndpoint {
    host: String,
    port: u16,
    username: Option<String>,
    password: Option<String>,
}

fn parse_proxy_endpoint(raw: &str, default_port: u16) -> Result<ParsedProxyEndpoint, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Proxy address is empty.".into());
    }
    let stripped = trimmed
        .strip_prefix("socks5://")
        .or_else(|| trimmed.strip_prefix("socks5h://"))
        .or_else(|| trimmed.strip_prefix("http://"))
        .or_else(|| trimmed.strip_prefix("https://"))
        .unwrap_or(trimmed);

    let (auth_part, host_port) = match stripped.rsplit_once('@') {
        Some((a, hp)) => (Some(a), hp),
        None => (None, stripped),
    };
    let (username, password) = match auth_part {
        Some(auth) => match auth.split_once(':') {
            Some((u, p)) => (Some(u.to_owned()), Some(p.to_owned())),
            None => (Some(auth.to_owned()), Some(String::new())),
        },
        None => (None, None),
    };

    let host_port = host_port.trim_end_matches('/');
    let (host, port) = if let Some(rest) = host_port.strip_prefix('[') {
        let (h, tail) = rest
            .split_once(']')
            .ok_or_else(|| format!("Invalid IPv6 proxy address: {trimmed}"))?;
        let port = match tail.strip_prefix(':') {
            Some(p) => p
                .parse::<u16>()
                .map_err(|_| format!("Invalid proxy port: {p}"))?,
            None => default_port,
        };
        (h.to_owned(), port)
    } else if let Some((h, p)) = host_port.rsplit_once(':') {
        let port = p
            .parse::<u16>()
            .map_err(|_| format!("Invalid proxy port: {p}"))?;
        (h.to_owned(), port)
    } else {
        (host_port.to_owned(), default_port)
    };

    if host.is_empty() {
        return Err(format!("Invalid proxy address: {trimmed}"));
    }
    Ok(ParsedProxyEndpoint {
        host,
        port,
        username,
        password,
    })
}

pub(super) async fn connect_via_proxy(host: &HostProfile) -> Result<ProxyStream, String> {
    connect_target_via_proxy(
        host.proxy_kind,
        &host.proxy_address,
        &host.address,
        host.port,
        &host.username,
    )
    .await
}

pub(super) async fn connect_target_via_proxy(
    proxy_kind: ProxyKind,
    proxy_address: &str,
    target_host: &str,
    target_port: u16,
    username: &str,
) -> Result<ProxyStream, String> {
    match proxy_kind {
        ProxyKind::None => Err("No proxy configured.".into()),
        ProxyKind::Socks5 => {
            let ep = parse_proxy_endpoint(proxy_address, 1080)?;
            let stream = connect_socks5(&ep, target_host, target_port).await?;
            Ok(ProxyStream::Tcp(stream))
        }
        ProxyKind::Http => {
            let ep = parse_proxy_endpoint(proxy_address, 8080)?;
            let stream = connect_http_proxy(&ep, target_host, target_port).await?;
            Ok(ProxyStream::Tcp(stream))
        }
        ProxyKind::Command => {
            let duplex = spawn_proxy_command(proxy_address, target_host, target_port, username)?;
            Ok(ProxyStream::Duplex(duplex))
        }
    }
}

async fn connect_socks5(
    proxy: &ParsedProxyEndpoint,
    target_host: &str,
    target_port: u16,
) -> Result<TcpStream, String> {
    let mut stream = TcpStream::connect((proxy.host.as_str(), proxy.port))
        .await
        .map_err(|e| format!("SOCKS5 connect to {}:{} failed: {e}", proxy.host, proxy.port))?;
    let _ = stream.set_nodelay(true);

    let has_auth = proxy.username.is_some();
    if has_auth {
        stream
            .write_all(&[0x05, 0x02, 0x00, 0x02])
            .await
            .map_err(|e| format!("SOCKS5 greeting failed: {e}"))?;
    } else {
        stream
            .write_all(&[0x05, 0x01, 0x00])
            .await
            .map_err(|e| format!("SOCKS5 greeting failed: {e}"))?;
    }

    let mut method_resp = [0u8; 2];
    stream
        .read_exact(&mut method_resp)
        .await
        .map_err(|e| format!("SOCKS5 greeting reply failed: {e}"))?;
    if method_resp[0] != 0x05 {
        return Err(format!("Unsupported SOCKS version: {}", method_resp[0]));
    }
    match method_resp[1] {
        0x00 => {}
        0x02 => {
            let user = proxy.username.as_deref().unwrap_or("");
            let pass = proxy.password.as_deref().unwrap_or("");
            if user.len() > 255 || pass.len() > 255 {
                return Err("SOCKS5 credentials exceed 255 bytes.".into());
            }
            let mut buf = Vec::with_capacity(3 + user.len() + pass.len());
            buf.push(0x01);
            buf.push(user.len() as u8);
            buf.extend_from_slice(user.as_bytes());
            buf.push(pass.len() as u8);
            buf.extend_from_slice(pass.as_bytes());
            stream
                .write_all(&buf)
                .await
                .map_err(|e| format!("SOCKS5 auth write failed: {e}"))?;
            let mut auth_resp = [0u8; 2];
            stream
                .read_exact(&mut auth_resp)
                .await
                .map_err(|e| format!("SOCKS5 auth reply failed: {e}"))?;
            if auth_resp[1] != 0x00 {
                return Err("SOCKS5 authentication rejected by proxy.".into());
            }
        }
        0xff => return Err("SOCKS5 proxy rejected authentication methods.".into()),
        other => return Err(format!("Unsupported SOCKS5 auth method: {other}")),
    }

    let host_bytes = target_host.as_bytes();
    if host_bytes.len() > 255 {
        return Err("Target hostname exceeds SOCKS5 limit (255 bytes).".into());
    }
    let mut req = Vec::with_capacity(7 + host_bytes.len());
    req.extend_from_slice(&[0x05, 0x01, 0x00, 0x03, host_bytes.len() as u8]);
    req.extend_from_slice(host_bytes);
    req.extend_from_slice(&target_port.to_be_bytes());
    stream
        .write_all(&req)
        .await
        .map_err(|e| format!("SOCKS5 connect request failed: {e}"))?;

    let mut head = [0u8; 4];
    stream
        .read_exact(&mut head)
        .await
        .map_err(|e| format!("SOCKS5 connect reply failed: {e}"))?;
    if head[1] != 0x00 {
        return Err(format!("SOCKS5 proxy refused target (code {}).", head[1]));
    }
    // Consume bound address & port
    match head[3] {
        0x01 => {
            let mut skip = [0u8; 6];
            stream.read_exact(&mut skip).await.map_err(|e| e.to_string())?;
        }
        0x03 => {
            let mut len = [0u8; 1];
            stream.read_exact(&mut len).await.map_err(|e| e.to_string())?;
            let mut skip = vec![0u8; usize::from(len[0]) + 2];
            stream.read_exact(&mut skip).await.map_err(|e| e.to_string())?;
        }
        0x04 => {
            let mut skip = [0u8; 18];
            stream.read_exact(&mut skip).await.map_err(|e| e.to_string())?;
        }
        other => return Err(format!("Unknown SOCKS5 address type: {other}")),
    }

    Ok(stream)
}

async fn connect_http_proxy(
    proxy: &ParsedProxyEndpoint,
    target_host: &str,
    target_port: u16,
) -> Result<TcpStream, String> {
    let mut stream = TcpStream::connect((proxy.host.as_str(), proxy.port))
        .await
        .map_err(|e| format!("HTTP proxy connect to {}:{} failed: {e}", proxy.host, proxy.port))?;
    let _ = stream.set_nodelay(true);

    let authority = if target_host.contains(':') && !target_host.starts_with('[') {
        format!("[{target_host}]:{target_port}")
    } else {
        format!("{target_host}:{target_port}")
    };
    let mut req = format!("CONNECT {authority} HTTP/1.1\r\nHost: {authority}\r\n");
    if let Some(user) = &proxy.username {
        let pass = proxy.password.as_deref().unwrap_or("");
        let token = BASE64.encode(format!("{user}:{pass}"));
        req.push_str(&format!("Proxy-Authorization: Basic {token}\r\n"));
    }
    req.push_str("\r\n");
    stream
        .write_all(req.as_bytes())
        .await
        .map_err(|e| format!("HTTP CONNECT send failed: {e}"))?;

    let mut header_buf = Vec::with_capacity(512);
    let mut byte = [0u8; 1];
    while header_buf.len() < 8192 {
        let n = stream
            .read(&mut byte)
            .await
            .map_err(|e| format!("HTTP proxy read failed: {e}"))?;
        if n == 0 {
            return Err("HTTP proxy closed connection before replying.".into());
        }
        header_buf.push(byte[0]);
        if header_buf.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    let header_str = String::from_utf8_lossy(&header_buf);
    let status_line = header_str.lines().next().unwrap_or("");
    let ok = status_line
        .split_whitespace()
        .nth(1)
        .is_some_and(|code| code == "200");
    if !ok {
        return Err(format!("HTTP proxy rejected CONNECT: {status_line}"));
    }
    Ok(stream)
}

fn spawn_proxy_command(
    template: &str,
    target_host: &str,
    target_port: u16,
    username: &str,
) -> Result<DuplexStream, String> {
    let trimmed = template.trim();
    if trimmed.is_empty() {
        return Err("ProxyCommand is empty.".into());
    }
    let expanded = trimmed
        .replace("%h", target_host)
        .replace("%p", &target_port.to_string())
        .replace("%r", username);

    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("cmd");
        c.args(["/C", &expanded]);
        c
    } else {
        let mut c = Command::new("/bin/sh");
        c.args(["-c", &expanded]);
        c
    };
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Failed to spawn ProxyCommand: {e}"))?;

    let mut child_stdin = child
        .stdin
        .take()
        .ok_or_else(|| "ProxyCommand stdin unavailable.".to_owned())?;
    let mut child_stdout = child
        .stdout
        .take()
        .ok_or_else(|| "ProxyCommand stdout unavailable.".to_owned())?;

    let (client_side, bridge_side) = tokio::io::duplex(256 * 1024);
    let (mut bridge_read, mut bridge_write) = tokio::io::split(bridge_side);

    // Bridge tokio async side <-> blocking child pipes cleanly without extra crates.
    let handle = tokio::runtime::Handle::current();
    std::thread::Builder::new()
        .name("portus-proxy-stdout".into())
        .spawn(move || {
            let mut buf = [0u8; 16384];
            while let Ok(n) = child_stdout.read(&mut buf) {
                if n == 0 {
                    break;
                }
                if handle.block_on(bridge_write.write_all(&buf[..n])).is_err() {
                    break;
                }
            }
            let _ = handle.block_on(bridge_write.shutdown());
            let _ = child.kill();
            let _ = child.wait();
        })
        .map_err(|e| e.to_string())?;

    let handle_in = tokio::runtime::Handle::current();
    std::thread::Builder::new()
        .name("portus-proxy-stdin".into())
        .spawn(move || {
            let mut buf = [0u8; 16384];
            loop {
                match handle_in.block_on(bridge_read.read(&mut buf)) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if child_stdin.write_all(&buf[..n]).is_err()
                            || child_stdin.flush().is_err()
                        {
                            break;
                        }
                    }
                }
            }
        })
        .map_err(|e| e.to_string())?;

    Ok(client_side)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    #[test]
    fn parses_proxy_endpoints_with_and_without_auth() {
        let ep = parse_proxy_endpoint("socks5://alice:s3cr3t@127.0.0.1:1080", 1080).unwrap();
        assert_eq!(ep.host, "127.0.0.1");
        assert_eq!(ep.port, 1080);
        assert_eq!(ep.username.as_deref(), Some("alice"));
        assert_eq!(ep.password.as_deref(), Some("s3cr3t"));

        let ep2 = parse_proxy_endpoint("proxy.internal", 8080).unwrap();
        assert_eq!(ep2.host, "proxy.internal");
        assert_eq!(ep2.port, 8080);
        assert!(ep2.username.is_none());
    }

    #[tokio::test]
    async fn socks5_handshake_completes_over_loopback() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let srv = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut greet = [0u8; 3];
            sock.read_exact(&mut greet).await.unwrap();
            assert_eq!(greet, [0x05, 0x01, 0x00]);
            sock.write_all(&[0x05, 0x00]).await.unwrap();

            let mut head = [0u8; 5];
            sock.read_exact(&mut head).await.unwrap();
            assert_eq!(head[0], 0x05);
            assert_eq!(head[1], 0x01);
            assert_eq!(head[3], 0x03);
            let mut rest = vec![0u8; usize::from(head[4]) + 2];
            sock.read_exact(&mut rest).await.unwrap();
            sock.write_all(&[0x05, 0x00, 0x00, 0x01, 127, 0, 0, 1, 0, 22])
                .await
                .unwrap();
            sock.write_all(b"SSH-2.0-Test\r\n").await.unwrap();
        });

        let ep = parse_proxy_endpoint(&format!("127.0.0.1:{}", addr.port()), 1080).unwrap();
        let mut client = connect_socks5(&ep, "example.internal", 22).await.unwrap();
        let mut banner = [0u8; 14];
        client.read_exact(&mut banner).await.unwrap();
        assert_eq!(&banner, b"SSH-2.0-Test\r\n");
        srv.await.unwrap();
    }

    #[tokio::test]
    async fn http_connect_handshake_sends_basic_auth_and_succeeds() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let srv = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 1024];
            let n = sock.read(&mut buf).await.unwrap();
            let req = String::from_utf8_lossy(&buf[..n]);
            assert!(req.starts_with("CONNECT db.internal:2222 HTTP/1.1\r\n"));
            assert!(req.contains("Proxy-Authorization: Basic "));
            sock.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\nOK")
                .await
                .unwrap();
        });

        let ep =
            parse_proxy_endpoint(&format!("http://u:p@127.0.0.1:{}", addr.port()), 8080).unwrap();
        let mut client = connect_http_proxy(&ep, "db.internal", 2222).await.unwrap();
        let mut ok = [0u8; 2];
        client.read_exact(&mut ok).await.unwrap();
        assert_eq!(&ok, b"OK");
        srv.await.unwrap();
    }
}
