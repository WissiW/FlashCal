//! Minimal SVG path-data parser (M L H V C S Q A Z, absolute and relative) to ID2D1PathGeometry.
//! Enough for the Lucide-style icons of FlashCal v1.3.

use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::core::{Interface, Result};
use windows_numerics::Vector2;

fn tokens(d: &str) -> Vec<Tok> {
    let b = d.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        let c = b[i] as char;
        if c.is_ascii_alphabetic() && c != 'e' && c != 'E' { out.push(Tok::Cmd(c)); i += 1; continue; }
        if c == ',' || c.is_whitespace() { i += 1; continue; }
        // number
        let st = i;
        if b[i] == b'-' || b[i] == b'+' { i += 1; }
        let mut dot = false;
        while i < b.len() {
            let ch = b[i];
            if ch.is_ascii_digit() { i += 1; }
            else if ch == b'.' && !dot { dot = true; i += 1; }
            else if (ch == b'e' || ch == b'E') && i + 1 < b.len() { i += 1; if b[i] == b'-' || b[i] == b'+' { i += 1; } }
            else { break; }
        }
        if i == st { i += 1; continue; }
        out.push(Tok::Num(d[st..i].parse().unwrap_or(0.0)));
    }
    out
}

enum Tok { Cmd(char), Num(f32) }

pub fn path(factory: &ID2D1Factory1, d: &str, filled: bool) -> Result<ID2D1PathGeometry> {
    unsafe {
        let geo = factory.CreatePathGeometry()?;
        let sink = geo.Open()?;
        let begin = if filled { D2D1_FIGURE_BEGIN_FILLED } else { D2D1_FIGURE_BEGIN_HOLLOW };
        let toks = tokens(d);
        let (mut cx, mut cy) = (0.0f32, 0.0f32);
        let (mut sx, mut sy) = (0.0f32, 0.0f32);
        let mut open = false;
        let mut last_ctrl: Option<(f32, f32)> = None;
        let v = |x: f32, y: f32| Vector2 { x, y };
        let mut groups: Vec<(char, Vec<f32>)> = vec![];
        let mut pending: Option<char> = None;
        let mut nums: Vec<f32> = vec![];
        for t in &toks {
            match *t {
                Tok::Cmd(c) => { if let Some(p) = pending { groups.push((p, std::mem::take(&mut nums))); } pending = Some(c); }
                Tok::Num(n) => nums.push(n),
            }
        }
        if let Some(p) = pending { groups.push((p, nums)); }
        for (c, n) in groups {
            let rel = c.is_ascii_lowercase();
            let up = c.to_ascii_uppercase();
            let arity = match up { 'M' | 'L' | 'T' => 2, 'H' | 'V' => 1, 'C' => 6, 'S' | 'Q' => 4, 'A' => 7, _ => 0 };
            if up == 'Z' {
                if open { sink.EndFigure(D2D1_FIGURE_END_CLOSED); open = false; }
                cx = sx; cy = sy;
                continue;
            }
            if arity == 0 { continue; }
            let mut j = 0;
            let mut first = true;
            while j + arity <= n.len() {
                let a = &n[j..j + arity];
                let (ox, oy) = if rel { (cx, cy) } else { (0.0, 0.0) };
                match up {
                    'M' if first => {
                        if open { sink.EndFigure(D2D1_FIGURE_END_OPEN); }
                        cx = a[0] + ox; cy = a[1] + oy; sx = cx; sy = cy;
                        sink.BeginFigure(v(cx, cy), begin);
                        open = true;
                        last_ctrl = None;
                    }
                    'M' | 'L' => { cx = a[0] + ox; cy = a[1] + oy; sink.AddLine(v(cx, cy)); last_ctrl = None; }
                    'H' => { cx = a[0] + if rel { cx } else { 0.0 }; sink.AddLine(v(cx, cy)); last_ctrl = None; }
                    'V' => { cy = a[0] + if rel { cy } else { 0.0 }; sink.AddLine(v(cx, cy)); last_ctrl = None; }
                    'C' => {
                        let seg = D2D1_BEZIER_SEGMENT { point1: v(a[0] + ox, a[1] + oy), point2: v(a[2] + ox, a[3] + oy), point3: v(a[4] + ox, a[5] + oy) };
                        sink.AddBezier(&seg);
                        last_ctrl = Some((a[2] + ox, a[3] + oy));
                        cx = a[4] + ox; cy = a[5] + oy;
                    }
                    'S' => {
                        let (c1x, c1y) = match last_ctrl { Some((lx, ly)) => (2.0 * cx - lx, 2.0 * cy - ly), None => (cx, cy) };
                        let seg = D2D1_BEZIER_SEGMENT { point1: v(c1x, c1y), point2: v(a[0] + ox, a[1] + oy), point3: v(a[2] + ox, a[3] + oy) };
                        sink.AddBezier(&seg);
                        last_ctrl = Some((a[0] + ox, a[1] + oy));
                        cx = a[2] + ox; cy = a[3] + oy;
                    }
                    'Q' => {
                        let seg = D2D1_QUADRATIC_BEZIER_SEGMENT { point1: v(a[0] + ox, a[1] + oy), point2: v(a[2] + ox, a[3] + oy) };
                        sink.AddQuadraticBezier(&seg);
                        last_ctrl = None;
                        cx = a[2] + ox; cy = a[3] + oy;
                    }
                    'A' => {
                        let (ex, ey) = (a[5] + ox, a[6] + oy);
                        let seg = D2D1_ARC_SEGMENT {
                            point: v(ex, ey),
                            size: D2D_SIZE_F { width: a[0], height: a[1] },
                            rotationAngle: a[2],
                            sweepDirection: if a[4] != 0.0 { D2D1_SWEEP_DIRECTION_CLOCKWISE } else { D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE },
                            arcSize: if a[3] != 0.0 { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL },
                        };
                        sink.AddArc(&seg);
                        last_ctrl = None;
                        cx = ex; cy = ey;
                    }
                    _ => {}
                }
                first = false;
                j += arity;
            }
        }
        if open { sink.EndFigure(D2D1_FIGURE_END_OPEN); }
        sink.Close()?;
        geo.cast()
    }
}
