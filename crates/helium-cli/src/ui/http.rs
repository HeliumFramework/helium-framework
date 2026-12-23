use anyhow::Result;
use serde::Serialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const MAX_REQUEST_BYTES: usize = 1024 * 1024;

pub(super) type HttpResponse = (u16, &'static str, &'static str, Vec<u8>);

pub(super) fn json_response<T: Serialize>(status: u16, value: &T) -> HttpResponse {
    let bytes = serde_json::to_vec(value).unwrap_or_else(|_| b"{}".to_vec());
    (status, "application/json; charset=utf-8", "no-store", bytes)
}

pub(super) async fn read_http_request(
    stream: &mut TcpStream,
) -> Result<Option<(String, String, Vec<u8>)>> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            return Ok(None);
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = find_header_end(&buf) {
            break pos;
        }
        if buf.len() > MAX_REQUEST_BYTES {
            return Ok(None);
        }
    };

    let (method, target, content_length, allowed) = parse_request_headers(&buf[..header_end])?;
    let body_start = header_end + 4;
    let target_total = body_start.saturating_add(content_length.min(MAX_REQUEST_BYTES));
    while buf.len() < target_total {
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }

    if !allowed || content_length > MAX_REQUEST_BYTES || buf.len() < target_total {
        write_http_response(
            stream,
            403,
            "application/json",
            "no-store",
            br#"{"error":"Invalid request or origin"}"#,
        )
        .await?;
        return Ok(None);
    }
    let body = buf[body_start..target_total].to_vec();
    Ok(Some((method, target, body)))
}

fn parse_request_headers(raw: &[u8]) -> Result<(String, String, usize, bool)> {
    let header_str = String::from_utf8_lossy(raw);
    let mut lines = header_str.split("\r\n");
    let request_line = lines
        .next()
        .ok_or_else(|| anyhow::anyhow!("missing HTTP request line"))?;
    let mut parts = request_line.split_whitespace();
    let method = parts
        .next()
        .ok_or_else(|| anyhow::anyhow!("missing HTTP method"))?;
    let target = parts
        .next()
        .ok_or_else(|| anyhow::anyhow!("missing HTTP target"))?;

    let mut host = "";
    let mut origin = None;
    let mut json = false;
    let mut content_length: usize = 0;
    for line in lines {
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        if k.eq_ignore_ascii_case("host") {
            host = v.trim();
        }
        if k.eq_ignore_ascii_case("origin") {
            origin = Some(v.trim());
        }
        if k.eq_ignore_ascii_case("content-type") {
            json = v
                .trim()
                .split(';')
                .next()
                .is_some_and(|t| t.eq_ignore_ascii_case("application/json"));
        }
        if k.eq_ignore_ascii_case("content-length") {
            content_length = v.trim().parse().unwrap_or(0);
        }
    }
    let path_only = target.split('?').next();
    if method == "POST" && matches!(path_only, Some("/api/runs" | "/api/workspace")) {
        let local = host
            .split(':')
            .next()
            .is_some_and(|v| matches!(v, "127.0.0.1" | "localhost"))
            || host.starts_with("[::1]:");
        if !json
            || !local
            || origin.is_some_and(|v| v != format!("http://{host}"))
            || content_length > MAX_REQUEST_BYTES
        {
            return Ok((method.into(), target.into(), content_length, false));
        }
    }
    Ok((method.to_string(), target.to_string(), content_length, true))
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

pub(super) async fn write_http_response(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    cache_control: &str,
    body: &[u8],
) -> Result<()> {
    let reason = match status {
        200 => "OK",
        202 => "Accepted",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        409 => "Conflict",
        _ => "Internal Server Error",
    };
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: {cache_control}\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes()).await?;
    stream.write_all(body).await?;
    stream.flush().await?;
    Ok(())
}

pub(super) fn query_param(query: &str, key: &str) -> Option<String> {
    for pair in query.split('&') {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        if percent_decode(k) == key {
            return Some(percent_decode(v));
        }
    }
    None
}

pub(super) fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let decoded = bytes
                .get(i + 1..i + 3)
                .and_then(|s| std::str::from_utf8(s).ok())
                .and_then(|hex| u8::from_str_radix(hex, 16).ok());
            if let Some(val) = decoded {
                out.push(val);
                i += 3;
                continue;
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}
