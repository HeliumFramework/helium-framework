use std::collections::BTreeMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

pub(crate) const HTTP_PROTOCOL_VERSION: &str = "2025-06-18";
const MAX_HEAD_BYTES: u64 = 64 * 1024;
const MAX_HTTP_BODY_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct ParsedHttpUrl {
    pub host: String,
    pub port: u16,
    pub host_header: String,
    pub path_and_query: String,
}

#[derive(Debug, Clone)]
pub struct HttpResponseRaw {
    pub status_code: u16,
    pub headers: BTreeMap<String, String>,
    pub body: String,
}

#[derive(Debug, Clone)]
pub struct HttpRequestRaw {
    pub method: String,
    pub path: String,
    pub headers: BTreeMap<String, String>,
    pub body: String,
}

pub fn parse_http_url(raw: &str) -> Result<ParsedHttpUrl, String> {
    let trimmed = raw.trim();
    if trimmed.starts_with("https://") {
        return Err(
            "HTTPS MCP endpoints require a local TLS proxy in v1 (only 'http://' is built in without TLS dependencies)".to_string(),
        );
    }
    let Some(rest) = trimmed.strip_prefix("http://") else {
        return Err("unsupported URL: expected 'http://'".into());
    };
    if rest.contains(['#', '\\']) || rest.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("invalid HTTP URL characters".into());
    }
    let (authority, target) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
    let path_and_query = if target.starts_with('/') {
        target.to_string()
    } else {
        format!("/{target}")
    };
    let (host, port) = if let Some(ip) = authority.strip_prefix('[') {
        let (host, suffix) = ip.split_once(']').ok_or("invalid IPv6 host")?;
        host.parse::<std::net::Ipv6Addr>()
            .map_err(|_| "invalid IPv6 host")?;
        (
            host,
            if suffix.is_empty() {
                None
            } else {
                Some(suffix.strip_prefix(':').ok_or("invalid IPv6 port")?)
            },
        )
    } else {
        let (host, port) = authority
            .split_once(':')
            .map_or((authority, None), |(h, p)| (h, Some(p)));
        if host.is_empty() || host.contains(['@', '[', ']']) {
            return Err("invalid HTTP host".into());
        }
        (host, port)
    };
    let host = host.to_string();
    let port = port
        .unwrap_or("80")
        .parse::<u16>()
        .map_err(|_| "invalid HTTP port")?;

    Ok(ParsedHttpUrl {
        host,
        port,
        host_header: authority.to_string(),
        path_and_query,
    })
}

pub fn post_json_http(
    url: &ParsedHttpUrl,
    extra_headers: &BTreeMap<String, String>,
    payload: &serde_json::Value,
    timeout: Duration,
) -> Result<HttpResponseRaw, String> {
    let body = payload.to_string();
    let deadline = Instant::now()
        .checked_add(timeout)
        .ok_or("HTTP timeout out of range")?;
    let mut req = format!(
        "POST {} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nConnection: close\r\nContent-Length: {}\r\n",
        url.path_and_query,
        url.host_header,
        body.len()
    );
    for (k, v) in extra_headers {
        if !valid_header_name(k) || v.chars().any(char::is_control) {
            return Err("invalid MCP HTTP header".into());
        }
        let k_lower = k.to_ascii_lowercase();
        if matches!(
            k_lower.as_str(),
            "host"
                | "transfer-encoding"
                | "content-length"
                | "connection"
                | "content-type"
                | "accept"
        ) {
            continue;
        }
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("\r\n");
    req.push_str(&body);

    // A hostname such as localhost may resolve to both IPv6 and IPv4.
    let addrs = (url.host.as_str(), url.port)
        .to_socket_addrs()
        .map_err(|e| format!("failed resolving HTTP endpoint: {e}"))?;
    let mut connected = Err("no socket address resolved for HTTP endpoint".to_string());
    for addr in addrs {
        connected =
            TcpStream::connect_timeout(&addr, deadline.saturating_duration_since(Instant::now()))
                .map_err(|e| format!("failed connecting to {addr}: {e}"));
        if connected.is_ok() {
            break;
        }
    }
    let mut stream = connected?;
    stream
        .set_write_timeout(Some(deadline.saturating_duration_since(Instant::now())))
        .map_err(|e| format!("failed setting HTTP write timeout: {e}"))?;
    stream
        .write_all(req.as_bytes())
        .and_then(|_| stream.flush())
        .map_err(|e| format!("failed writing HTTP request: {e}"))?;

    read_http_response(DeadlineReader { stream, deadline }, payload.get("id"))
}

// Reapply the remaining budget on every socket read so SSE heartbeats cannot
// extend the timeout indefinitely.
struct DeadlineReader {
    stream: TcpStream,
    deadline: Instant,
}

impl Read for DeadlineReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let remaining = self.deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        self.stream.set_read_timeout(Some(remaining))?;
        self.stream.read(buf)
    }
}

fn read_http_response(
    stream: impl Read,
    id: Option<&serde_json::Value>,
) -> Result<HttpResponseRaw, String> {
    let mut reader = BufReader::new(stream);
    let mut head = reader.by_ref().take(MAX_HEAD_BYTES);
    let mut status_line = String::new();
    let n = head
        .read_line(&mut status_line)
        .map_err(|e| format!("failed reading HTTP status line: {e}"))?;
    if n == 0 {
        return Err("HTTP server closed connection before replying".to_string());
    }
    let status_code = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| format!("invalid HTTP status line: {}", status_line.trim()))?;

    let headers = read_headers(&mut head)?;
    let body = if !(200..300).contains(&status_code)
        || status_code == 204
        || (status_code == 202 && id.is_none())
    {
        String::new()
    } else {
        read_body(&mut reader, &headers, false, id)?
    };

    Ok(HttpResponseRaw {
        status_code,
        headers,
        body,
    })
}

pub fn read_http_request(stream: &mut TcpStream) -> Result<Option<HttpRequestRaw>, String> {
    let mut reader = BufReader::new(stream);
    let mut head = reader.by_ref().take(MAX_HEAD_BYTES);
    let mut request_line = String::new();
    let n = head
        .read_line(&mut request_line)
        .map_err(|e| format!("failed reading request line: {e}"))?;
    if n == 0 {
        return Ok(None);
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let raw_target = parts.next().unwrap_or("/");
    let path = raw_target
        .split('?')
        .next()
        .unwrap_or(raw_target)
        .to_string();

    let headers = read_headers(&mut head)?;
    let body = read_body(&mut reader, &headers, true, None)?;

    Ok(Some(HttpRequestRaw {
        method,
        path,
        headers,
        body,
    }))
}

pub fn write_http_response(
    stream: &mut TcpStream,
    status_code: u16,
    reason: &str,
    content_type: &str,
    extra_headers: &[(&str, &str)],
    body: &str,
) -> std::io::Result<()> {
    let mut resp = format!(
        "HTTP/1.1 {status_code} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (k, v) in extra_headers {
        resp.push_str(&format!("{k}: {v}\r\n"));
    }
    resp.push_str("\r\n");
    resp.push_str(body);
    stream.write_all(resp.as_bytes())?;
    stream.flush()
}

fn valid_header_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

fn read_headers(reader: &mut impl BufRead) -> Result<BTreeMap<String, String>, String> {
    let mut headers = BTreeMap::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).map_err(|e| e.to_string())? == 0 {
            return Err("incomplete or oversized HTTP headers".into());
        }
        if line == "\r\n" || line == "\n" {
            return Ok(headers);
        }
        let (name, value) = line.split_once(':').ok_or("invalid HTTP header")?;
        let key = name.to_ascii_lowercase();
        let value = value.trim();
        if !valid_header_name(name) || value.chars().any(char::is_control) {
            return Err("invalid HTTP header".into());
        }
        if matches!(
            key.as_str(),
            "host"
                | "authorization"
                | "origin"
                | "content-length"
                | "transfer-encoding"
                | "mcp-session-id"
                | "mcp-protocol-version"
        ) && headers.contains_key(&key)
        {
            return Err("duplicate HTTP header".into());
        }
        headers.insert(key, value.to_string());
    }
}

fn read_body(
    reader: &mut impl BufRead,
    headers: &BTreeMap<String, String>,
    request: bool,
    id: Option<&serde_json::Value>,
) -> Result<String, String> {
    let length = headers
        .get("content-length")
        .map(|s| s.parse::<u64>())
        .transpose()
        .map_err(|_| "invalid HTTP content length")?;
    let mut body: Box<dyn Read + '_> = if let Some(encoding) = headers.get("transfer-encoding") {
        if !encoding.eq_ignore_ascii_case("chunked") || length.is_some() {
            return Err("invalid HTTP transfer encoding".into());
        }
        Box::new(Chunked {
            reader,
            remaining: 0,
        })
    } else if let Some(len) = length {
        if len > MAX_HTTP_BODY_BYTES as u64 {
            return Err("HTTP body too large".into());
        }
        Box::new(reader.take(len))
    } else if request {
        return Ok(String::new());
    } else {
        Box::new(reader)
    };
    let mut limited = body.by_ref().take(MAX_HTTP_BODY_BYTES as u64 + 1);
    if let Some(id) = id.filter(|_| {
        headers
            .get("content-type")
            .is_some_and(|ct| ct.to_ascii_lowercase().starts_with("text/event-stream"))
    }) {
        return read_sse_response(BufReader::new(limited), id);
    }
    let mut text = String::new();
    limited
        .read_to_string(&mut text)
        .map_err(|e| format!("failed reading HTTP body: {e}"))?;
    if text.len() > MAX_HTTP_BODY_BYTES || length.is_some_and(|n| n != text.len() as u64) {
        return Err("oversized or incomplete HTTP body".into());
    }
    Ok(text)
}

// Decode framing incrementally: an SSE event can span chunks, and the server
// may keep the stream open after sending the JSON-RPC result.
struct Chunked<R> {
    reader: R,
    remaining: usize,
}

impl<R: BufRead> Read for Chunked<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.remaining == 0 {
            let mut line = String::new();
            self.reader.by_ref().take(1024).read_line(&mut line)?;
            if !line.ends_with("\r\n") {
                return Err(io::ErrorKind::InvalidData.into());
            }
            let size = line.split(';').next().unwrap_or_default().trim();
            self.remaining =
                usize::from_str_radix(size, 16).map_err(|_| io::ErrorKind::InvalidData)?;
            if self.remaining == 0 {
                return Ok(0);
            }
        }
        let count = buf.len().min(self.remaining);
        let n = self.reader.read(&mut buf[..count])?;
        if n == 0 && count > 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        self.remaining -= n;
        if self.remaining == 0 {
            let mut end = [0; 2];
            self.reader.read_exact(&mut end)?;
            if end != *b"\r\n" {
                return Err(io::ErrorKind::InvalidData.into());
            }
        }
        Ok(n)
    }
}

fn read_sse_response(reader: impl BufRead, id: &serde_json::Value) -> Result<String, String> {
    let mut data = String::new();
    for line in reader.lines() {
        let line = line.map_err(|err| format!("failed reading SSE: {err}"))?;
        if let Some(part) = line.strip_prefix("data:") {
            data.push_str(part.strip_prefix(' ').unwrap_or(part));
            data.push('\n');
        }
        if !line.is_empty() || data.trim().is_empty() {
            continue;
        }
        if serde_json::from_str::<serde_json::Value>(&data).is_ok_and(|msg| {
            msg.get("id") == Some(id) && (msg.get("result").is_some() || msg.get("error").is_some())
        }) {
            return Ok(data);
        }
        data.clear();
    }
    Err("SSE stream ended without a matching JSON-RPC response".into())
}
