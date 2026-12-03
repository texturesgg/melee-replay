//! Bounded UBJSON reader and writer for Slippi `.slp` containers and `metadata`.

use std::io::Write;

use crate::Error;
use crate::model::{MAX_PORTS, PlayerMetadata, ReplayMetadata};
use crate::slp::SLP_UBJSON_PREFIX;

const MAX_UBJSON_DEPTH: usize = 16;
const MAX_UBJSON_ELEMENTS: usize = 4096;

/// Slices extracted from a `.slp` UBJSON container.
pub(crate) struct SlpContainer<'a> {
    pub raw: &'a [u8],
    pub metadata: Option<ReplayMetadata>,
}

/// Parses a `.slp` UBJSON container into its `raw` event stream slice and optional `metadata`.
pub(crate) fn parse_container(bytes: &[u8]) -> Result<SlpContainer<'_>, Error> {
    // Standard fast path: `{U\x03raw[$U#l<u32-be-len><raw bytes...>[U\x08metadata{...}]}`
    if bytes.len() >= 15 && bytes.starts_with(SLP_UBJSON_PREFIX) {
        let declared_len = u32::from_be_bytes([bytes[11], bytes[12], bytes[13], bytes[14]]) as usize;
        let raw_start = 15usize;
        let raw_end = if declared_len == 0 {
            // Unfinalized / live replay still being written: raw extends to EOF.
            bytes.len()
        } else {
            raw_start
                .checked_add(declared_len)
                .map_or(bytes.len(), |end| end.min(bytes.len()))
        };
        let raw = &bytes[raw_start..raw_end];
        let mut metadata = None;
        if declared_len > 0 && raw_end < bytes.len() {
            let mut cur = Cursor::new(bytes, raw_end);
            while let Some(key) = cur.read_object_key_or_end() {
                if key == "metadata" {
                    metadata = cur.parse_metadata_object().ok();
                } else if cur.skip_value(0).is_err() {
                    break;
                }
            }
        }
        return Ok(SlpContainer { raw, metadata });
    }

    // General UBJSON top-level object path (supports `metadata` before `raw` or alternate int widths).
    if bytes.first() != Some(&b'{') {
        return Err(Error::InvalidContainer(
            "missing leading `{` UBJSON object marker".into(),
        ));
    }
    let mut cur = Cursor::new(bytes, 1);
    let mut raw_slice: Option<&[u8]> = None;
    let mut metadata: Option<ReplayMetadata> = None;

    while let Some(key) = cur.read_object_key_or_end() {
        match key {
            "raw" => {
                raw_slice = Some(cur.read_raw_byte_array()?);
            }
            "metadata" => {
                metadata = cur.parse_metadata_object().ok();
            }
            _ => {
                cur.skip_value(0)?;
            }
        }
    }

    let raw = raw_slice.ok_or_else(|| Error::InvalidContainer("missing `raw` section in UBJSON container".into()))?;
    Ok(SlpContainer { raw, metadata })
}

struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(data: &'a [u8], pos: usize) -> Self {
        Self { data, pos }
    }

    fn peek(&self) -> Option<u8> {
        self.data.get(self.pos).copied()
    }

    fn next_byte(&mut self) -> Result<u8, Error> {
        let b = *self
            .data
            .get(self.pos)
            .ok_or_else(|| Error::InvalidContainer("unexpected EOF in UBJSON container".into()))?;
        self.pos += 1;
        Ok(b)
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or_else(|| Error::InvalidContainer("UBJSON length overflow".into()))?;
        let slice = self
            .data
            .get(self.pos..end)
            .ok_or_else(|| Error::InvalidContainer("unexpected EOF in UBJSON payload".into()))?;
        self.pos = end;
        Ok(slice)
    }

    fn read_int(&mut self) -> Result<i64, Error> {
        let tag = self.next_byte()?;
        self.read_int_with_tag(tag)
    }

    fn read_int_with_tag(&mut self, tag: u8) -> Result<i64, Error> {
        match tag {
            b'i' => Ok(i64::from(self.next_byte()? as i8)),
            b'U' => Ok(i64::from(self.next_byte()?)),
            b'I' => {
                let b = self.take(2)?;
                Ok(i64::from(i16::from_be_bytes([b[0], b[1]])))
            }
            b'l' => {
                let b = self.take(4)?;
                Ok(i64::from(i32::from_be_bytes([b[0], b[1], b[2], b[3]])))
            }
            b'L' => {
                let b = self.take(8)?;
                Ok(i64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]))
            }
            _ => Err(Error::InvalidContainer(format!(
                "expected UBJSON integer tag, got 0x{tag:02X}"
            ))),
        }
    }

    fn read_len(&mut self) -> Result<usize, Error> {
        let val = self.read_int()?;
        usize::try_from(val).map_err(|_| Error::InvalidContainer(format!("negative UBJSON length {val}")))
    }

    fn read_key(&mut self) -> Result<&'a str, Error> {
        let len = self.read_len()?;
        let bytes = self.take(len)?;
        std::str::from_utf8(bytes).map_err(|_| Error::InvalidContainer("invalid UTF-8 UBJSON key".into()))
    }

    fn read_object_key_or_end(&mut self) -> Option<&'a str> {
        loop {
            match self.peek()? {
                b'N' => {
                    self.pos += 1;
                }
                b'}' => {
                    self.pos += 1;
                    return None;
                }
                _ => return self.read_key().ok(),
            }
        }
    }

    fn read_string_value(&mut self) -> Result<String, Error> {
        let tag = self.next_byte()?;
        if tag != b'S' {
            return Err(Error::InvalidContainer(format!(
                "expected UBJSON string tag `S`, got 0x{tag:02X}"
            )));
        }
        let len = self.read_len()?;
        let bytes = self.take(len)?;
        Ok(String::from_utf8_lossy(bytes).into_owned())
    }

    fn read_raw_byte_array(&mut self) -> Result<&'a [u8], Error> {
        let open = self.next_byte()?;
        if open != b'[' {
            return Err(Error::InvalidContainer("expected `[` for `raw` array".into()));
        }
        if self.peek() != Some(b'$') {
            return Err(Error::InvalidContainer("expected typed `$U` array for `raw`".into()));
        }
        self.pos += 1;
        let elem_type = self.next_byte()?;
        if elem_type != b'U' && elem_type != b'i' {
            return Err(Error::InvalidContainer(format!(
                "unsupported `raw` element type 0x{elem_type:02X}"
            )));
        }
        if self.next_byte()? != b'#' {
            return Err(Error::InvalidContainer("expected `#` count marker for `raw`".into()));
        }
        let declared = self.read_len()?;
        if declared == 0 {
            let start = self.pos;
            self.pos = self.data.len();
            return Ok(&self.data[start..]);
        }
        let end = self
            .pos
            .checked_add(declared)
            .map_or(self.data.len(), |e| e.min(self.data.len()));
        let slice = &self.data[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn parse_metadata_object(&mut self) -> Result<ReplayMetadata, Error> {
        if self.next_byte()? != b'{' {
            return Err(Error::InvalidContainer("expected `{` for `metadata`".into()));
        }
        let mut meta = ReplayMetadata::default();
        let mut count = 0usize;
        while let Some(key) = self.read_object_key_or_end() {
            count += 1;
            if count > MAX_UBJSON_ELEMENTS {
                return Err(Error::InvalidContainer("UBJSON metadata object too large".into()));
            }
            match key {
                "startAt" => {
                    meta.start_at = Some(self.read_string_value()?);
                }
                "lastFrame" => {
                    let v = self.read_int()?;
                    meta.last_frame = i32::try_from(v).ok();
                }
                "playedOn" => {
                    meta.played_on = Some(self.read_string_value()?);
                }
                "consoleNick" => {
                    meta.console_nick = Some(self.read_string_value()?);
                }
                "players" => {
                    self.parse_players_metadata(&mut meta)?;
                }
                _ => {
                    self.skip_value(1)?;
                }
            }
        }
        Ok(meta)
    }

    fn parse_players_metadata(&mut self, meta: &mut ReplayMetadata) -> Result<(), Error> {
        if self.next_byte()? != b'{' {
            return Err(Error::InvalidContainer("expected `{` for `metadata.players`".into()));
        }
        let mut count = 0usize;
        while let Some(port_key) = self.read_object_key_or_end() {
            count += 1;
            if count > MAX_UBJSON_ELEMENTS {
                return Err(Error::InvalidContainer("UBJSON players object too large".into()));
            }
            if let Ok(port) = port_key.parse::<usize>()
                && port < MAX_PORTS
            {
                meta.players[port] = Some(self.parse_single_player_metadata()?);
            } else {
                self.skip_value(2)?;
            }
        }
        Ok(())
    }

    fn parse_single_player_metadata(&mut self) -> Result<PlayerMetadata, Error> {
        if self.next_byte()? != b'{' {
            return Err(Error::InvalidContainer("expected `{` for player metadata".into()));
        }
        let mut pm = PlayerMetadata::default();
        let mut count = 0usize;
        while let Some(key) = self.read_object_key_or_end() {
            count += 1;
            if count > MAX_UBJSON_ELEMENTS {
                return Err(Error::InvalidContainer("UBJSON player entry too large".into()));
            }
            match key {
                "characters" => {
                    if self.next_byte()? != b'{' {
                        return Err(Error::InvalidContainer("expected `{` for player characters".into()));
                    }
                    let mut ccount = 0usize;
                    while let Some(ckey) = self.read_object_key_or_end() {
                        ccount += 1;
                        if ccount > MAX_UBJSON_ELEMENTS {
                            return Err(Error::InvalidContainer("UBJSON characters map too large".into()));
                        }
                        let frames = self.read_int()?;
                        if let (Ok(cid), Ok(fc)) = (ckey.parse::<u8>(), u32::try_from(frames)) {
                            pm.characters.push((cid, fc));
                        }
                    }
                    pm.characters.sort_by_key(|&(cid, _)| cid);
                }
                "names" => {
                    if self.next_byte()? != b'{' {
                        return Err(Error::InvalidContainer("expected `{` for player names".into()));
                    }
                    let mut ncount = 0usize;
                    while let Some(nkey) = self.read_object_key_or_end() {
                        ncount += 1;
                        if ncount > MAX_UBJSON_ELEMENTS {
                            return Err(Error::InvalidContainer("UBJSON names map too large".into()));
                        }
                        match nkey {
                            "netplay" => pm.netplay_name = Some(self.read_string_value()?),
                            "code" => pm.connect_code = Some(self.read_string_value()?),
                            _ => self.skip_value(4)?,
                        }
                    }
                }
                _ => self.skip_value(3)?,
            }
        }
        Ok(pm)
    }

    fn skip_value(&mut self, depth: usize) -> Result<(), Error> {
        if depth > MAX_UBJSON_DEPTH {
            return Err(Error::InvalidContainer("UBJSON nesting depth exceeded".into()));
        }
        let tag = self.next_byte()?;
        self.skip_value_with_tag(tag, depth)
    }

    fn skip_value_with_tag(&mut self, tag: u8, depth: usize) -> Result<(), Error> {
        if depth > MAX_UBJSON_DEPTH {
            return Err(Error::InvalidContainer("UBJSON nesting depth exceeded".into()));
        }
        match tag {
            b'Z' | b'N' | b'T' | b'F' => Ok(()),
            b'i' | b'U' | b'C' => {
                let _ = self.next_byte()?;
                Ok(())
            }
            b'I' => {
                let _ = self.take(2)?;
                Ok(())
            }
            b'l' | b'd' => {
                let _ = self.take(4)?;
                Ok(())
            }
            b'L' | b'D' => {
                let _ = self.take(8)?;
                Ok(())
            }
            b'S' | b'H' => {
                let len = self.read_len()?;
                let _ = self.take(len)?;
                Ok(())
            }
            b'[' => {
                let mut elem_type = None;
                if self.peek() == Some(b'$') {
                    self.pos += 1;
                    elem_type = Some(self.next_byte()?);
                }
                if self.peek() == Some(b'#') {
                    self.pos += 1;
                    let count = self.read_len()?;
                    if count > MAX_UBJSON_ELEMENTS && elem_type.is_none() {
                        return Err(Error::InvalidContainer("UBJSON array too large".into()));
                    }
                    if let Some(et) = elem_type {
                        if let Some(fixed) = fixed_tag_size(et) {
                            let total = count
                                .checked_mul(fixed)
                                .ok_or_else(|| Error::InvalidContainer("UBJSON array size overflow".into()))?;
                            let _ = self.take(total)?;
                            return Ok(());
                        }
                        if count > MAX_UBJSON_ELEMENTS {
                            return Err(Error::InvalidContainer("UBJSON array too large".into()));
                        }
                        for _ in 0..count {
                            self.skip_value_with_tag(et, depth + 1)?;
                        }
                    } else {
                        for _ in 0..count {
                            self.skip_value(depth + 1)?;
                        }
                    }
                    Ok(())
                } else {
                    let mut count = 0usize;
                    while self.peek() != Some(b']') {
                        count += 1;
                        if count > MAX_UBJSON_ELEMENTS {
                            return Err(Error::InvalidContainer("UBJSON array too large".into()));
                        }
                        self.skip_value(depth + 1)?;
                    }
                    self.pos += 1;
                    Ok(())
                }
            }
            b'{' => {
                let mut elem_type = None;
                if self.peek() == Some(b'$') {
                    self.pos += 1;
                    elem_type = Some(self.next_byte()?);
                }
                if self.peek() == Some(b'#') {
                    self.pos += 1;
                    let count = self.read_len()?;
                    if count > MAX_UBJSON_ELEMENTS {
                        return Err(Error::InvalidContainer("UBJSON object too large".into()));
                    }
                    for _ in 0..count {
                        let _ = self.read_key()?;
                        match elem_type {
                            Some(et) => self.skip_value_with_tag(et, depth + 1)?,
                            None => self.skip_value(depth + 1)?,
                        }
                    }
                    Ok(())
                } else {
                    let mut count = 0usize;
                    while let Some(_k) = self.read_object_key_or_end() {
                        count += 1;
                        if count > MAX_UBJSON_ELEMENTS {
                            return Err(Error::InvalidContainer("UBJSON object too large".into()));
                        }
                        self.skip_value(depth + 1)?;
                    }
                    Ok(())
                }
            }
            _ => Err(Error::InvalidContainer(format!("unknown UBJSON tag 0x{tag:02X}"))),
        }
    }
}

const fn fixed_tag_size(tag: u8) -> Option<usize> {
    match tag {
        b'Z' | b'N' | b'T' | b'F' => Some(0),
        b'i' | b'U' | b'C' => Some(1),
        b'I' => Some(2),
        b'l' | b'd' => Some(4),
        b'L' | b'D' => Some(8),
        _ => None,
    }
}

/// Writes a UBJSON object key (`U<len><utf8>` or `l<len><utf8>`).
pub(crate) fn write_key<W: Write>(w: &mut W, key: &str) -> std::io::Result<()> {
    write_ubjson_len(w, key.len())?;
    w.write_all(key.as_bytes())
}

/// Writes a UBJSON string value (`S` + length + UTF-8 bytes).
pub(crate) fn write_string<W: Write>(w: &mut W, value: &str) -> std::io::Result<()> {
    w.write_all(b"S")?;
    write_ubjson_len(w, value.len())?;
    w.write_all(value.as_bytes())
}

/// Writes a UBJSON `i32` integer (`l` + 4 big-endian bytes).
pub(crate) fn write_i32<W: Write>(w: &mut W, value: i32) -> std::io::Result<()> {
    w.write_all(b"l")?;
    w.write_all(&value.to_be_bytes())
}

fn write_ubjson_len<W: Write>(w: &mut W, len: usize) -> std::io::Result<()> {
    if let Ok(u) = u8::try_from(len) {
        w.write_all(&[b'U', u])
    } else if let Ok(i) = i16::try_from(len) {
        w.write_all(b"I")?;
        w.write_all(&i.to_be_bytes())
    } else {
        let l = i32::try_from(len).unwrap_or(i32::MAX);
        w.write_all(b"l")?;
        w.write_all(&l.to_be_bytes())
    }
}

/// Writes the UBJSON `metadata` key and object to `w`.
pub(crate) fn write_metadata<W: Write>(w: &mut W, meta: &ReplayMetadata) -> std::io::Result<()> {
    write_key(w, "metadata")?;
    w.write_all(b"{")?;

    if let Some(start_at) = &meta.start_at {
        write_key(w, "startAt")?;
        write_string(w, start_at)?;
    }
    if let Some(last_frame) = meta.last_frame {
        write_key(w, "lastFrame")?;
        write_i32(w, last_frame)?;
    }

    let has_players = meta.players.iter().any(Option::is_some);
    if has_players {
        write_key(w, "players")?;
        w.write_all(b"{")?;
        for (port, player) in meta.players.iter().enumerate() {
            let Some(pm) = player else {
                continue;
            };
            let port_str = port.to_string();
            write_key(w, &port_str)?;
            w.write_all(b"{")?;

            write_key(w, "characters")?;
            w.write_all(b"{")?;
            for &(cid, count) in &pm.characters {
                let cid_str = cid.to_string();
                write_key(w, &cid_str)?;
                write_i32(w, count.min(i32::MAX as u32) as i32)?;
            }
            w.write_all(b"}")?;

            if pm.netplay_name.is_some() || pm.connect_code.is_some() {
                write_key(w, "names")?;
                w.write_all(b"{")?;
                if let Some(netplay) = &pm.netplay_name {
                    write_key(w, "netplay")?;
                    write_string(w, netplay)?;
                }
                if let Some(code) = &pm.connect_code {
                    write_key(w, "code")?;
                    write_string(w, code)?;
                }
                w.write_all(b"}")?;
            }

            w.write_all(b"}")?;
        }
        w.write_all(b"}")?;
    }

    if let Some(played_on) = &meta.played_on {
        write_key(w, "playedOn")?;
        write_string(w, played_on)?;
    }
    if let Some(console_nick) = &meta.console_nick {
        write_key(w, "consoleNick")?;
        write_string(w, console_nick)?;
    }

    w.write_all(b"}")
}
