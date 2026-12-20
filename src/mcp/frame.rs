use super::format::write_error;
use serde_json::Value;
use std::io::{BufRead, Read, Write};

/// One bounded input frame: a parsed message, a skipped frame (error already
/// written), or end of input.
pub(super) enum Frame {
    Eof,
    Skip,
    Message(Value),
}

/// Read one newline-delimited frame. The MCP input is untrusted: the 8 MiB
/// cap keeps memory bounded, and an oversized frame is drained in chunks so
/// the next request still starts at a clean line.
pub(super) fn read_frame(
    reader: &mut impl BufRead,
    out: &mut impl Write,
    buf: &mut Vec<u8>,
) -> std::io::Result<Frame> {
    const MAX_FRAME_BYTES: u64 = 8 * 1024 * 1024;
    buf.clear();
    let read = reader
        .by_ref()
        .take(MAX_FRAME_BYTES + 1)
        .read_until(b'\n', buf)?;
    if read == 0 {
        return Ok(Frame::Eof);
    }
    let newline_seen = buf.last() == Some(&b'\n');
    if read as u64 > MAX_FRAME_BYTES {
        // Drain the rest of the oversized frame. If the bounded read already
        // consumed the delimiter, do not drain: the next line is a fresh request.
        if !newline_seen {
            drain_oversized_frame(reader)?;
        }
        write_error(out, Some(Value::Null), -32600, "frame too large")?;
        return Ok(Frame::Skip);
    }
    let frame = match std::str::from_utf8(buf) {
        Ok(text) => text.trim(),
        Err(_) => {
            write_error(out, Some(Value::Null), -32700, "parse error")?;
            return Ok(Frame::Skip);
        }
    };
    if frame.is_empty() {
        return Ok(Frame::Skip);
    }
    match serde_json::from_str(frame) {
        Ok(v) => Ok(Frame::Message(v)),
        Err(_) => {
            write_error(out, Some(Value::Null), -32700, "parse error")?;
            Ok(Frame::Skip)
        }
    }
}

/// Drain an oversized frame chunk by chunk until its newline delimiter (or
/// EOF), so the next request starts at a clean line.
fn drain_oversized_frame(reader: &mut impl BufRead) -> std::io::Result<()> {
    loop {
        let chunk = reader.fill_buf()?;
        if chunk.is_empty() {
            break;
        }
        let nl = chunk.iter().position(|&b| b == b'\n');
        let take = nl.map(|i| i + 1).unwrap_or(chunk.len());
        reader.consume(take);
        if nl.is_some() {
            break;
        }
    }
    Ok(())
}
