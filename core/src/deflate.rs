//! Deflate (RFC 1951), of the core's own since the core takes no crates:
//! for the compressed parts of snapshots, and in a zlib stream (RFC 1950)
//! for the PNG and PDF files the printer's sheets are exported as.
//!
//! The compressor writes one block with the fixed Huffman codes, after
//! LZ77 over a 32 KB window with hash chains: simple, and for printed
//! pages, mostly paper with runs of the same bytes, close to what the
//! dynamic codes would give. The decompressor reads any deflate stream.

/// Matches are 3 to 258 bytes long, up to 32 KB back.
const MIN_MATCH: usize = 3;
const MAX_MATCH: usize = 258;
const WINDOW: usize = 1 << 15;
const HASH_BITS: u32 = 15;
/// How many earlier places with the same hash are tried.
const CHAIN: usize = 32;

/// Length codes 257-285: the shortest length of each, and its extra bits.
const LENGTH_BASE: [u16; 29] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LENGTH_EXTRA: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
/// Distance codes 0-29.
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];

/// Writes bits from the least significant up, as deflate packs them.
struct Bits {
    out: Vec<u8>,
    acc: u32,
    n: u32,
}

impl Bits {
    fn put(&mut self, value: u32, count: u32) {
        self.acc |= value << self.n;
        self.n += count;
        while self.n >= 8 {
            self.out.push(self.acc as u8);
            self.acc >>= 8;
            self.n -= 8;
        }
    }

    /// A Huffman code, which goes most significant bit first.
    fn code(&mut self, code: u32, count: u32) {
        self.put(code.reverse_bits() >> (32 - count), count);
    }

    /// Symbol `s` of the fixed literal/length code.
    fn symbol(&mut self, s: u32) {
        match s {
            0..=143 => self.code(0x30 + s, 8),
            144..=255 => self.code(0x190 + s - 144, 9),
            256..=279 => self.code(s - 256, 7),
            _ => self.code(0xC0 + s - 280, 8),
        }
    }

    fn finish(mut self) -> Vec<u8> {
        if self.n > 0 {
            self.out.push(self.acc as u8);
        }
        self.out
    }
}

fn hash(b: &[u8]) -> usize {
    let v = b[0] as u32 | (b[1] as u32) << 8 | (b[2] as u32) << 16;
    (v.wrapping_mul(0x9E37_79B1) >> (32 - HASH_BITS)) as usize
}

/// `data` as a raw deflate stream.
pub fn deflate(data: &[u8]) -> Vec<u8> {
    let mut bits = Bits { out: Vec::with_capacity(data.len() / 4 + 16), acc: 0, n: 0 };
    bits.put(1, 1); // the last block
    bits.put(1, 2); // fixed codes
    let mut head = vec![u32::MAX; 1 << HASH_BITS];
    let mut prev = vec![u32::MAX; WINDOW];
    let insert = |head: &mut Vec<u32>, prev: &mut Vec<u32>, i: usize| {
        let h = hash(&data[i..]);
        prev[i % WINDOW] = head[h];
        head[h] = i as u32;
    };
    let mut i = 0;
    while i < data.len() {
        let (mut best, mut at) = (0, 0);
        if i + MIN_MATCH <= data.len() {
            let limit = MAX_MATCH.min(data.len() - i);
            let mut candidate = head[hash(&data[i..])];
            for _ in 0..CHAIN {
                let c = candidate as usize;
                if candidate == u32::MAX || c >= i || i - c > WINDOW {
                    break;
                }
                if data[c + best.min(limit - 1)] == data[i + best.min(limit - 1)] {
                    let len = data[c..c + limit].iter().zip(&data[i..i + limit]).take_while(|(a, b)| a == b).count();
                    if len > best {
                        (best, at) = (len, c);
                        if len == limit {
                            break;
                        }
                    }
                }
                candidate = prev[c % WINDOW];
            }
        }
        if best >= MIN_MATCH {
            let code = LENGTH_BASE.iter().rposition(|&b| b as usize <= best).unwrap();
            bits.symbol(257 + code as u32);
            bits.put((best - LENGTH_BASE[code] as usize) as u32, LENGTH_EXTRA[code] as u32);
            let distance = i - at;
            let code = DIST_BASE.iter().rposition(|&b| b as usize <= distance).unwrap();
            bits.code(code as u32, 5);
            bits.put((distance - DIST_BASE[code] as usize) as u32, DIST_EXTRA[code] as u32);
            for j in i..(i + best).min(data.len().saturating_sub(MIN_MATCH - 1)) {
                insert(&mut head, &mut prev, j);
            }
            i += best;
        } else {
            if i + MIN_MATCH <= data.len() {
                insert(&mut head, &mut prev, i);
            }
            bits.symbol(data[i] as u32);
            i += 1;
        }
    }
    bits.symbol(256);
    bits.finish()
}

/// `data` as a zlib stream: a header, the deflate stream, the Adler-32.
pub fn zlib(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    out.extend_from_slice(&deflate(data));
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

/// Reads bits as deflate packs them, from the least significant up.
struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    acc: u32,
    n: u32,
}

impl BitReader<'_> {
    /// The next `count` bits, at most 16.
    fn bits(&mut self, count: u32) -> Option<u32> {
        while self.n < count {
            self.acc |= (*self.data.get(self.pos)? as u32) << self.n;
            self.pos += 1;
            self.n += 8;
        }
        let v = self.acc & ((1 << count) - 1);
        self.acc >>= count;
        self.n -= count;
        Some(v)
    }
}

/// A canonical Huffman code: how many codes there are of each length, and
/// the symbols in the order of their codes.
struct Huffman {
    count: [u16; 16],
    symbol: [u16; 288],
}

impl Huffman {
    /// The code with these lengths of the symbols' codes (0 for a symbol
    /// not used), or `None` if there are more codes than the lengths allow.
    fn new(lengths: &[u8]) -> Option<Huffman> {
        let mut h = Huffman { count: [0; 16], symbol: [0; 288] };
        for &len in lengths {
            h.count[len as usize] += 1;
        }
        let mut left = 1i32;
        let mut offset = [0u16; 16];
        for len in 1..16 {
            left = (left << 1) - h.count[len] as i32;
            if left < 0 {
                return None;
            }
            offset[len] = if len == 1 { 0 } else { offset[len - 1] + h.count[len - 1] };
        }
        for (s, &len) in lengths.iter().enumerate() {
            if len != 0 {
                h.symbol[offset[len as usize] as usize] = s as u16;
                offset[len as usize] += 1;
            }
        }
        Some(h)
    }

    /// The next symbol, its code read a bit at a time, most significant
    /// first.
    fn decode(&self, r: &mut BitReader) -> Option<usize> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for len in 1..16 {
            code |= r.bits(1)? as i32;
            let count = self.count[len] as i32;
            if code - first < count {
                return Some(self.symbol[(index + code - first) as usize] as usize);
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        None
    }
}

/// The order in which a dynamic block gives the code length code's lengths.
const LENGTH_ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

/// The `size` bytes a raw deflate stream holds, or `None` if it is not a
/// deflate stream, would make more or fewer bytes, or leaves bytes over.
pub fn inflate(stream: &[u8], size: usize) -> Option<Vec<u8>> {
    let mut r = BitReader { data: stream, pos: 0, acc: 0, n: 0 };
    let mut out = Vec::with_capacity(size);
    loop {
        let last = r.bits(1)? == 1;
        match r.bits(2)? {
            0 => {
                // Stored: from the next byte, the length, its complement and the bytes.
                r.bits(r.n % 8)?;
                let len = r.bits(16)? as usize;
                if r.bits(16)? as usize != !len & 0xFFFF || out.len() + len > size {
                    return None;
                }
                for _ in 0..len {
                    out.push(r.bits(8)? as u8);
                }
            }
            1 => {
                let mut lengths = [8u8; 288];
                lengths[144..256].fill(9);
                lengths[256..280].fill(7);
                codes(&mut r, &mut out, size, &Huffman::new(&lengths)?, &Huffman::new(&[5; 30])?)?;
            }
            2 => {
                let (literals, distances) = (r.bits(5)? as usize + 257, r.bits(5)? as usize + 1);
                let mut lengths = [0u8; 19];
                for &s in &LENGTH_ORDER[..r.bits(4)? as usize + 4] {
                    lengths[s] = r.bits(3)? as u8;
                }
                let code_lengths = Huffman::new(&lengths)?;
                let mut lengths = [0u8; 320];
                let mut i = 0;
                while i < literals + distances {
                    let (value, repeat) = match code_lengths.decode(&mut r)? {
                        s @ 0..=15 => (s as u8, 1),
                        16 => (lengths[i.checked_sub(1)?], 3 + r.bits(2)?),
                        17 => (0, 3 + r.bits(3)?),
                        _ => (0, 11 + r.bits(7)?),
                    };
                    let end = i + repeat as usize;
                    lengths.get_mut(i..end).filter(|_| end <= literals + distances)?.fill(value);
                    i = end;
                }
                if literals > 286 || distances > 30 || lengths[256] == 0 {
                    return None;
                }
                let lit = Huffman::new(&lengths[..literals])?;
                codes(&mut r, &mut out, size, &lit, &Huffman::new(&lengths[literals..literals + distances])?)?;
            }
            _ => return None,
        }
        if last {
            return (out.len() == size && r.pos == stream.len()).then_some(out);
        }
    }
}

/// A block's literals and matches, up to its end code.
fn codes(r: &mut BitReader, out: &mut Vec<u8>, size: usize, lit: &Huffman, dist: &Huffman) -> Option<()> {
    loop {
        match lit.decode(r)? {
            s @ 0..=255 if out.len() < size => out.push(s as u8),
            256 => return Some(()),
            s @ 257..=285 => {
                let c = s - 257;
                let len = LENGTH_BASE[c] as usize + r.bits(LENGTH_EXTRA[c] as u32)? as usize;
                let d = dist.decode(r)?;
                let distance = *DIST_BASE.get(d)? as usize + r.bits(*DIST_EXTRA.get(d)? as u32)? as usize;
                if distance > out.len() || out.len() + len > size {
                    return None;
                }
                for _ in 0..len {
                    out.push(out[out.len() - distance]);
                }
            }
            _ => return None,
        }
    }
}

pub fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for chunk in data.chunks(5552) {
        for &x in chunk {
            a += x as u32;
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    b << 16 | a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let mut text = b"The Juku E5104 prints on an Epson FX-800. ".repeat(50);
        text.extend((0..5000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8));
        text.extend(std::iter::repeat_n(255, 100_000));
        text.extend(b"xyz");
        for data in [&b""[..], b"a", b"ab", b"aaaa", &text] {
            assert_eq!(inflate(&deflate(data), data.len()).as_deref(), Some(data));
        }
        assert!(deflate(&text).len() < 8000);
        let z = zlib(b"abc");
        assert_eq!(z[..2], [0x78, 0x01]);
        assert_eq!((z[0] as u32 * 256 + z[1] as u32) % 31, 0);
        assert_eq!(z[z.len() - 4..], adler32(b"abc").to_be_bytes());
    }

    /// 300 bytes of `acgt` from xorshift32, as Python's zlib deflates them
    /// at level 9: one block with dynamic codes.
    const DYNAMIC: [u8; 122] = [
        0x2D, 0x8F, 0xC1, 0x0D, 0xC0, 0x30, 0x0C, 0x02, 0x67, 0xB5, 0x78, 0xB0, 0x00, 0xFB, 0xAB, 0x1C, 0x69, 0x95, 0x5A, 0x0E, 0x38, 0x80, 0x25,
        0x45, 0x67, 0xEB, 0x92, 0x56, 0xDD, 0x01, 0xB4, 0x6F, 0x1B, 0xE7, 0x0A, 0x94, 0x75, 0xE4, 0x24, 0xC5, 0xCA, 0x3E, 0xF0, 0x7A, 0xF3, 0x05,
        0x5A, 0x9C, 0x3E, 0xB4, 0xA0, 0x0C, 0x17, 0x5A, 0x84, 0xFB, 0x6F, 0x06, 0x45, 0xB4, 0x85, 0x85, 0x6B, 0xC5, 0xB5, 0xC5, 0x03, 0x66, 0xFE,
        0x70, 0x91, 0xA2, 0xA4, 0x06, 0x22, 0x07, 0x87, 0x0E, 0x19, 0x5B, 0xBC, 0x0C, 0xCB, 0xB7, 0xAF, 0xDC, 0x6C, 0xC4, 0x1A, 0x87, 0x3D, 0x5A,
        0x8C, 0x35, 0x3F, 0x94, 0x97, 0xDB, 0x2C, 0xD0, 0xE7, 0xC9, 0x96, 0xB1, 0x9F, 0xBC, 0xD0, 0xAE, 0x65, 0xB1, 0xD9, 0xE7, 0x0F, 0x50, 0x2B,
        0xC6, 0xD9, 0x6A, 0x8A, 0x64, 0xF8, 0x00,
    ];

    fn acgt() -> Vec<u8> {
        let mut x = 1u32;
        (0..300)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                b"acgt"[x as usize & 3]
            })
            .collect()
    }

    #[test]
    fn inflates_dynamic_and_stored_blocks() {
        assert_eq!(inflate(&DYNAMIC, 300), Some(acgt()));
        // Stored: the length 5, its complement, the bytes.
        assert_eq!(inflate(&[0x01, 5, 0, 0xFA, 0xFF, b'J', b'U', b'K', b'U', b'!'], 5).as_deref(), Some(&b"JUKU!"[..]));
        assert_eq!(inflate(&[0x01, 5, 0, 0xFA, 0xFE, b'J', b'U', b'K', b'U', b'!'], 5), None, "a bad complement");
    }

    /// A stream that is cut short, damaged, too long or for another size
    /// gives `None`, never a panic or more than the size.
    #[test]
    fn refuses_bad_streams() {
        let data = acgt();
        for stream in [DYNAMIC.to_vec(), deflate(&data)] {
            assert_eq!(inflate(&stream, 299), None, "too short a size");
            assert_eq!(inflate(&stream, 301), None, "too long a size");
            assert_eq!(inflate(&[&stream[..], &[0]].concat(), 300), None, "a byte over");
            for len in 0..stream.len() {
                assert_eq!(inflate(&stream[..len], 300), None, "cut to {len}");
            }
            for bit in 0..stream.len() * 8 {
                let mut bad = stream.clone();
                bad[bit / 8] ^= 1 << (bit % 8);
                if let Some(out) = inflate(&bad, 300) {
                    assert_eq!(out.len(), 300);
                }
            }
        }
        assert_eq!(inflate(&[0x07], 0), None, "block type 3");
    }
}
