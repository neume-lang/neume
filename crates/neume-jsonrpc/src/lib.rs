//! Bounded `Content-Length` JSON message framing for Neume protocol edges.
//!
//! This crate deliberately knows no JSON-RPC methods, application commands,
//! authentication policy, or language-server state. Those remain at their
//! owning edges while sharing one finite framing implementation.

#![doc(html_root_url = "https://docs.rs/neume-jsonrpc/0.3.0")]

use std::io::{self, BufRead, Write};

use serde_json::Value;

/// Default maximum body accepted by repository protocol adapters.
pub const DEFAULT_MAX_MESSAGE_BYTES: usize = 8 * 1024 * 1024;
/// Maximum aggregate header bytes accepted before the blank separator.
pub const DEFAULT_MAX_HEADER_BYTES: usize = 16 * 1024;
/// Maximum header rows accepted before the blank separator.
pub const DEFAULT_MAX_HEADER_COUNT: usize = 32;

/// Read one `Content-Length` framed JSON value.
///
/// End of input before the first header returns `Ok(None)`. The body length is
/// checked before allocation.
///
/// # Errors
///
/// Returns an invalid-data error for malformed framing, an oversized body, or
/// invalid JSON. Other I/O errors are preserved.
pub fn read_message(
    input: &mut impl BufRead,
    maximum_body_bytes: usize,
) -> io::Result<Option<Value>> {
    read_payload(input, maximum_body_bytes)?
        .map(|body| serde_json::from_slice(&body).map_err(invalid_data))
        .transpose()
}

/// Read one bounded `Content-Length` payload as opaque bytes.
///
/// End of input before the first header returns `Ok(None)`. Length is
/// checked before allocation so callers can decode the returned body safely.
pub fn read_payload(
    input: &mut impl BufRead,
    maximum_body_bytes: usize,
) -> io::Result<Option<Vec<u8>>> {
    let mut content_length = None;
    let mut header_bytes = 0_usize;
    let mut header_count = 0_usize;
    loop {
        let mut header = Vec::new();
        let read = read_bounded_line(
            input,
            &mut header,
            DEFAULT_MAX_HEADER_BYTES.saturating_sub(header_bytes),
        )?;
        if read == 0 {
            if header_count == 0 {
                return Ok(None);
            }
            return Err(invalid_data(
                "unexpected end of input before the header terminator",
            ));
        }
        header_bytes = header_bytes.saturating_add(read);
        header_count = header_count.saturating_add(1);
        if header_count > DEFAULT_MAX_HEADER_COUNT {
            return Err(invalid_data(format!(
                "message has more than {DEFAULT_MAX_HEADER_COUNT} header rows"
            )));
        }
        if header == b"\r\n" || header == b"\n" {
            break;
        }
        let header = std::str::from_utf8(&header)
            .map_err(|error| invalid_data(format!("header is not UTF-8: {error}")))?;
        let Some((name, value)) = header.split_once(':') else {
            return Err(invalid_data("malformed Content-Length header"));
        };
        if name.eq_ignore_ascii_case("Content-Length") {
            if content_length.is_some() {
                return Err(invalid_data("duplicate Content-Length header"));
            }
            content_length = Some(
                value
                    .trim()
                    .parse::<usize>()
                    .map_err(|error| invalid_data(format!("invalid Content-Length: {error}")))?,
            );
        }
    }
    let length = content_length.ok_or_else(|| invalid_data("missing Content-Length header"))?;
    if length > maximum_body_bytes {
        return Err(invalid_data(format!(
            "message body is {length} bytes, exceeding the {maximum_body_bytes}-byte limit"
        )));
    }
    let mut body = vec![0; length];
    input.read_exact(&mut body)?;
    Ok(Some(body))
}

fn read_bounded_line(
    input: &mut impl BufRead,
    line: &mut Vec<u8>,
    remaining_header_bytes: usize,
) -> io::Result<usize> {
    loop {
        let available = input.fill_buf()?;
        if available.is_empty() {
            return Ok(line.len());
        }
        let chunk_len = available
            .iter()
            .position(|byte| *byte == b'\n')
            .map_or(available.len(), |position| position + 1);
        if line.len().saturating_add(chunk_len) > remaining_header_bytes {
            return Err(invalid_data(format!(
                "message headers exceed the {DEFAULT_MAX_HEADER_BYTES}-byte limit"
            )));
        }
        line.extend_from_slice(&available[..chunk_len]);
        input.consume(chunk_len);
        if line.last() == Some(&b'\n') {
            return Ok(line.len());
        }
    }
}

/// Write one canonical `Content-Length` framed JSON value and flush it.
///
/// # Errors
///
/// Returns an I/O error when serialization or output fails.
pub fn write_message(output: &mut impl Write, value: &Value) -> io::Result<()> {
    let body = serde_json::to_vec(value).map_err(io::Error::other)?;
    write!(output, "Content-Length: {}\r\n\r\n", body.len())?;
    output.write_all(&body)?;
    output.flush()
}

fn invalid_data(error: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}

#[cfg(test)]
mod tests {
    use std::io::{BufReader, Cursor};

    use serde_json::json;

    use super::*;

    #[test]
    fn canonical_round_trip() {
        let value = json!({"jsonrpc": "2.0", "id": 7, "method": "test"});
        let mut bytes = Vec::new();
        write_message(&mut bytes, &value).unwrap();
        let mut input = BufReader::new(Cursor::new(bytes));
        assert_eq!(read_message(&mut input, 1024).unwrap(), Some(value));
        assert!(read_message(&mut input, 1024).unwrap().is_none());
    }

    #[test]
    fn opaque_payload_does_not_consume_the_following_frame() {
        let bytes = b"Content-Length: 1\r\n\r\n{Content-Length: 2\r\n\r\n{}";
        let mut input = BufReader::new(Cursor::new(bytes));
        assert_eq!(read_payload(&mut input, 1024).unwrap(), Some(b"{".to_vec()));
        assert_eq!(read_message(&mut input, 1024).unwrap(), Some(json!({})));
        assert!(read_payload(&mut input, 1024).unwrap().is_none());
    }

    #[test]
    fn rejects_length_before_body_allocation() {
        let bytes = b"Content-Length: 1000\r\n\r\n{}";
        let error = read_message(&mut BufReader::new(Cursor::new(bytes)), 32).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(error.to_string().contains("32-byte limit"));
    }

    #[test]
    fn rejects_duplicate_and_missing_lengths() {
        let duplicate = b"Content-Length: 2\r\nContent-Length: 2\r\n\r\n{}";
        assert!(
            read_message(&mut BufReader::new(Cursor::new(duplicate)), 32)
                .unwrap_err()
                .to_string()
                .contains("duplicate")
        );
        let missing = b"X-Test: value\r\n\r\n{}";
        assert!(
            read_message(&mut BufReader::new(Cursor::new(missing)), 32)
                .unwrap_err()
                .to_string()
                .contains("missing")
        );
    }

    #[test]
    fn rejects_oversized_header_without_waiting_for_a_newline() {
        let bytes = vec![b'x'; DEFAULT_MAX_HEADER_BYTES + 1];
        let error = read_message(&mut BufReader::new(Cursor::new(bytes)), 32).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(error.to_string().contains("header"));
        assert!(error.to_string().contains("byte limit"));
    }

    #[test]
    fn rejects_excessive_header_count() {
        let mut bytes = Vec::new();
        for _ in 0..=DEFAULT_MAX_HEADER_COUNT {
            bytes.extend_from_slice(b"X: y\r\n");
        }
        bytes.extend_from_slice(b"\r\n{}");
        let error = read_message(&mut BufReader::new(Cursor::new(bytes)), 32).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(error.to_string().contains("header rows"));
    }

    #[test]
    fn rejects_truncated_header_block() {
        let bytes = b"Content-Length: 2\r\n";
        let error = read_message(&mut BufReader::new(Cursor::new(bytes)), 32).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(error.to_string().contains("header terminator"));
    }
}
