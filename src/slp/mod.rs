//! Slippi `.slp` UBJSON + event stream reader and streaming writer.

pub(crate) mod read;
pub(crate) mod ubjson;
pub(crate) mod write;

pub use read::{parse_slp, parse_slp_with_options};
pub use write::{SlpWriter, write_slp_to_vec};

/// Slippi event command bytes.
pub(crate) const CMD_SPLIT_MESSAGE: u8 = 0x10;
pub(crate) const CMD_EVENT_PAYLOADS: u8 = 0x35;
pub(crate) const CMD_GAME_START: u8 = 0x36;
pub(crate) const CMD_PRE_FRAME: u8 = 0x37;
pub(crate) const CMD_POST_FRAME: u8 = 0x38;
pub(crate) const CMD_GAME_END: u8 = 0x39;
pub(crate) const CMD_FRAME_START: u8 = 0x3A;
pub(crate) const CMD_ITEM_UPDATE: u8 = 0x3B;
pub(crate) const CMD_FRAME_BOOKEND: u8 = 0x3C;
pub(crate) const CMD_GECKO_LIST: u8 = 0x3D;
pub(crate) const CMD_FOD_INFO: u8 = 0x3F;
pub(crate) const CMD_DL_INFO: u8 = 0x40;
pub(crate) const CMD_PS_INFO: u8 = 0x41;

/// Maximum data bytes inside a single `0x10` Message Splitter payload (`0x200`).
pub(crate) const SPLIT_MESSAGE_MAX_DATA: u16 = 0x200;

/// Standard Slippi v3.17+ payload sizes (excluding leading command byte).
pub(crate) const GAME_START_PAYLOAD_LEN: u16 = 760;
pub(crate) const PRE_FRAME_PAYLOAD_LEN: u16 = 66;
pub(crate) const POST_FRAME_PAYLOAD_LEN: u16 = 84;
pub(crate) const GAME_END_PAYLOAD_LEN: u16 = 6;
pub(crate) const FRAME_START_PAYLOAD_LEN: u16 = 12;
pub(crate) const ITEM_UPDATE_PAYLOAD_LEN: u16 = 44;
pub(crate) const FRAME_BOOKEND_PAYLOAD_LEN: u16 = 8;
pub(crate) const SPLIT_MESSAGE_PAYLOAD_LEN: u16 = 516;
pub(crate) const FOD_INFO_PAYLOAD_LEN: u16 = 9;
pub(crate) const DL_INFO_PAYLOAD_LEN: u16 = 5;
pub(crate) const PS_INFO_PAYLOAD_LEN: u16 = 8;

/// Standard UBJSON `.slp` file header before the 4-byte big-endian `raw` length.
pub(crate) const SLP_UBJSON_PREFIX: &[u8; 11] = b"{U\x03raw[$U#l";

/// Decodes a NUL-terminated ASCII/UTF-8 or Shift-JIS Slippi string field
/// (nametag, display name, or connect code) into UTF-8.
///
/// Handles standard ASCII, full-width Shift-JIS digits/letters/punctuation
/// (including `#` `0x81 0x94` used in Slippi connect codes), and valid UTF-8.
pub(crate) fn decode_slippi_text(raw: &[u8]) -> String {
    let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
    let slice = &raw[..end];
    if slice.is_empty() {
        return String::new();
    }
    // Fast path: pure ASCII.
    if slice.is_ascii() {
        return String::from_utf8_lossy(slice).into_owned();
    }
    // Decode Shift-JIS common characters (full-width ASCII, symbols, connect code `#`).
    let mut out = String::with_capacity(slice.len());
    let mut i = 0;
    while i < slice.len() {
        let b0 = slice[i];
        if b0 < 0x80 {
            out.push(b0 as char);
            i += 1;
        } else if (0xA1..=0xDF).contains(&b0) {
            // Half-width katakana (U+FF61..=U+FF9F).
            if let Some(ch) = char::from_u32(0xFF61 + u32::from(b0 - 0xA1)) {
                out.push(ch);
            }
            i += 1;
        } else if i + 1 < slice.len() && ((0x81..=0x9F).contains(&b0) || (0xE0..=0xFC).contains(&b0)) {
            let b1 = slice[i + 1];
            let mapped = match (b0, b1) {
                (0x81, 0x40) => Some(' '),
                (0x81, 0x43) => Some(','),
                (0x81, 0x44) => Some('.'),
                (0x81, 0x46) => Some(':'),
                (0x81, 0x47) => Some(';'),
                (0x81, 0x48) => Some('?'),
                (0x81, 0x49) => Some('!'),
                (0x81, 0x51) => Some('_'),
                (0x81, 0x5E) => Some('/'),
                (0x81, 0x60) => Some('~'),
                (0x81, 0x69) => Some('('),
                (0x81, 0x6A) => Some(')'),
                (0x81, 0x6D) => Some('['),
                (0x81, 0x6E) => Some(']'),
                (0x81, 0x7B) => Some('+'),
                (0x81, 0x7C) => Some('-'),
                (0x81, 0x81) => Some('='),
                (0x81, 0x90) => Some('$'),
                (0x81, 0x93) => Some('%'),
                (0x81, 0x94) => Some('#'),
                (0x81, 0x95) => Some('&'),
                (0x81, 0x96) => Some('*'),
                (0x81, 0x97) => Some('@'),
                (0x82, 0x4F..=0x58) => Some((b'0' + (b1 - 0x4F)) as char),
                (0x82, 0x60..=0x79) => Some((b'A' + (b1 - 0x60)) as char),
                (0x82, 0x81..=0x9A) => Some((b'a' + (b1 - 0x81)) as char),
                _ => None,
            };
            if let Some(ch) = mapped {
                out.push(ch);
                i += 2;
            } else if let Ok(s) = std::str::from_utf8(&slice[i..]) {
                // Valid UTF-8 fallback (e.g. modern writers emitting UTF-8 directly).
                out.push_str(s);
                break;
            } else {
                out.push(char::REPLACEMENT_CHARACTER);
                i += 2;
            }
        } else if let Ok(s) = std::str::from_utf8(&slice[i..]) {
            out.push_str(s);
            break;
        } else {
            out.push(char::REPLACEMENT_CHARACTER);
            i += 1;
        }
    }
    out
}

/// Encodes a string into a fixed-length NUL-padded buffer (truncating cleanly on char boundaries).
pub(crate) fn encode_fixed_cstr(text: &str, out: &mut [u8]) {
    out.fill(0);
    if out.is_empty() {
        return;
    }
    let max_len = out.len() - 1;
    let bytes = text.as_bytes();
    let mut len = bytes.len().min(max_len);
    while len > 0 && !text.is_char_boundary(len) {
        len -= 1;
    }
    out[..len].copy_from_slice(&bytes[..len]);
}

/// Encodes a Slippi connect code (converting ASCII `#` to Shift-JIS `0x81 0x94` when it fits).
pub(crate) fn encode_connect_code(code: &str, out: &mut [u8]) {
    out.fill(0);
    if out.is_empty() {
        return;
    }
    let max_len = out.len() - 1;
    let mut pos = 0;
    for b in code.bytes() {
        if b == b'#' {
            if pos + 2 <= max_len {
                out[pos] = 0x81;
                out[pos + 1] = 0x94;
                pos += 2;
            } else {
                break;
            }
        } else if pos < max_len {
            out[pos] = b;
            pos += 1;
        } else {
            break;
        }
    }
}
