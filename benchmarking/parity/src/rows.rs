//! Row alignment: content that only moved up or down is compared with itself.
//!
//! A toolbar one pixel taller pushes everything below it down. Compared row by row at the same `y`, the whole window
//! below it differs. Aligned first, only the toolbar differs, and the rest is reported as shifted.
//!
//! The method follows `alignRows` in imuratalpay/ui-diff (`skills/ui-diff/src/align.ts`), translated to Rust:
//!
//! > MIT License. Copyright (c) 2026 Murat Alpay. Permission is hereby granted, free of charge, to any person obtaining
//! > a copy of this software and associated documentation files (the "Software"), to deal in the Software without
//! > restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute,
//! > sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so,
//! > subject to the following conditions: The above copyright notice and this permission notice shall be included in
//! > all copies or substantial portions of the Software. THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
//! > EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE
//! > AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
//! > LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE
//! > SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.

use image::RgbaImage;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

/// A run of rows that look the same in both images, `dy` pixels apart (port row minus reference row).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowBlock {
    pub reference_y: u32,
    pub port_y: u32,
    pub height: u32,
    pub dy: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowAlignment {
    /// For each row of the port, the reference row it is compared with, or `None` for a row the reference does not
    /// have (inserted content).
    pub source: Vec<Option<u32>>,
    /// The matched runs, top to bottom (`dy` may be 0).
    pub blocks: Vec<RowBlock>,
    /// Reference rows the port does not have (removed content): `(port_y, rows)`, where `port_y` is the port row the
    /// gap sits above (the port's height when it is at the bottom).
    pub removed: Vec<(u32, u32)>,
}

impl RowAlignment {
    /// The runs that moved (`dy != 0`) and are at least `min_height` rows tall; neighbours with the same `dy` merge.
    pub fn shifted(&self, min_height: u32) -> Vec<RowBlock> {
        let mut out: Vec<RowBlock> = Vec::new();
        for block in self.blocks.iter().filter(|b| b.dy != 0) {
            if let Some(last) = out.last_mut().filter(|l| l.dy == block.dy) {
                last.height = block.port_y + block.height - last.port_y;
                continue;
            }
            out.push(*block);
        }
        out.retain(|b| b.height >= min_height);
        out
    }

    pub fn removed_rows(&self) -> u32 {
        self.removed.iter().map(|r| r.1).sum()
    }
}

struct RowInfo {
    hashes: Vec<u64>,
    /// Rows with more than one colour. A plain row matches too many others to anchor anything.
    informative: Vec<bool>,
}

fn row_info(image: &RgbaImage) -> RowInfo {
    let stride = image.width() as usize * 4;
    let raw = image.as_raw();
    let (mut hashes, mut informative) = (Vec::new(), Vec::new());
    for row in raw
        .chunks_exact(stride.max(1))
        .take(image.height() as usize)
    {
        let mut h = DefaultHasher::new();
        row.hash(&mut h);
        hashes.push(h.finish());
        informative.push(row.chunks_exact(4).any(|p| p != &row[..4]));
    }
    RowInfo {
        hashes,
        informative,
    }
}

/// Two rows are the same content when they are identical, or differ in only a few pixels (antialiasing).
fn similar(a: &RgbaImage, ay: u32, b: &RgbaImage, by: u32) -> bool {
    let w = a.width() as usize;
    let budget = (w * 3 / 1000).max(1);
    let ra = &a.as_raw()[ay as usize * w * 4..(ay as usize + 1) * w * 4];
    let rb = &b.as_raw()[by as usize * w * 4..(by as usize + 1) * w * 4];
    let mut off = 0;
    for (pa, pb) in ra.chunks_exact(4).zip(rb.chunks_exact(4)) {
        let d: u32 = (0..4).map(|i| pa[i].abs_diff(pb[i]) as u32).sum();
        if d > 48 {
            off += 1;
            if off > budget {
                return false;
            }
        }
    }
    true
}

/// The longest run of pairs, already sorted by port row, whose reference rows also increase (as in patience diff).
fn longest_increasing(pairs: &[(u32, u32)]) -> Vec<(u32, u32)> {
    let mut tails: Vec<usize> = Vec::new();
    let mut prev = vec![usize::MAX; pairs.len()];
    for (k, &(v, _)) in pairs.iter().enumerate() {
        let at = tails.partition_point(|&t| pairs[t].0 < v);
        if at > 0 {
            prev[k] = tails[at - 1];
        }
        if at == tails.len() {
            tails.push(k);
        } else {
            tails[at] = k;
        }
    }
    let mut out = Vec::new();
    let mut k = tails.last().copied().unwrap_or(usize::MAX);
    while k != usize::MAX {
        out.push(pairs[k]);
        k = prev[k];
    }
    out.reverse();
    out
}

/// Aligns the rows of the reference `a` and the port `b`, which must be the same width.
///
/// Rows that occur exactly once in each image anchor the alignment, kept in order by a longest increasing
/// subsequence. Each anchor grows up and down while the rows keep matching. Rows between matched runs are paired top
/// down, as a plain comparison would.
pub fn align_rows(a: &RgbaImage, b: &RgbaImage) -> RowAlignment {
    assert_eq!(
        a.width(),
        b.width(),
        "align_rows needs images of the same width"
    );
    let (na, nb) = (a.height(), b.height());
    let (ia, ib) = (row_info(a), row_info(b));

    let mut count_a: HashMap<u64, (u32, u32)> = HashMap::new();
    for y in (0..na).filter(|&y| ia.informative[y as usize]) {
        let e = count_a.entry(ia.hashes[y as usize]).or_insert((0, y));
        e.0 += 1;
        e.1 = y;
    }
    let mut count_b: HashMap<u64, u32> = HashMap::new();
    for y in (0..nb).filter(|&y| ib.informative[y as usize]) {
        *count_b.entry(ib.hashes[y as usize]).or_default() += 1;
    }
    let candidates: Vec<(u32, u32)> = (0..nb)
        .filter(|&y| ib.informative[y as usize] && count_b[&ib.hashes[y as usize]] == 1)
        .filter_map(|y| match count_a.get(&ib.hashes[y as usize]) {
            Some(&(1, ay)) => Some((ay, y)),
            _ => None,
        })
        .collect();
    let anchors = longest_increasing(&candidates);

    let mut ma: Vec<Option<u32>> = vec![None; na as usize];
    let mut mb: Vec<Option<u32>> = vec![None; nb as usize];
    for &(ay, by) in &anchors {
        ma[ay as usize] = Some(by);
        mb[by as usize] = Some(ay);
    }
    for &(ay, by) in &anchors {
        let (mut y1, mut y2) = (ay + 1, by + 1);
        while y1 < na
            && y2 < nb
            && ma[y1 as usize].is_none()
            && mb[y2 as usize].is_none()
            && similar(a, y1, b, y2)
        {
            ma[y1 as usize] = Some(y2);
            mb[y2 as usize] = Some(y1);
            y1 += 1;
            y2 += 1;
        }
        let (mut y1, mut y2) = (ay as i64 - 1, by as i64 - 1);
        while y1 >= 0
            && y2 >= 0
            && ma[y1 as usize].is_none()
            && mb[y2 as usize].is_none()
            && similar(a, y1 as u32, b, y2 as u32)
        {
            ma[y1 as usize] = Some(y2 as u32);
            mb[y2 as usize] = Some(y1 as u32);
            y1 -= 1;
            y2 -= 1;
        }
    }

    let mut blocks: Vec<RowBlock> = Vec::new();
    for by in 0..nb {
        let Some(ay) = mb[by as usize] else { continue };
        if let Some(last) = blocks
            .last_mut()
            .filter(|l| l.port_y + l.height == by && l.reference_y + l.height == ay)
        {
            last.height += 1;
        } else {
            blocks.push(RowBlock {
                reference_y: ay,
                port_y: by,
                height: 1,
                dy: by as i64 - ay as i64,
            });
        }
    }

    let mut source: Vec<Option<u32>> = vec![None; nb as usize];
    let mut removed = Vec::new();
    let (mut pa, mut pb) = (0u32, 0u32);
    let mut fill_gap = |end_a: u32, end_b: u32, pa: u32, pb: u32, source: &mut Vec<Option<u32>>| {
        let (len_a, len_b) = (end_a.saturating_sub(pa), end_b.saturating_sub(pb));
        for t in 0..len_b {
            source[(pb + t) as usize] = (t < len_a).then_some(pa + t);
        }
        if len_a > len_b {
            removed.push((pb + len_b, len_a - len_b));
        }
    };
    for block in &blocks {
        fill_gap(block.reference_y, block.port_y, pa, pb, &mut source);
        for t in 0..block.height {
            source[(block.port_y + t) as usize] = Some(block.reference_y + t);
        }
        pa = block.reference_y + block.height;
        pb = block.port_y + block.height;
    }
    fill_gap(na, nb, pa, pb, &mut source);
    RowAlignment {
        source,
        blocks,
        removed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    /// A 40-wide image whose row `y` carries the pattern `rows[y]`: a distinct mark at x = pattern, so every row with
    /// a different number is unique.
    fn striped(rows: &[u32]) -> RgbaImage {
        let mut im = RgbaImage::from_pixel(40, rows.len() as u32, Rgba([255, 255, 255, 255]));
        for (y, &p) in rows.iter().enumerate() {
            if p > 0 {
                im.put_pixel(p % 40, y as u32, Rgba([0, 0, 0, 255]));
                im.put_pixel((p / 40) % 40, y as u32, Rgba([0, 0, 200, 255]));
            }
        }
        im
    }

    #[test]
    fn identical_images_align_without_shifts() {
        let a = striped(&(1..30).collect::<Vec<_>>());
        let al = align_rows(&a, &a.clone());
        assert_eq!(al.blocks.len(), 1);
        assert_eq!(al.blocks[0].dy, 0);
        assert!(al.shifted(1).is_empty());
        assert_eq!(al.removed_rows(), 0);
        assert!(
            al.source
                .iter()
                .enumerate()
                .all(|(y, s)| *s == Some(y as u32))
        );
    }

    #[test]
    fn inserted_rows_shift_what_follows() {
        let a: Vec<u32> = (1..30).collect();
        let mut b = a.clone();
        b.splice(10..10, [100, 101, 102]);
        let al = align_rows(&striped(&a), &striped(&b));
        assert_eq!(al.source[10..13], [None, None, None]);
        assert_eq!(al.source[13], Some(10));
        let moved = al.shifted(1);
        assert_eq!(moved.len(), 1);
        assert_eq!((moved[0].port_y, moved[0].height, moved[0].dy), (13, 19, 3));
    }

    #[test]
    fn removed_rows_are_reported_where_they_were() {
        let a: Vec<u32> = (1..30).collect();
        let mut b = a.clone();
        b.drain(5..9);
        let al = align_rows(&striped(&a), &striped(&b));
        assert_eq!(al.removed, vec![(5, 4)]);
        assert_eq!(al.source[5], Some(9));
        assert_eq!(al.shifted(1)[0].dy, -4);
    }

    #[test]
    fn a_changed_row_is_paired_in_place() {
        let a: Vec<u32> = (1..30).collect();
        let mut b = a.clone();
        b[12] = 500;
        let al = align_rows(&striped(&a), &striped(&b));
        assert_eq!(al.source[12], Some(12));
        assert!(al.shifted(1).is_empty());
        assert_eq!(al.removed_rows(), 0);
    }
}
