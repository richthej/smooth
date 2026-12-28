//! The packing inside zip files (RFC 1951), both ways.
use std::io::{Error, ErrorKind, Read, Result};

/// How far back a match may lie.
pub const WINDOW: usize = 32768;
const LONGEST: usize = 258;
const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

/// A checksum over what is in a file; begin with 0.
pub fn crc(start: u32, data: &[u8]) -> u32 {
    const T: [[u32; 256]; 8] = {
        let mut t = [[0; 256]; 8];
        let mut i = 0;
        while i < 256 {
            let (mut c, mut k) = (i as u32, 0);
            while k < 8 {
                c = if c & 1 == 1 { 0xedb8_8320 ^ c >> 1 } else { c >> 1 };
                k += 1;
            }
            t[0][i] = c;
            i += 1;
        }
        i = 0;
        while i < 256 {
            let mut k = 1;
            while k < 8 {
                t[k][i] = t[k - 1][i] >> 8 ^ t[0][(t[k - 1][i] & 255) as usize];
                k += 1;
            }
            i += 1;
        }
        t
    };
    let mut c = !start;
    let (eights, rest) = data.as_chunks::<8>();
    for b in eights {
        let x = u64::from_le_bytes(*b) ^ c as u64;
        c = (0..8).fold(0, |a, k| a ^ T[7 - k][(x >> (8 * k) & 255) as usize]);
    }
    for b in rest {
        c = T[0][((c ^ *b as u32) & 255) as usize] ^ c >> 8;
    }
    !c
}

#[derive(Default)]
struct Bits {
    out: Vec<u8>,
    buf: u64,
    n: u32,
}
impl Bits {
    /// Up to 32 bits.
    fn put(&mut self, v: u32, n: u32) {
        self.buf |= (v as u64) << self.n;
        self.n += n;
        if self.n >= 32 {
            self.out.extend_from_slice(&(self.buf as u32).to_le_bytes());
            self.buf >>= 32;
            self.n -= 32;
        }
    }
    fn align(&mut self) {
        while self.n > 0 {
            self.out.push(self.buf as u8);
            self.buf >>= 8;
            self.n = self.n.saturating_sub(8);
        }
    }
    fn stored(&mut self, data: &[u8], last: bool) {
        let n = data.len().div_ceil(65535).max(1);
        for i in 0..n {
            let part = &data[i * 65535..data.len().min((i + 1) * 65535)];
            self.put((last && i + 1 == n) as u32, 3);
            self.align();
            self.out.extend_from_slice(&(part.len() as u16).to_le_bytes());
            self.out.extend_from_slice(&(!(part.len() as u16)).to_le_bytes());
            self.out.extend_from_slice(part);
        }
    }
}

/// How many bits each symbol gets, none more than `max`.
fn lengths(freq: &[u32], max: usize) -> Vec<u8> {
    let mut leaves: Vec<(u32, usize)> = freq.iter().enumerate().filter(|f| *f.1 > 0).map(|(i, f)| (*f, i)).collect();
    // One code alone would be an incomplete tree, and not everyone reads those.
    for i in 0..2 {
        if leaves.len() < 2 && !leaves.iter().any(|l| l.1 == i) {
            leaves.push((1, i));
        }
    }
    leaves.sort_unstable();
    let n = leaves.len();
    let mut w: Vec<u64> = leaves.iter().map(|l| l.0 as u64).collect();
    let mut parent = vec![0; 2 * n - 1];
    let (mut a, mut b) = (0, n);
    for k in n..2 * n - 1 {
        let mut sum = 0;
        for _ in 0..2 {
            let x = if a < n && (b >= k || w[a] <= w[b]) { &mut a } else { &mut b };
            sum += w[*x];
            parent[*x] = k;
            *x += 1;
        }
        w.push(sum);
    }
    let mut depth = vec![0usize; 2 * n - 1];
    for k in (0..2 * n - 2).rev() {
        depth[k] = depth[parent[k]] + 1;
    }
    let mut count = vec![0u32; max + 1];
    depth[..n].iter().for_each(|d| count[(*d).min(max)] += 1);
    let mut total: u32 = (1..=max).map(|l| count[l] << (max - l)).sum();
    while total > 1 << max {
        count[max] -= 1;
        if let Some(l) = (1..max).rev().find(|l| count[*l] > 0) {
            count[l] -= 1;
            count[l + 1] += 2;
        }
        total -= 1;
    }
    let mut out = vec![0; freq.len().max(2)];
    let mut next = leaves.iter();
    for l in (1..=max).rev() {
        for (_, s) in next.by_ref().take(count[l] as usize) {
            out[*s] = l as u8;
        }
    }
    out
}
/// The codes for these lengths, with their bits in the order they are written.
fn codes(lens: &[u8]) -> Vec<u32> {
    let mut count = [0u32; 16];
    lens.iter().for_each(|l| count[*l as usize] += 1);
    count[0] = 0;
    let mut next = [0u32; 16];
    for l in 1..16 {
        next[l] = (next[l - 1] + count[l - 1]) << 1;
    }
    lens.iter()
        .map(|l| match *l as usize {
            0 => 0,
            l => {
                next[l] += 1;
                (next[l] - 1).reverse_bits() >> (32 - l)
            }
        })
        .collect()
}
/// Symbol, how many more bits, and what they are.
fn length_code(len: usize) -> (usize, u32, u32) {
    let x = len as u32 - 3;
    if len == LONGEST {
        (285, 0, 0)
    } else if x < 8 {
        (257 + x as usize, 0, 0)
    } else {
        let b = x.ilog2();
        (257 + (4 * (b - 1) + (x >> (b - 2) & 3)) as usize, b - 2, x & ((1 << (b - 2)) - 1))
    }
}
fn distance_code(d: u32) -> (usize, u32, u32) {
    let x = d - 1;
    if x < 4 {
        (x as usize, 0, 0)
    } else {
        let b = x.ilog2();
        ((2 * b + (x >> (b - 1) & 1)) as usize, b - 1, x & ((1 << (b - 1)) - 1))
    }
}
fn fixed() -> (Vec<u8>, Vec<u8>) {
    (
        (0..288)
            .map(|i| {
                if i < 144 {
                    8
                } else if i < 256 {
                    9
                } else if i < 280 {
                    7
                } else {
                    8
                }
            })
            .collect(),
        vec![5; 30],
    )
}

const MATCH: u32 = 1 << 31;
fn unmatch(t: u32) -> (usize, u32) {
    ((t >> 16 & 0x1ff) as usize, (t & 0xffff) + 1)
}
fn block(o: &mut Bits, tokens: &[u32], raw: &[u8], last: bool) {
    let (mut lit, mut dist) = ([0u32; 286], [0u32; 30]);
    let mut extra = 0u64;
    for t in tokens {
        if t & MATCH == 0 {
            lit[*t as usize] += 1;
        } else {
            let (l, d) = unmatch(*t);
            let (a, b) = (length_code(l), distance_code(d));
            lit[a.0] += 1;
            dist[b.0] += 1;
            extra += (a.1 + b.1) as u64;
        }
    }
    lit[256] = 1;
    let (ll, dl) = (lengths(&lit, 15), lengths(&dist, 15));
    let nl = ll.iter().rposition(|l| *l > 0).unwrap_or(0).max(256) + 1;
    let nd = dl.iter().rposition(|l| *l > 0).unwrap_or(0) + 1;
    // Both rows of lengths one after the other, with runs written short.
    let row: Vec<u8> = [&ll[..nl], &dl[..nd]].concat();
    let mut runs: Vec<(usize, u32, u32)> = vec![];
    let mut i = 0;
    while i < row.len() {
        let n = row[i..].iter().take_while(|l| **l == row[i]).count();
        if row[i] == 0 && n >= 3 {
            let n = n.min(138);
            runs.push(if n < 11 { (17, 3, n as u32 - 3) } else { (18, 7, n as u32 - 11) });
            i += n;
        } else if i > 0 && row[i] == row[i - 1] && n >= 3 {
            let n = n.min(6);
            runs.push((16, 2, n as u32 - 3));
            i += n;
        } else {
            runs.push((row[i] as usize, 0, 0));
            i += 1;
        }
    }
    let mut cf = [0u32; 19];
    runs.iter().for_each(|r| cf[r.0] += 1);
    let cl = lengths(&cf, 7);
    let nc = ORDER.iter().rposition(|i| cl[*i] > 0).unwrap_or(0).max(3) + 1;
    let cost = |ll: &[u8], dl: &[u8]| -> u64 { extra + lit.iter().zip(ll).map(|(f, l)| *f as u64 * *l as u64).sum::<u64>() + dist.iter().zip(dl).map(|(f, l)| *f as u64 * *l as u64).sum::<u64>() };
    let own = cost(&ll, &dl) + 14 + 3 * nc as u64 + runs.iter().map(|r| cl[r.0] as u64 + r.1 as u64).sum::<u64>();
    let (fl, fd) = fixed();
    let plain = cost(&fl, &fd);
    let stored = 8 * raw.len() as u64 + 40 * (raw.len() as u64 / 65535 + 1);
    if stored < own.min(plain) {
        o.stored(raw, last);
        return;
    }
    let (ll, dl) = if plain <= own {
        o.put(last as u32 | 1 << 1, 3);
        (fl, fd)
    } else {
        o.put(last as u32 | 2 << 1, 3);
        o.put(nl as u32 - 257, 5);
        o.put(nd as u32 - 1, 5);
        o.put(nc as u32 - 4, 4);
        ORDER[..nc].iter().for_each(|i| o.put(cl[*i] as u32, 3));
        let cc = codes(&cl);
        for (s, n, v) in runs {
            o.put(cc[s], cl[s] as u32);
            o.put(v, n);
        }
        (ll, dl)
    };
    let (lc, dc) = (codes(&ll), codes(&dl));
    for t in tokens {
        if t & MATCH == 0 {
            o.put(lc[*t as usize], ll[*t as usize] as u32);
        } else {
            let (l, d) = unmatch(*t);
            let (s, n, v) = length_code(l);
            o.put(lc[s] | v << ll[s], ll[s] as u32 + n);
            let (s, n, v) = distance_code(d);
            o.put(dc[s] | v << dl[s], dl[s] as u32 + n);
        }
    }
    o.put(lc[256], ll[256] as u32);
}

struct Finder<'a> {
    b: &'a [u8],
    head: Vec<u32>,
    prev: Vec<u32>,
}
impl Finder<'_> {
    fn hash(&self, i: usize) -> usize {
        (u32::from_le_bytes([self.b[i], self.b[i + 1], self.b[i + 2], self.b[i + 3]]).wrapping_mul(0x9e37_79b1) >> 17) as usize
    }
    fn add(&mut self, i: usize) {
        if i + 4 <= self.b.len() {
            let h = self.hash(i);
            self.prev[i % WINDOW] = self.head[h];
            self.head[h] = i as u32 + 1;
        }
    }
    /// The longest match for what begins at `i`, if it is worth anything.
    fn find(&self, i: usize) -> (usize, usize) {
        let max = (self.b.len() - i).min(LONGEST);
        if max < 4 {
            return (0, 0);
        }
        let (mut best, mut dist) = (3, 0);
        let mut p = self.head[self.hash(i)] as usize;
        for _ in 0..32 {
            if p == 0 || p - 1 + WINDOW < i {
                break;
            }
            let c = p - 1;
            if self.b[c + best] == self.b[i + best] {
                let l = self.b[c..].iter().zip(&self.b[i..i + max]).take_while(|(x, y)| x == y).count();
                if l > best {
                    (best, dist) = (l, i - c);
                    if l == max || l >= 128 {
                        break;
                    }
                }
            }
            let next = self.prev[c % WINDOW] as usize;
            if next >= p {
                break;
            }
            p = next;
        }
        if dist == 0 {
            (0, 0)
        } else {
            (best, dist)
        }
    }
}

/// Pack `buf[from..]`. What is before `from`, at most `WINDOW`, is what went before it. The pieces
/// of one file can be packed at the same time and put one after the other; `last` ends it.
pub fn pack(buf: &[u8], from: usize, last: bool) -> Vec<u8> {
    let mut o = Bits::default();
    // Pictures and films are packed already: a look at the beginning saves the rest of the work.
    let n = buf.len() - from;
    const PROBE: usize = 64 << 10;
    if n > 2 * PROBE && squeeze(&buf[from..from + PROBE], 0).out.len() > PROBE - PROBE / 50 {
        let mid = from + n / 2;
        if squeeze(&buf[mid..mid + PROBE.min(buf.len() - mid)], 0).out.len() > PROBE - PROBE / 50 {
            o.stored(&buf[from..], last);
            if last {
                return o.out;
            }
        }
    }
    if o.out.is_empty() {
        o = squeeze_to(buf, from, last);
    }
    if last {
        o.align();
    } else {
        // An empty block makes it end with a whole byte.
        o.stored(&[], false);
    }
    o.out
}
fn squeeze(buf: &[u8], from: usize) -> Bits {
    squeeze_to(buf, from, false)
}
fn squeeze_to(buf: &[u8], from: usize, last: bool) -> Bits {
    let mut o = Bits { out: Vec::with_capacity((buf.len() - from) / 2 + 64), ..Default::default() };
    let mut f = Finder { b: buf, head: vec![0; 1 << 15], prev: vec![0; WINDOW] };
    (0..from).for_each(|i| f.add(i));
    const MOST: usize = 40_000;
    let mut tokens: Vec<u32> = Vec::with_capacity(MOST + 2);
    // Where the block began, and the match found one byte earlier, waiting for a better one.
    let (mut start, mut i, mut held) = (from, from, (0, 0));
    while i < buf.len() {
        let new = if held.0 >= 32 { (0, 0) } else { f.find(i) };
        f.add(i);
        if held.0 > 0 && new.0 <= held.0 {
            tokens.push(MATCH | (held.0 as u32) << 16 | (held.1 as u32 - 1));
            let end = i - 1 + held.0;
            (i + 1..end).for_each(|j| f.add(j));
            (i, held) = (end, (0, 0));
        } else {
            if held.0 > 0 {
                tokens.push(buf[i - 1] as u32);
            }
            held = new;
            if new.0 == 0 {
                tokens.push(buf[i] as u32);
            }
            i += 1;
        }
        if tokens.len() >= MOST && held.0 == 0 && i < buf.len() {
            block(&mut o, &tokens, &buf[start..i], false);
            tokens.clear();
            start = i;
        }
    }
    block(&mut o, &tokens, &buf[start..], last);
    o
}

const QUICK: u32 = 10;
struct Tree {
    /// For the next ten bits: symbol and length, or 0 if the code is longer.
    quick: Vec<u16>,
    count: [u16; 16],
    symbols: Vec<u16>,
}
fn bad(why: &str) -> Error {
    Error::new(ErrorKind::InvalidData, why)
}
impl Tree {
    fn new(lens: &[u8]) -> Result<Tree> {
        let mut count = [0u16; 16];
        lens.iter().for_each(|l| count[*l as usize] += 1);
        count[0] = 0;
        let mut left = 1i32;
        for c in &count[1..] {
            left = left * 2 - *c as i32;
            if left < 0 {
                return Err(bad("a code that can't be"));
            }
        }
        let mut at = [0u16; 16];
        for l in 1..16 {
            at[l] = at[l - 1] + count[l - 1];
        }
        let mut symbols = vec![0; lens.len()];
        for (s, l) in lens.iter().enumerate().filter(|x| *x.1 > 0) {
            symbols[at[*l as usize] as usize] = s as u16;
            at[*l as usize] += 1;
        }
        let mut quick = vec![0; 1 << QUICK];
        for ((s, l), c) in lens.iter().enumerate().zip(codes(lens)).filter(|x| x.0 .1 > &0 && *x.0 .1 as u32 <= QUICK) {
            (c as usize..1 << QUICK).step_by(1 << l).for_each(|i| quick[i] = (s as u16) << 4 | *l as u16);
        }
        Ok(Tree { quick, count, symbols })
    }
}
struct Input<'a, R> {
    r: &'a mut R,
    b: Vec<u8>,
    at: usize,
    len: usize,
    buf: u64,
    n: u32,
    /// Bits made up after the end, so that looking ahead is no mistake but using them is.
    over: u32,
}
impl<R: Read> Input<'_, R> {
    /// Have at least 48 bits.
    fn fill(&mut self) -> Result<()> {
        if self.at + 8 <= self.len {
            if let Some(b) = self.b[self.at..].first_chunk::<8>() {
                self.buf |= u64::from_le_bytes(*b) << self.n;
                self.at += ((63 - self.n) >> 3) as usize;
                self.n |= 56;
            }
            return Ok(());
        }
        while self.n < 48 {
            if self.at == self.len && self.over == 0 {
                (self.at, self.len) = (0, self.r.read(&mut self.b)?);
            }
            if self.at < self.len {
                self.buf |= (self.b[self.at] as u64) << self.n;
                self.at += 1;
            } else {
                if self.over > self.n {
                    return Err(ErrorKind::UnexpectedEof.into());
                }
                self.over += 8;
            }
            self.n += 8;
        }
        Ok(())
    }
    fn take(&mut self, n: u32) -> u32 {
        let v = (self.buf & ((1 << n) - 1)) as u32;
        self.buf >>= n;
        self.n -= n;
        v
    }
    /// Needs 15 bits to be there.
    fn symbol(&mut self, t: &Tree) -> Result<usize> {
        let q = t.quick[(self.buf & ((1 << QUICK) - 1)) as usize];
        if q > 0 {
            self.take((q & 15) as u32);
            return Ok((q >> 4) as usize);
        }
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for l in 1..16 {
            code |= self.take(1) as i32;
            let c = t.count[l] as i32;
            if code - c < first {
                return Ok(t.symbols[(index + code - first) as usize] as usize);
            }
            index += c;
            first = (first + c) << 1;
            code <<= 1;
        }
        Err(bad("a code that isn't known"))
    }
}
/// Unpack everything from `r`, handing it on bit by bit.
pub fn unpack(r: &mut impl Read, mut give: impl FnMut(&[u8]) -> Result<()>) -> Result<()> {
    let mut i = Input { r, b: vec![0; 64 << 10], at: 0, len: 0, buf: 0, n: 0, over: 0 };
    const FULL: usize = WINDOW + (128 << 10);
    let mut out = vec![0u8; FULL + LONGEST];
    // What is before the window's length in there is from earlier.
    let (mut p, mut total) = (WINDOW, 0u64);
    macro_rules! room {
        () => {
            if p >= FULL {
                give(&out[WINDOW..p])?;
                total += (p - WINDOW) as u64;
                out.copy_within(p - WINDOW..p, 0);
                p = WINDOW;
            }
        };
    }
    loop {
        i.fill()?;
        let last = i.take(1) == 1;
        let (lit, dist) = match i.take(2) {
            0 => {
                let odd = i.n % 8;
                i.take(odd);
                i.fill()?;
                let (len, not) = (i.take(16), i.take(16));
                if len != !not & 0xffff {
                    return Err(bad("a damaged block"));
                }
                for _ in 0..len {
                    if i.n < 8 {
                        i.fill()?;
                    }
                    room!();
                    out[p] = i.take(8) as u8;
                    p += 1;
                }
                if i.over > i.n {
                    return Err(ErrorKind::UnexpectedEof.into());
                }
                if last {
                    break;
                }
                continue;
            }
            1 => {
                let (l, d) = fixed();
                (Tree::new(&l)?, Tree::new(&d)?)
            }
            2 => {
                let (nl, nd, nc) = (i.take(5) as usize + 257, i.take(5) as usize + 1, i.take(4) as usize + 4);
                let mut cl = [0u8; 19];
                for o in &ORDER[..nc] {
                    i.fill()?;
                    cl[*o] = i.take(3) as u8;
                }
                let c = Tree::new(&cl)?;
                let mut row = Vec::with_capacity(nl + nd);
                while row.len() < nl + nd {
                    i.fill()?;
                    let (v, n) = match i.symbol(&c)? {
                        16 => (*row.last().ok_or_else(|| bad("nothing to repeat"))?, 3 + i.take(2)),
                        17 => (0, 3 + i.take(3)),
                        18 => (0, 11 + i.take(7)),
                        s => (s as u8, 1),
                    };
                    row.extend(std::iter::repeat_n(v, n as usize));
                }
                if row.len() > nl + nd || row[256] == 0 {
                    return Err(bad("a damaged list of codes"));
                }
                (Tree::new(&row[..nl])?, Tree::new(&row[nl..])?)
            }
            _ => return Err(bad("an unknown kind of block")),
        };
        loop {
            // 15 + 5 + 15 + 13 bits are the most that one step takes.
            i.fill()?;
            room!();
            let s = i.symbol(&lit)?;
            if s < 256 {
                out[p] = s as u8;
                p += 1;
                continue;
            }
            let len = match s {
                256 => break,
                285 => LONGEST,
                257..=264 => s - 254,
                265..=284 => {
                    let n = (s as u32 - 261) / 4;
                    3 + ((4 + (s - 261) % 4) << n) + i.take(n) as usize
                }
                _ => return Err(bad("an unknown length")),
            };
            let d = match i.symbol(&dist)? {
                d @ 0..=3 => d + 1,
                d @ 4..=29 => {
                    let n = d as u32 / 2 - 1;
                    1 + ((2 + d % 2) << n) + i.take(n) as usize
                }
                _ => return Err(bad("an unknown distance")),
            };
            if d as u64 > total + (p - WINDOW) as u64 {
                return Err(bad("something from before the beginning"));
            }
            if d >= len {
                out.copy_within(p - d..p - d + len, p);
            } else {
                (p..p + len).for_each(|k| out[k] = out[k - d]);
            }
            p += len;
        }
        if i.over > i.n {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        if last {
            break;
        }
    }
    give(&out[WINDOW..p])
}

#[cfg(test)]
mod tests {
    use super::*;
    fn back(z: &[u8]) -> Result<Vec<u8>> {
        let mut v = vec![];
        unpack(&mut &z[..], |b| {
            v.extend_from_slice(b);
            Ok(())
        })?;
        Ok(v)
    }
    /// Always the same "random" bytes.
    fn noise(n: usize, seed: u64) -> Vec<u8> {
        let mut x = seed | 1;
        (0..n)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                (x >> 24) as u8
            })
            .collect()
    }
    fn samples() -> Vec<Vec<u8>> {
        let text: Vec<u8> = include_bytes!("deflate.rs").iter().copied().cycle().take(300_000).collect();
        let rare: Vec<u8> = noise(200_000, 5).into_iter().map(|b| b.trailing_zeros() as u8).collect();
        // Very uneven counts make the longest codes there are.
        let steep: Vec<u8> = (0..24u32).flat_map(|i| vec![i as u8; 1 << (i * 17 / 24)]).collect();
        let mixed = [text[..70_000].to_vec(), noise(90_000, 3), vec![7; 100_000], text[..50_000].to_vec()].concat();
        vec![vec![], b"a".to_vec(), b"abcabcabcabc".to_vec(), vec![0; 1_000_000], noise(200_000, 9), text, rare, steep, mixed]
    }
    #[test]
    fn there_and_back() {
        for (i, s) in samples().into_iter().enumerate() {
            let z = pack(&s, 0, true);
            assert!(z.len() <= s.len() + s.len() / 1000 + 20, "{i}: {} from {}", z.len(), s.len());
            assert!(back(&z).unwrap() == s, "sample {i}");
        }
        assert!(pack(&samples()[5], 0, true).len() < 40_000);
    }
    #[test]
    fn pieces_make_a_whole() {
        for (i, s) in samples().into_iter().enumerate() {
            let mut z = vec![];
            let step = 60_000;
            let n = s.len().div_ceil(step).max(1);
            for k in 0..n {
                let (a, b) = (k * step, s.len().min((k + 1) * step));
                let before = a.min(WINDOW);
                z.extend(pack(&s[a - before..b], before, k + 1 == n));
            }
            assert!(back(&z).unwrap() == s, "sample {i}");
        }
    }
    const SONG: &str = "75d03baa42411405d1a9f4000cfa737ecd1b8d826070d1c00b4edf48de4e2aae8ad6deedf63acfe3fe6eaf673b1ff7f6b91ec7a5c55ebff0d776c1542153c2945ba6a069cae43085cb643079c9b4681a324d98cc641a30ad94a9d3d4ffa722f129e245e243c48bc4bb88178977112f10f72de205e25e225e8b26112f10f714f102710f11af4e93882788bb8b7882b89b882788fb12f10c9a443c497c8a7892f810f124f121e249e25dc413c46d8b78769a443c40dc4ac403c42d453c40dc42c4236812f1007173110f103713f15834897880b82d110f129f22fe05";
    #[test]
    fn made_by_another() {
        // From zlib: with its own codes, with the fixed ones, and stored.
        assert_eq!(back(&[0x4b, 0x4c, 0x4a, 0x06, 0x00]).unwrap(), b"abc");
        assert_eq!(back(&[0x01, 0x03, 0x00, 0xfc, 0xff, b'a', b'b', b'c']).unwrap(), b"abc");
        let song: String = (61..100).rev().map(|i| format!("{i} bottles on the wall, {} bottles; ", i * 7)).collect();
        let z: Vec<u8> = SONG.as_bytes().chunks(2).map(|h| u8::from_str_radix(std::str::from_utf8(h).unwrap(), 16).unwrap()).collect();
        assert_eq!(back(&z).unwrap(), song.as_bytes());
    }
    #[test]
    fn damage_is_noticed_and_never_a_crash() {
        let z = pack(&samples()[8][..150_000], 0, true);
        for n in [0, 1, 10, z.len() / 2, z.len() - 1] {
            assert!(back(&z[..n]).is_err(), "cut at {n}");
        }
        for k in 0..400 {
            let mut y = z[..z.len().min(20_000)].to_vec();
            let i = (k * 7919) % y.len();
            y[i] ^= 1 << (k % 8);
            let _ = back(&y);
            let _ = back(&noise(300, k as u64 + 1));
        }
    }
    #[test]
    fn checksums() {
        assert_eq!((crc(0, b"123456789"), crc(0, b"")), (0xcbf4_3926, 0));
        assert_eq!(crc(crc(0, b"1234"), b"56789"), 0xcbf4_3926);
        assert_eq!(crc(0, &[0; 32]), 0x190a_55ad);
    }
}
