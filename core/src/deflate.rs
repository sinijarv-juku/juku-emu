//! Deflate (RFC 1951) in a zlib stream (RFC 1950), of the core's own, for
//! the PNG and PDF files the printer's sheets are exported as.
//!
//! One block with the fixed Huffman codes, after LZ77 over a 32 KB window
//! with hash chains: simple, and for printed pages, mostly paper with runs
//! of the same bytes, close to what the dynamic codes would give.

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

    /// Reads bits as deflate packs them.
    struct Reader<'a> {
        data: &'a [u8],
        pos: usize,
    }

    impl Reader<'_> {
        fn bits(&mut self, n: u32) -> u32 {
            let mut v = 0;
            for k in 0..n {
                let bit = self.data[self.pos / 8] >> (self.pos % 8) & 1;
                v |= (bit as u32) << k;
                self.pos += 1;
            }
            v
        }

        /// A fixed-code symbol, most significant bit first.
        fn symbol(&mut self) -> u32 {
            let mut code = 0;
            for len in 1..=9 {
                code = code << 1 | self.bits(1);
                match (len, code) {
                    (7, 0..=23) => return code + 256,
                    (8, 0x30..=0xBF) => return code - 0x30,
                    (8, 0xC0..=0xC7) => return code - 0xC0 + 280,
                    (9, 0x190..=0x1FF) => return code - 0x190 + 144,
                    _ => {}
                }
            }
            panic!("not a fixed code");
        }
    }

    /// Inflates one block of fixed codes, as `deflate` writes.
    fn inflate(data: &[u8]) -> Vec<u8> {
        let mut r = Reader { data, pos: 0 };
        assert_eq!(r.bits(3), 0b011);
        let mut out: Vec<u8> = Vec::new();
        loop {
            let s = r.symbol();
            match s {
                0..=255 => out.push(s as u8),
                256 => return out,
                _ => {
                    let c = (s - 257) as usize;
                    let len = LENGTH_BASE[c] as usize + r.bits(LENGTH_EXTRA[c] as u32) as usize;
                    let mut d = 0;
                    for _ in 0..5 {
                        d = d << 1 | r.bits(1) as usize;
                    }
                    let distance = DIST_BASE[d] as usize + r.bits(DIST_EXTRA[d] as u32) as usize;
                    for _ in 0..len {
                        out.push(out[out.len() - distance]);
                    }
                }
            }
        }
    }

    #[test]
    fn round_trip() {
        let mut text = b"The Juku E5104 prints on an Epson FX-800. ".repeat(50);
        text.extend((0..5000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8));
        text.extend(std::iter::repeat_n(255, 100_000));
        text.extend(b"xyz");
        for data in [&b""[..], b"a", b"ab", b"aaaa", &text] {
            assert_eq!(inflate(&deflate(data)), data);
        }
        assert!(deflate(&text).len() < 8000);
        let z = zlib(b"abc");
        assert_eq!(z[..2], [0x78, 0x01]);
        assert_eq!((z[0] as u32 * 256 + z[1] as u32) % 31, 0);
        assert_eq!(z[z.len() - 4..], adler32(b"abc").to_be_bytes());
    }
}
