//! 16 kHz mono speech as FLAC, about half of what it takes as WAV and without losing anything: what is sent to be
//! transcribed elsewhere. Fixed predictors and Rice codes (RFC 9639), which is all speech needs.

/// Samples in a frame.
const BLOCK: usize = 4096;
/// The residual is coded in up to 2^this parts.
const PARTS: u32 = 4;

#[derive(Default)]
struct Bits {
    out: Vec<u8>,
    acc: u64,
    n: u32,
}

impl Bits {
    /// The low `n` bits of `v`, 32 at most.
    fn put(&mut self, v: u32, n: u32) {
        if n == 0 {
            return;
        }
        self.acc = (self.acc << n) | (v as u64 & ((1u64 << n) - 1));
        self.n += n;
        while self.n >= 8 {
            self.n -= 8;
            self.out.push((self.acc >> self.n) as u8);
        }
    }

    fn zeros(&mut self, mut n: u32) {
        while n > 0 {
            let k = n.min(32);
            self.put(0, k);
            n -= k;
        }
    }

    fn align(&mut self) {
        if self.n > 0 {
            self.put(0, 8 - self.n);
        }
    }
}

fn crc(data: &[u8], width: u32, poly: u32) -> u32 {
    let (top, mask) = (1u32 << (width - 1), (1u32 << width) - 1);
    data.iter().fold(0, |c, b| (0..8).fold(c ^ ((*b as u32) << (width - 8)), |c, _| if c & top != 0 { (c << 1) ^ poly } else { c << 1 }) & mask)
}

/// The frame's number, as UTF-8 would write it.
fn number(b: &mut Bits, n: u32) {
    if n < 0x80 {
        return b.put(n, 8);
    }
    let more = [0x800u32, 0x1_0000, 0x20_0000, 0x400_0000].iter().take_while(|top| n >= **top).count() as u32 + 1;
    b.put((0xFF00 >> (more + 1)) & 0xFF | (n >> (6 * more)), 8);
    for i in (0..more).rev() {
        b.put(0x80 | ((n >> (6 * i)) & 0x3F), 8);
    }
}

fn zigzag(v: i32) -> u32 {
    ((v << 1) ^ (v >> 31)) as u32
}

/// The best Rice parameter of a part, and the bits it takes.
fn rice(part: &[i32]) -> (u32, u64) {
    let sum: u64 = part.iter().map(|v| zigzag(*v) as u64).sum();
    let guess = (sum / part.len().max(1) as u64).max(1).ilog2();
    (guess.saturating_sub(1)..=(guess + 1).min(14))
        .map(|k| (k, part.iter().map(|v| (zigzag(*v) >> k) as u64 + 1 + k as u64).sum::<u64>()))
        .min_by_key(|x| x.1)
        .unwrap_or((0, 0))
}

fn subframe(b: &mut Bits, s: &[i16]) {
    if s.iter().all(|v| *v == s[0]) {
        b.put(0, 8);
        return b.put(s[0] as u16 as u32, 16);
    }
    // The differences of the differences, up to four times: whichever ends up smallest.
    let mut best: (u64, usize, Vec<i32>) = (u64::MAX, 0, vec![]);
    let mut d: Vec<i32> = s.iter().map(|v| *v as i32).collect();
    for order in 0..=4.min(s.len() - 1) {
        if order > 0 {
            d = d.windows(2).map(|w| w[1] - w[0]).collect();
        }
        let size = d.iter().map(|v| v.unsigned_abs() as u64).sum();
        if size < best.0 {
            best = (size, order, d.clone());
        }
    }
    let (_, order, d) = best;
    let split = |p: u32| -> Vec<&[i32]> {
        let len = s.len() >> p;
        let first = len - order;
        std::iter::once(&d[..first]).chain(d[first..].chunks(len)).collect()
    };
    let coded = (0..=PARTS)
        .filter(|p| s.len().is_multiple_of(1 << p) && (s.len() >> p) > order)
        .map(|p| {
            let k: Vec<(u32, u64)> = split(p).into_iter().map(rice).collect();
            (p, k.iter().map(|x| x.1 + 4).sum::<u64>(), k)
        })
        .min_by_key(|x| x.1);
    let Some((p, _, ks)) = coded.filter(|c| c.1 < s.len() as u64 * 16) else {
        // Noise: as it is.
        b.put(0b10, 8);
        return s.iter().for_each(|v| b.put(*v as u16 as u32, 16));
    };
    b.put((0b1000 | order as u32) << 1, 8);
    s[..order].iter().for_each(|v| b.put(*v as u16 as u32, 16));
    b.put(p, 6);
    for (part, (k, _)) in split(p).into_iter().zip(ks) {
        b.put(k, 4);
        for v in part {
            let z = zigzag(*v);
            b.zeros(z >> k);
            b.put(1, 1);
            b.put(z, k);
        }
    }
}

/// A whole FLAC file of `rate` Hz, one channel.
pub fn encode(rate: u32, samples: &[i16]) -> Vec<u8> {
    let mut b = Bits { out: Vec::with_capacity(samples.len() + 64), ..Default::default() };
    b.out.extend_from_slice(b"fLaC");
    b.put(0x80, 8);
    b.put(34, 24);
    b.put(BLOCK as u32, 16);
    b.put(BLOCK as u32, 16);
    b.zeros(48);
    b.put(rate, 20);
    b.put(0, 3);
    b.put(15, 5);
    b.put(0, 4);
    b.put(samples.len() as u32, 32);
    // No checksum of the whole: each frame has its own.
    b.zeros(128);
    for (i, s) in samples.chunks(BLOCK).enumerate() {
        let start = b.out.len();
        b.put(0xFFF8, 16);
        // Its length, at the end of the header; the rate, in the first header.
        b.put(0x70, 8);
        b.put(0x08, 8);
        number(&mut b, i as u32);
        b.put(s.len() as u32 - 1, 16);
        let c = crc(&b.out[start..], 8, 0x07);
        b.put(c, 8);
        subframe(&mut b, s);
        b.align();
        let c = crc(&b.out[start..], 16, 0x8005);
        b.put(c, 16);
    }
    b.out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Read back what [`encode`] writes, and only that.
    fn decode(f: &[u8]) -> Vec<i16> {
        let total = u32::from_be_bytes(f[22..26].try_into().unwrap()) as usize;
        let (mut at, mut out) = (42usize, Vec::new());
        while out.len() < total {
            let start = at;
            assert_eq!(f[at..at + 4], [0xFF, 0xF8, 0x70, 0x08]);
            at += 4 + f[at + 4].leading_ones().max(1) as usize;
            let n = u16::from_be_bytes([f[at], f[at + 1]]) as usize + 1;
            assert_eq!(f[at + 2] as u32, crc(&f[start..at + 2], 8, 0x07));
            let mut bit = (at + 3) * 8;
            let mut get = |n: u32| (0..n).fold(0u32, |v, _| {
                let b = (f[bit / 8] >> (7 - bit % 8)) & 1;
                bit += 1;
                (v << 1) | b as u32
            });
            let mut s: Vec<i32> = vec![];
            let kind = get(8) >> 1;
            match kind {
                0 => s = vec![get(16) as i16 as i32; n],
                1 => s.extend((0..n).map(|_| get(16) as i16 as i32)),
                _ => {
                    let order = (kind & 7) as usize;
                    s.extend((0..order).map(|_| get(16) as i16 as i32));
                    let p = get(6);
                    for part in 0..1usize << p {
                        let k = get(4);
                        for _ in 0..(n >> p) - if part == 0 { order } else { 0 } {
                            let mut q = 0;
                            while get(1) == 0 {
                                q += 1;
                            }
                            let z = (q << k) | get(k);
                            let r = (z >> 1) as i32 ^ -((z & 1) as i32);
                            let l = s.len();
                            let a = |i: usize| s[l - i];
                            let guess = match order { 0 => 0, 1 => a(1), 2 => 2 * a(1) - a(2), 3 => 3 * a(1) - 3 * a(2) + a(3), _ => 4 * a(1) - 6 * a(2) + 4 * a(3) - a(4) };
                            s.push(guess + r);
                        }
                    }
                }
            }
            at = bit.div_ceil(8);
            assert_eq!(u16::from_be_bytes([f[at], f[at + 1]]) as u32, crc(&f[start..at], 16, 0x8005));
            at += 2;
            out.extend(s.into_iter().map(|v| v as i16));
        }
        assert_eq!(at, f.len());
        out
    }

    #[test]
    fn nothing_is_lost() {
        let mut x = 1u32;
        let mut noise = move || {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 16) as i16
        };
        let voice: Vec<i16> = (0..700_003).map(|i| ((i as f32 * 0.05).sin() * 9000.0 * (i as f32 * 0.0004).sin()) as i16 + noise() / 256).collect();
        let f = encode(16_000, &voice);
        assert!(f.len() < voice.len() * 5 / 4, "{} of {}", f.len(), voice.len() * 2);
        assert!(decode(&f) == voice);
        for s in [vec![], vec![0; 9000], vec![5], vec![1, -1], (0..5000).map(|_| noise()).collect(), (0..4097).map(|i| if i % 2 == 0 { i16::MAX } else { i16::MIN }).collect()] {
            assert!(decode(&encode(16_000, &s)) == s);
        }
        if let Some(p) = std::env::var_os("FOLIO_TEST_FLAC") {
            std::fs::write(p, &f).unwrap();
        }
    }
}
