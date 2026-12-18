//! Helpers shared by the crate's inline tests.

use crate::segments::{Contour2, Point2, Seg2};

/// A path's start and segments; panics on a circle.
pub(crate) fn path(c: &Contour2) -> (Point2, &[Seg2]) {
    match c {
        Contour2::Path { start, segs } => (*start, segs),
        Contour2::Circle { .. } => panic!("not a path"),
    }
}

/// A path's start and every segment's end, the closing point included.
pub(crate) fn ends(c: &Contour2) -> Vec<Point2> {
    let (start, segs) = path(c);
    let mut v = vec![start];
    v.extend(segs.iter().filter_map(Seg2::end));
    v
}

/// The corners of a closed path of lines, `start` first and not repeated at
/// the end. Panics on any other segment.
pub(crate) fn corners(c: &Contour2) -> Vec<Point2> {
    let (start, segs) = path(c);
    let mut v = vec![start];
    for s in segs {
        let Seg2::Line { to } = s else {
            panic!("not a line");
        };
        v.push(*to);
    }
    assert_eq!(v.pop(), Some(start), "the last line returns to start");
    v
}

/// The signed area of a polygon (shoelace formula), positive when
/// counter-clockwise.
pub(crate) fn shoelace(p: &[Point2]) -> f64 {
    let n = p.len();
    0.5 * (0..n)
        .map(|i| p[i][0] * p[(i + 1) % n][1] - p[(i + 1) % n][0] * p[i][1])
        .sum::<f64>()
}
