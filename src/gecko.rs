//! Overflow-safe Gecko codelist walker and query helpers.
//!
//! Walks raw Gecko code streams (as embedded inside Slippi `0x10` / `0x3D`
//! messages) using checked arithmetic so malformed lengths (such as
//! `bytes = 0xFFFF_FFFD` on a `06`/`07` string write or huge `C2` line counts)
//! can never wrap around or read out of bounds.

/// A single decoded Gecko code entry from a codelist byte slice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GeckoCode<'a> {
    /// 8-bit RAM write (`00`/`01`).
    Write8 {
        /// Effective GameCube memory address (`0x8000_0000..=0x81FF_FFFF`).
        address: u32,
        /// Byte value written.
        value: u8,
        /// Number of additional consecutive writes (`repeat = 0` writes once).
        repeat: u16,
    },
    /// 16-bit RAM write (`02`/`03`).
    Write16 {
        /// Effective GameCube memory address (`0x8000_0000..=0x81FF_FFFF`).
        address: u32,
        /// Halfword value written.
        value: u16,
        /// Number of additional consecutive writes (`repeat = 0` writes once).
        repeat: u16,
    },
    /// 32-bit RAM write (`04`/`05`).
    Write32 {
        /// Effective GameCube memory address (`0x8000_0000..=0x81FF_FFFF`).
        address: u32,
        /// Word value written.
        value: u32,
    },
    /// Multi-byte patch write (`06`/`07`).
    PatchBytes {
        /// Effective GameCube memory address (`0x8000_0000..=0x81FF_FFFF`).
        address: u32,
        /// Unpadded patch bytes (`data.len() == byte_count`).
        data: &'a [u8],
    },
    /// PowerPC ASM insertion (`C2`/`C3`).
    InsertAsm {
        /// Effective GameCube memory address (`0x8000_0000..=0x81FF_FFFF`).
        address: u32,
        /// Number of 8-byte code lines following the header.
        lines: u32,
        /// Raw PowerPC instruction payload (`code.len() == lines * 8`).
        code: &'a [u8],
    },
    /// End-of-codelist sentinel (`F0`).
    End,
    /// Truncated or unrecognized Gecko opcode (iteration stops after yielding this).
    Stopped {
        /// Leading opcode byte at `offset`.
        kind: u8,
        /// Byte offset where walking stopped.
        offset: usize,
    },
}

/// Zero-copy view over a raw Gecko codelist byte slice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GeckoCodeList<'a>(&'a [u8]);

impl<'a> GeckoCodeList<'a> {
    /// Wraps a raw Gecko codelist slice (starting after the optional `00D0C0DE` header).
    #[must_use]
    pub const fn new(bytes: &'a [u8]) -> Self {
        Self(bytes)
    }

    /// Returns the underlying raw byte slice.
    #[must_use]
    pub const fn as_bytes(&self) -> &'a [u8] {
        self.0
    }

    /// Iterates over every Gecko code entry in the list using checked arithmetic.
    #[must_use]
    pub const fn iter(&self) -> GeckoIter<'a> {
        GeckoIter {
            bytes: self.0,
            offset: 0,
            done: false,
        }
    }

    /// Returns `true` if the codelist contains a 32-bit write (`04`/`05`) to `address`.
    #[must_use]
    pub fn has_write(&self, address: u32) -> bool {
        self.iter()
            .any(|code| matches!(code, GeckoCode::Write32 { address: a, .. } if a == address))
    }
}

/// Iterator over [`GeckoCode`] entries in a raw Gecko codelist.
#[derive(Debug, Clone)]
pub struct GeckoIter<'a> {
    bytes: &'a [u8],
    offset: usize,
    done: bool,
}

impl<'a> Iterator for GeckoIter<'a> {
    type Item = GeckoCode<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        let rem = self.bytes.get(self.offset..)?;
        if rem.len() < 8 {
            self.done = true;
            return None;
        }
        let kind = rem[0];
        let word0 = u32::from_be_bytes([rem[0], rem[1], rem[2], rem[3]]);
        let word1 = u32::from_be_bytes([rem[4], rem[5], rem[6], rem[7]]);
        let address = 0x8000_0000u32 | (word0 & 0x01FF_FFFF);

        match kind {
            0xF0 => {
                self.done = true;
                Some(GeckoCode::End)
            }
            0x00 | 0x01 => {
                self.offset += 8;
                Some(GeckoCode::Write8 {
                    address,
                    value: (word1 & 0xFF) as u8,
                    repeat: (word1 >> 16) as u16,
                })
            }
            0x02 | 0x03 => {
                self.offset += 8;
                Some(GeckoCode::Write16 {
                    address,
                    value: (word1 & 0xFFFF) as u16,
                    repeat: (word1 >> 16) as u16,
                })
            }
            0x04 | 0x05 => {
                self.offset += 8;
                Some(GeckoCode::Write32 { address, value: word1 })
            }
            0x06 | 0x07 => {
                let raw_len = word1 as usize;
                let Some(padded) = raw_len.checked_add(7).map(|n| n & !7usize) else {
                    let off = self.offset;
                    self.done = true;
                    return Some(GeckoCode::Stopped { kind, offset: off });
                };
                let Some(total) = 8usize.checked_add(padded) else {
                    let off = self.offset;
                    self.done = true;
                    return Some(GeckoCode::Stopped { kind, offset: off });
                };
                if total > rem.len() {
                    let off = self.offset;
                    self.done = true;
                    return Some(GeckoCode::Stopped { kind, offset: off });
                }
                let data = &rem[8..8 + raw_len];
                self.offset += total;
                Some(GeckoCode::PatchBytes { address, data })
            }
            0xC2 | 0xC3 => {
                let lines = word1;
                let Some(payload_len) = (lines as usize).checked_mul(8) else {
                    let off = self.offset;
                    self.done = true;
                    return Some(GeckoCode::Stopped { kind, offset: off });
                };
                let Some(total) = 8usize.checked_add(payload_len) else {
                    let off = self.offset;
                    self.done = true;
                    return Some(GeckoCode::Stopped { kind, offset: off });
                };
                if total > rem.len() {
                    let off = self.offset;
                    self.done = true;
                    return Some(GeckoCode::Stopped { kind, offset: off });
                }
                let code = &rem[8..total];
                self.offset += total;
                Some(GeckoCode::InsertAsm { address, lines, code })
            }
            _ => {
                let off = self.offset;
                self.done = true;
                Some(GeckoCode::Stopped { kind, offset: off })
            }
        }
    }
}

/// Returns `true` if `bytes` contains a 32-bit Gecko write (`04`/`05`) at `address`.
#[must_use]
pub fn gecko_has_write(bytes: &[u8], address: u32) -> bool {
    GeckoCodeList::new(bytes).has_write(address)
}
