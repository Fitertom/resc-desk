//! How the passages («шлейфы», layout.rs Link) are laid on the monitor map in «Параметры» →
//! «Мониторы» (after the approved web prototype «Шлейфы между мониторами»):
//!
//! - Edges that face each other with a gap between: a wide flat ribbon across the gap, as
//!   wide as the part they share (wires across, plugs along both edges).
//! - Otherwise a flat cable from plug to plug: a curve if that touches no screen, else laid
//!   round the screens on a grid of lanes (fewest bends, then shortest; a ring round
//!   everything when nothing else fits), its turns true arcs, each such cable on a lane of
//!   its own so that parallel ones lie side by side instead of on top of each other.
//! - An end whose edge a neighbour covers whole (the pointer goes to that neighbour there:
//!   the passage works one way only): no cable across the map, a short tail from the open end
//!   with a badge naming the other monitor, and a dashed plug in the covered seam.
//!
//! Plugs sit on the free part of an edge (where no neighbour touches it), at the middle of
//! the part the two monitors share where they face, else of the edge. Everything here is in
//! the map's own px; which parts of an edge are free comes from the desk's logical layout.
use crate::layout::Side;

pub type P = (f64, f64);

/// A monitor's screen on the map.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Q {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Q {
    fn x1(&self) -> f64 {
        self.x + self.w
    }
    fn y1(&self) -> f64 {
        self.y + self.h
    }
    /// The edge's position across it, and its span along it.
    fn edge(&self, s: Side) -> (f64, f64, f64) {
        match s {
            Side::Left => (self.x, self.y, self.y1()),
            Side::Right => (self.x1(), self.y, self.y1()),
            Side::Top => (self.y, self.x, self.x1()),
            Side::Bottom => (self.y1(), self.x, self.x1()),
        }
    }
    /// The point at fraction `f` along edge `s`.
    pub fn at(&self, s: Side, f: f64) -> P {
        let (e, lo, hi) = self.edge(s);
        let t = lo + (hi - lo) * f;
        if s.vertical() { (e, t) } else { (t, e) }
    }
}

pub fn normal(s: Side) -> P {
    match s {
        Side::Left => (-1.0, 0.0),
        Side::Right => (1.0, 0.0),
        Side::Top => (0.0, -1.0),
        Side::Bottom => (0.0, 1.0),
    }
}

#[derive(Clone, Debug)]
pub enum Cable {
    /// Across a gap between facing edges: along the gap from `lo` to `hi`, across it from
    /// `a0` to `a1`; `v`: the edges are vertical (wires run sideways).
    Wide { v: bool, lo: f64, hi: f64, a0: f64, a1: f64 },
    /// A cable from plug to plug; `side`: the edge at its first point (the last one's is
    /// the opposite).
    Path { pts: Vec<P>, side: Side },
    /// One way only: plugs in covered seams, and the open end's tail with its badge (the
    /// badge's middle, and the monitor it names).
    Stub { shut: Vec<(P, Side)>, tail: Option<(Vec<P>, Side, P, usize)> },
}

/// The wide ribbon between `a`'s edge `s` and `b`, if they face each other across a gap.
pub fn wide(a: Q, b: Q, s: Side) -> Option<Cable> {
    let n = normal(s);
    let (ac, bc) = ((a.x + a.w / 2.0, a.y + a.h / 2.0), (b.x + b.w / 2.0, b.y + b.h / 2.0));
    if n.0 * (bc.0 - ac.0) + n.1 * (bc.1 - ac.1) <= 0.0 {
        return None;
    }
    let (ea, alo, ahi) = a.edge(s);
    let (eb, blo, bhi) = b.edge(s.opposite());
    let (lo, hi) = (alo.max(blo) + 8.0, ahi.min(bhi) - 8.0);
    if hi - lo < 24.0 || (n.0 + n.1) * (eb - ea) < 0.0 {
        return None;
    }
    let (mut a0, mut a1) = (ea.min(eb), ea.max(eb));
    if a1 - a0 < 12.0 {
        let m = (a0 + a1) / 2.0;
        (a0, a1) = (m - 6.0, m + 6.0);
    }
    Some(Cable::Wide { v: s.vertical(), lo, hi, a0, a1 })
}

/// Where a plug goes on `q`'s edge `s`: the free fraction nearest `pref` (None: the edge is
/// covered whole).
fn spot(free: &[(f64, f64)], pref: f64, len: f64) -> Option<f64> {
    let pad = (10.0 / len.max(1.0)).min(0.2);
    free.iter()
        .filter(|(a, b)| b - a > 2.0 * pad)
        .map(|(a, b)| pref.clamp(a + pad, b - pad))
        .min_by(|x, y| (x - pref).abs().total_cmp(&(y - pref).abs()))
}

/// The plugs of a passage `a`.`s` → `b`: points, and whether each end's edge is covered.
pub fn ends(qa: Q, qb: Q, s: Side, free_a: &[(f64, f64)], free_b: &[(f64, f64)]) -> (P, P, bool, bool) {
    let (_, alo, ahi) = qa.edge(s);
    let (_, blo, bhi) = qb.edge(s.opposite());
    let (lo, hi) = (alo.max(blo), ahi.min(bhi));
    let mid = |l: f64, h: f64| if lo < hi { ((lo + hi) / 2.0 - l) / (h - l).max(1e-9) } else { 0.5 };
    let fa = spot(free_a, mid(alo, ahi), ahi - alo);
    let fb = spot(free_b, mid(blo, bhi), bhi - blo);
    (qa.at(s, fa.unwrap_or(mid(alo, ahi))), qb.at(s.opposite(), fb.unwrap_or(mid(blo, bhi))), fa.is_none(), fb.is_none())
}

fn bez(p0: P, p1: P, p2: P, p3: P, t: f64) -> P {
    let u = 1.0 - t;
    let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
    (a * p0.0 + b * p1.0 + c * p2.0 + d * p3.0, a * p0.1 + b * p1.1 + c * p2.1 + d * p3.1)
}

/// A gentle S from `p0` out of edge `s` into `p3` (entering it the same way).
pub fn curve(p0: P, p3: P, s: Side) -> Vec<P> {
    let n = normal(s);
    let k = (p3.0 - p0.0).hypot(p3.1 - p0.1) * 0.45;
    let (p1, p2) = ((p0.0 + n.0 * k, p0.1 + n.1 * k), (p3.0 - n.0 * k, p3.1 - n.1 * k));
    (0..=48).map(|i| bez(p0, p1, p2, p3, i as f64 / 48.0)).collect()
}

/// A cable hanging from `p0` (out of edge `s`) to the pointer while it is drawn.
pub fn sag(p0: P, p3: P, s: Side) -> Vec<P> {
    let n = normal(s);
    let d = (p3.0 - p0.0).hypot(p3.1 - p0.1);
    let k = (d * 0.35).max(30.0);
    let (p1, p2) = ((p0.0 + n.0 * k, p0.1 + n.1 * k + d * 0.12), (p3.0, p3.1 + d * 0.25));
    (0..=48).map(|i| bez(p0, p1, p2, p3, i as f64 / 48.0)).collect()
}

/// Whether a cable's middle runs over a screen.
pub fn hits(pts: &[P], qs: &[Q]) -> bool {
    let n = pts.len() as f64;
    pts.iter().enumerate().any(|(k, p)| {
        let k = k as f64;
        k > n * 0.06 && k < n * 0.94 && qs.iter().any(|q| p.0 > q.x + 3.0 && p.0 < q.x1() - 3.0 && p.1 > q.y + 3.0 && p.1 < q.y1() - 3.0)
    })
}

/// A polyline of right-angle turns, each turn a true arc of radius `rad` (less where a leg
/// is short), walked in even steps of 1.5 px.
pub fn round(poly: &[P], rad: f64) -> Vec<P> {
    let mut out = vec![poly[0]];
    for i in 1..poly.len().saturating_sub(1) {
        let (a, b, c) = (poly[i - 1], poly[i], poly[i + 1]);
        let (la, lc) = ((b.0 - a.0).hypot(b.1 - a.1), (c.0 - b.0).hypot(c.1 - b.1));
        if la < 0.5 || lc < 0.5 {
            out.push(b);
            continue;
        }
        let (u, v) = (((b.0 - a.0) / la, (b.1 - a.1) / la), ((c.0 - b.0) / lc, (c.1 - b.1) / lc));
        if (u.0 * v.0 + u.1 * v.1).abs() > 0.999 {
            out.push(b);
            continue;
        }
        let first = i == 1;
        let last = i == poly.len() - 2;
        let r = rad.min(la * if first { 1.0 } else { 0.5 }).min(lc * if last { 1.0 } else { 0.5 });
        let s0 = (b.0 - u.0 * r, b.1 - u.1 * r);
        let ctr = (s0.0 + v.0 * r, s0.1 + v.1 * r);
        let t0 = (s0.1 - ctr.1).atan2(s0.0 - ctr.0);
        let t1 = (b.1 + v.1 * r - ctr.1).atan2(b.0 + v.0 * r - ctr.0);
        let mut dt = t1 - t0;
        while dt > std::f64::consts::PI {
            dt -= std::f64::consts::TAU;
        }
        while dt < -std::f64::consts::PI {
            dt += std::f64::consts::TAU;
        }
        let n = ((dt.abs() * r / 1.5).ceil() as usize).max(6);
        for k in 0..=n {
            let t = t0 + dt * k as f64 / n as f64;
            out.push((ctr.0 + t.cos() * r, ctr.1 + t.sin() * r));
        }
    }
    out.push(*poly.last().unwrap());
    // Even steps along it.
    let mut acc = vec![0.0];
    for i in 1..out.len() {
        acc.push(acc[i - 1] + (out[i].0 - out[i - 1].0).hypot(out[i].1 - out[i - 1].1));
    }
    let total = *acc.last().unwrap();
    let steps = ((total / 1.5).ceil() as usize).max(48);
    let mut j = 0;
    (0..=steps)
        .map(|k| {
            let d = total * k as f64 / steps as f64;
            while j + 2 < acc.len() && acc[j + 1] < d {
                j += 1;
            }
            let span = (acc[j + 1] - acc[j]).max(1e-9);
            let f = ((d - acc[j]) / span).clamp(0.0, 1.0);
            (out[j].0 + (out[j + 1].0 - out[j].0) * f, out[j].1 + (out[j + 1].1 - out[j].1) * f)
        })
        .collect()
}

/// Laid round the screens on a grid: out of `p0` through edge `s`, into `p3` the same way,
/// keeping `m` px off every screen; fewest bends, then shortest. None: no way through.
fn grid(p0: P, p3: P, s: Side, qs: &[Q], m: f64, rad: f64) -> Option<Vec<P>> {
    const BEND: f64 = 70.0;
    let n = normal(s);
    let stub = m + 8.0;
    let r: Vec<[f64; 4]> = qs.iter().map(|q| [q.x - m, q.y - m, q.x1() + m, q.y1() + m]).collect();
    let s1 = (p0.0 + n.0 * stub, p0.1 + n.1 * stub);
    let g1 = (p3.0 - n.0 * stub, p3.1 - n.1 * stub);
    let key = |v: f64| (v * 2.0).round() as i64;
    let mut xs: Vec<i64> = r.iter().flat_map(|r| [key(r[0]), key(r[2])]).chain([key(s1.0), key(g1.0)]).collect();
    let mut ys: Vec<i64> = r.iter().flat_map(|r| [key(r[1]), key(r[3])]).chain([key(s1.1), key(g1.1)]).collect();
    xs.sort_unstable();
    xs.dedup();
    ys.sort_unstable();
    ys.dedup();
    let fx = |i: usize| xs[i] as f64 / 2.0;
    let fy = |i: usize| ys[i] as f64 / 2.0;
    let inside = |x: f64, y: f64| r.iter().any(|r| x > r[0] + 0.1 && x < r[2] - 0.1 && y > r[1] + 0.1 && y < r[3] - 0.1);
    let seg_ok = |x0: f64, y0: f64, x1: f64, y1: f64| {
        !r.iter().any(|r| {
            if y0 == y1 {
                y0 > r[1] + 0.1 && y0 < r[3] - 0.1 && x0.min(x1).max(r[0]) < x0.max(x1).min(r[2]) - 0.1
            } else {
                x0 > r[0] + 0.1 && x0 < r[2] - 0.1 && y0.min(y1).max(r[1]) < y0.max(y1).min(r[3]) - 0.1
            }
        })
    };
    let dirs: [(i64, i64); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];
    let dir_of = |n: P| dirs.iter().position(|d| d.0 as f64 == n.0 && d.1 as f64 == n.1).unwrap_or(0);
    let (sx, sy) = (xs.binary_search(&key(s1.0)).ok()?, ys.binary_search(&key(s1.1)).ok()?);
    let (gx, gy) = (xs.binary_search(&key(g1.0)).ok()?, ys.binary_search(&key(g1.1)).ok()?);
    let want = dir_of(n);
    let (nx, ny) = (xs.len(), ys.len());
    let idx = |a: usize, b: usize, d: usize| (a * ny + b) * 4 + d;
    let mut dist = vec![f64::INFINITY; nx * ny * 4];
    let mut prev = vec![usize::MAX; nx * ny * 4];
    let start = idx(sx, sy, want);
    dist[start] = 0.0;
    let mut open = std::collections::BinaryHeap::new();
    open.push(std::cmp::Reverse(((0.0f64).to_bits(), start)));
    let mut end = None;
    while let Some(std::cmp::Reverse((cb, at))) = open.pop() {
        let c = f64::from_bits(cb);
        if c > dist[at] {
            continue;
        }
        let d = at % 4;
        let ab = at / 4;
        let (a, b) = (ab / ny, ab % ny);
        if a == gx && b == gy {
            end = Some(at);
            break;
        }
        for (nd, (dx, dy)) in dirs.iter().enumerate() {
            let (na, nb) = (a as i64 + dx, b as i64 + dy);
            if na < 0 || nb < 0 || na >= nx as i64 || nb >= ny as i64 {
                continue;
            }
            let (na, nb) = (na as usize, nb as usize);
            if inside(fx(na), fy(nb)) || !seg_ok(fx(a), fy(b), fx(na), fy(nb)) {
                continue;
            }
            let mut nc = c + (fx(na) - fx(a)).abs() + (fy(nb) - fy(b)).abs() + if nd != d { BEND } else { 0.0 };
            if na == gx && nb == gy && nd != want {
                nc += BEND;
            }
            let k = idx(na, nb, nd);
            if nc < dist[k] {
                dist[k] = nc;
                prev[k] = at;
                // Non-negative floats order as their bits.
                open.push(std::cmp::Reverse((nc.to_bits(), k)));
            }
        }
    }
    let mut k = end?;
    let mut nodes = Vec::new();
    loop {
        let ab = k / 4;
        nodes.push((fx(ab / ny), fy(ab % ny)));
        if prev[k] == usize::MAX {
            break;
        }
        k = prev[k];
    }
    nodes.reverse();
    let mut poly = vec![p0];
    poly.extend(nodes);
    poly.push(p3);
    // Points in a straight run go.
    let mut simple: Vec<P> = Vec::new();
    for (i, q) in poly.iter().enumerate() {
        if i > 0 && i + 1 < poly.len() {
            let (a, c) = (poly[i - 1], poly[i + 1]);
            if (a.0 == q.0 && q.0 == c.0) || (a.1 == q.1 && q.1 == c.1) {
                continue;
            }
        }
        if simple.last() != Some(q) {
            simple.push(*q);
        }
    }
    Some(round(&simple, rad))
}

/// Always there: out of each edge to a ring round everything, along it the short way round.
fn ring(p0: P, p3: P, s: Side, qs: &[Q], off: f64, rad: f64) -> Vec<P> {
    let n = normal(s);
    let b = [
        qs.iter().map(|q| q.x).fold(f64::INFINITY, f64::min) - off,
        qs.iter().map(|q| q.y).fold(f64::INFINITY, f64::min) - off,
        qs.iter().map(|q| q.x1()).fold(f64::NEG_INFINITY, f64::max) + off,
        qs.iter().map(|q| q.y1()).fold(f64::NEG_INFINITY, f64::max) + off,
    ];
    let out = |p: P, m: P| if m.0 < 0.0 { (b[0], p.1) } else if m.0 > 0.0 { (b[2], p.1) } else if m.1 < 0.0 { (p.0, b[1]) } else { (p.0, b[3]) };
    let (a, z) = (out(p0, n), out(p3, (-n.0, -n.1)));
    let paths: Vec<Vec<P>> = if s.vertical() {
        [b[1], b[3]].iter().map(|&c| vec![p0, a, (a.0, c), (z.0, c), z, p3]).collect()
    } else {
        [b[0], b[2]].iter().map(|&c| vec![p0, a, (c, a.1), (c, z.1), z, p3]).collect()
    };
    let len = |p: &Vec<P>| p.windows(2).map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1)).sum::<f64>();
    let best = paths.into_iter().min_by(|x, y| len(x).total_cmp(&len(y))).unwrap();
    round(&best, rad)
}

/// The width given to each lane round the screens.
pub const GAP: f64 = 26.0;

/// A cable laid round the screens on lane `ln`.
pub fn route(p0: P, p3: P, s: Side, qs: &[Q], ln: usize) -> Vec<P> {
    let l = ln as f64;
    grid(p0, p3, s, qs, 14.0 + l * GAP, 18.0 + l * 6.0)
        .or_else(|| grid(p0, p3, s, qs, 4.0 + l * 8.0, 12.0))
        .unwrap_or_else(|| ring(p0, p3, s, qs, 20.0 + l * GAP, 18.0 + l * 6.0))
}

/// Every passage laid out. `links`: (from, edge, to) by index in `qs`; `free(i, side)`: the
/// fractions of that edge no neighbour touches. Returns the cables and how many lanes round
/// the screens they took.
pub fn plan(qs: &[Q], links: &[(usize, Side, usize)], free: &dyn Fn(usize, Side) -> Vec<(f64, f64)>) -> (Vec<Option<Cable>>, usize) {
    let mut out: Vec<Option<Cable>> = vec![None; links.len()];
    let mut routed: Vec<(usize, P, P)> = Vec::new();
    for (k, &(a, s, b)) in links.iter().enumerate() {
        let (Some(&qa), Some(&qb)) = (qs.get(a), qs.get(b)) else { continue };
        if let Some(w) = wide(qa, qb, s) {
            out[k] = Some(w);
            continue;
        }
        let (p0, p3, sa, sb) = ends(qa, qb, s, &free(a, s), &free(b, s.opposite()));
        if sa || sb {
            let mut shut = Vec::new();
            let mut tail = None;
            for (p, side, covered, to) in [(p0, s, sa, b), (p3, s.opposite(), sb, a)] {
                if covered {
                    shut.push((p, side));
                } else {
                    let n = normal(side);
                    let e = (p.0 + n.0 * 30.0, p.1 + n.1 * 30.0);
                    tail = Some((curve(p, e, side), side, (p.0 + n.0 * 44.0, p.1 + n.1 * 44.0), to));
                }
            }
            out[k] = Some(Cable::Stub { shut, tail });
            continue;
        }
        let n = normal(s);
        let back = n.0 * (p3.0 - p0.0) + n.1 * (p3.1 - p0.1) < 8.0;
        let c = curve(p0, p3, s);
        if !back && !hits(&c, qs) {
            out[k] = Some(Cable::Path { pts: c, side: s });
        } else {
            routed.push((k, p0, p3));
        }
    }
    // Inner lanes to the cables whose ends sit lower: they then nest instead of crossing.
    routed.sort_by(|x, y| (y.1 .1 + y.2 .1).total_cmp(&(x.1 .1 + x.2 .1)));
    let lanes = routed.len();
    for (ln, (k, p0, p3)) in routed.into_iter().enumerate() {
        let s = links[k].1;
        out[k] = Some(Cable::Path { pts: route(p0, p3, s, qs, ln), side: s });
    }
    (out, lanes)
}

/// Where a cable's remove button sits: beside its middle (or beside the badge).
pub fn x_spot(c: &Cable) -> P {
    match c {
        Cable::Wide { v, lo, hi, a1, .. } => if *v { (a1 + 18.0, (lo + hi) / 2.0) } else { ((lo + hi) / 2.0, a1 + 18.0) },
        Cable::Path { pts, .. } => {
            let i = pts.len() / 2;
            let (a, b) = (pts[i.saturating_sub(3)], pts[(i + 3).min(pts.len() - 1)]);
            let l = (b.0 - a.0).hypot(b.1 - a.1).max(1e-9);
            (pts[i].0 - (b.1 - a.1) / l * 24.0, pts[i].1 + (b.0 - a.0) / l * 24.0)
        }
        Cable::Stub { tail: Some((_, side, c, _)), .. } => {
            let n = normal(*side);
            (c.0 + n.0 * 30.0 + if n.0 == 0.0 { 30.0 } else { 0.0 }, c.1 + n.1 * 30.0 + if n.1 == 0.0 { 30.0 } else { 0.0 })
        }
        Cable::Stub { shut, .. } => shut.first().map_or((0.0, 0.0), |(p, _)| (p.0, p.1 + 20.0)),
    }
}

/// Whether (x, y) is on the cable (or its badge).
pub fn under(c: &Cable, x: f64, y: f64) -> bool {
    match c {
        Cable::Wide { v, lo, hi, a0, a1 } => {
            let (along, across) = if *v { (y, x) } else { (x, y) };
            along >= lo - 6.0 && along <= hi + 6.0 && across >= a0 - 10.0 && across <= a1 + 10.0
        }
        Cable::Path { pts, .. } => pts.iter().any(|p| (p.0 - x).hypot(p.1 - y) < 12.0),
        Cable::Stub { shut, tail } => {
            shut.iter().any(|(p, _)| (p.0 - x).hypot(p.1 - y) < 14.0)
                || tail.as_ref().is_some_and(|(pts, _, c, _)| (c.0 - x).hypot(c.1 - y) < 16.0 || pts.iter().any(|p| (p.0 - x).hypot(p.1 - y) < 12.0))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(x: f64, y: f64, w: f64, h: f64) -> Q {
        Q { x, y, w, h }
    }
    const ALL: &[(f64, f64)] = &[(0.0, 1.0)];

    #[test]
    fn facing_edges_get_a_wide_ribbon() {
        let (a, b) = (q(0.0, 0.0, 200.0, 100.0), q(20.0, 110.0, 240.0, 80.0));
        match wide(a, b, Side::Bottom) {
            Some(Cable::Wide { v: false, lo, hi, a0, a1 }) => {
                assert!((lo - 28.0).abs() < 1e-9 && (hi - 192.0).abs() < 1e-9);
                assert!(a0 <= 100.0 && a1 >= 110.0);
            }
            c => panic!("{c:?}"),
        }
        // Not facing: below and off to the side.
        assert!(wide(a, q(300.0, 300.0, 100.0, 100.0), Side::Bottom).is_none());
    }

    #[test]
    fn a_cable_round_the_back_stays_off_every_screen() {
        // HDMI left → DP-1 right, both edges looking away from each other.
        let qs = [q(300.0, 0.0, 500.0, 200.0), q(30.0, 10.0, 250.0, 140.0), q(0.0, 160.0, 280.0, 120.0)];
        let (plan, lanes) = plan(&qs, &[(2, Side::Left, 0)], &|_, _| ALL.to_vec());
        assert_eq!(lanes, 1);
        match &plan[0] {
            Some(Cable::Path { pts, .. }) => assert!(!hits(pts, &qs), "over a screen"),
            c => panic!("{c:?}"),
        }
    }

    #[test]
    fn two_cables_round_the_back_take_lanes_of_their_own() {
        let qs = [q(300.0, 0.0, 500.0, 200.0), q(30.0, 10.0, 250.0, 140.0), q(0.0, 160.0, 280.0, 120.0)];
        let (plan, lanes) = plan(&qs, &[(2, Side::Left, 0), (1, Side::Left, 0)], &|_, _| ALL.to_vec());
        assert_eq!(lanes, 2);
        let pts: Vec<&Vec<P>> = plan.iter().map(|c| match c {
            Some(Cable::Path { pts, .. }) => pts,
            c => panic!("{c:?}"),
        }).collect();
        // No point of one lies on the other.
        let close = pts[0].iter().filter(|p| pts[1].iter().any(|r| (p.0 - r.0).hypot(p.1 - r.1) < 10.0)).count();
        assert!(close < 3, "{close} points of the two cables touch");
    }

    #[test]
    fn a_covered_end_makes_a_one_way_stub() {
        // b's top is covered whole: only a tail from a's bottom, naming b.
        let qs = [q(0.0, 0.0, 100.0, 80.0), q(300.0, 200.0, 200.0, 80.0)];
        let free = |i: usize, s: Side| if i == 1 && s == Side::Top { vec![] } else { ALL.to_vec() };
        let (plan, lanes) = plan(&qs, &[(0, Side::Bottom, 1)], &free);
        assert_eq!(lanes, 0);
        match &plan[0] {
            Some(Cable::Stub { shut, tail: Some((_, side, c, to)) }) => {
                assert_eq!(shut.len(), 1);
                assert_eq!((*side, *to), (Side::Bottom, 1));
                assert!(c.1 > 80.0);
            }
            c => panic!("{c:?}"),
        }
    }

    #[test]
    fn plugs_avoid_the_touched_part() {
        // Only the right third of a's bottom is free.
        let (a, b) = (q(0.0, 0.0, 300.0, 100.0), q(0.0, 200.0, 300.0, 100.0));
        let (p0, _, sa, _) = ends(a, b, Side::Bottom, &[(0.66, 1.0)], ALL);
        assert!(!sa && p0.0 >= 198.0 + 10.0, "{p0:?}");
    }

    #[test]
    fn arcs_are_smooth() {
        let pts = round(&[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0)], 20.0);
        for w in pts.windows(2) {
            let d = (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1);
            assert!(d < 2.0, "step {d}");
        }
        // The corner is cut by the arc: no point near (100, 0).
        assert!(pts.iter().all(|p| (p.0 - 100.0).hypot(p.1) > 5.0));
    }
}
