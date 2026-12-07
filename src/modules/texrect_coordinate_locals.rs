//! texrect_coordinate_locals: the literal words of N64 texture rectangles (`0xE4XXXYYY` / `0xE5..`, then the word with
//! the low corner) written back as the gbi macro built them, from coordinate locals: `s32 rx0 = 32, rx1 = 160;` and
//! `0xE4000000 | (((rx1 << 2) & 0xFFF) << 12) | ((ry1 << 2) & 0xFFF)`.
//!
//! A word the tree folder sees as one constant is a fresh `lui; ori` at its store. Built from locals, the pieces are
//! only folded by cse, which keeps each `lui`-sized intermediate (`(rx1 << 2) << 12`, `0x00280000`) in a register and
//! reuses that register for a later word with the same value (the next rectangle's low corner, a fill rectangle's
//! `ulx`, a texture coordinate): the target then loads those constants early, in registers of their own. On a
//! 258-instruction static-screen display list (SN64 GCC 2.7.2, `-G0 -mips3 -O1`: four mirrored quadrants and two fill
//! rectangles) the literal words scored 685 (13 register rows, three constants loaded late) and this form 0.
//! Hypothesis from the judged children; SN's 2.7.2 source is not published.
//!
//! Children: every rectangle's two words rebuilt from locals (one local per distinct x and y pixel coordinate that is a
//! whole pixel), and the same with only the first words rebuilt. Needs two rectangles or a coordinate used twice.
use super::{cs, RustRepairMeta};

const FAMILY: &str = "texrect_coordinate_locals";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 175,
    lanes: &["beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn ident(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// A number token at `at` (hex or decimal, not part of a name): `(end, value)`.
fn number(b: &[u8], at: usize) -> Option<(usize, u64)> {
    if at > 0 && (ident(b[at - 1]) || b[at - 1] == b'.') {
        return None;
    }
    let (digits, radix) = if b[at..].starts_with(b"0x") || b[at..].starts_with(b"0X") { (at + 2, 16) } else { (at, 10) };
    let mut end = digits;
    while end < b.len() && (b[end] as char).is_digit(radix) {
        end += 1;
    }
    if end == digits {
        return None;
    }
    let value = u64::from_str_radix(std::str::from_utf8(&b[digits..end]).ok()?, radix).ok()?;
    let mut tail = end;
    while tail < b.len() && matches!(b[tail], b'u' | b'U' | b'l' | b'L') {
        tail += 1;
    }
    if tail < b.len() && (ident(b[tail]) || b[tail] == b'.') {
        return None;
    }
    Some((tail, value))
}

/// Whether the number at `start..end` is a stored value: `= N;` (not `==`), or a command macro's word: `W(N, ..` or `.., N);`.
fn stored(b: &[u8], start: usize, end: usize) -> bool {
    let mut p = start;
    while p > 0 && b[p - 1] == b' ' {
        p -= 1;
    }
    let mut q = end;
    while q < b.len() && b[q] == b' ' {
        q += 1;
    }
    if p == 0 || q >= b.len() {
        return false;
    }
    match b[p - 1] {
        b'=' => b[q] == b';' && !(p >= 2 && matches!(b[p - 2], b'=' | b'!' | b'<' | b'>')),
        b'(' => b[q] == b',',
        b',' => b[q] == b')' && b[q + 1..].iter().find(|c| **c != b' ') == Some(&b';'),
        _ => false,
    }
}

/// `(start, end, value)` of every stored number in `body`.
fn values(b: &[u8], from: usize, to: usize) -> Vec<(usize, usize, u64)> {
    let mut out = vec![];
    let mut i = from;
    while i < to {
        if b[i].is_ascii_digit() {
            if let Some((end, v)) = number(b, i) {
                if stored(b, i, end) {
                    out.push((i, end, v));
                }
                i = end.max(i + 1);
                continue;
            }
            while i < to && (ident(b[i]) || b[i] == b'.') {
                i += 1;
            }
            continue;
        }
        if ident(b[i]) {
            while i < to && ident(b[i]) {
                i += 1;
            }
            continue;
        }
        i += 1;
    }
    out
}

/// The function's body: `(just past its '{', its '}')`.
fn body(b: &[u8], name: &str) -> Option<(usize, usize)> {
    let text = std::str::from_utf8(b).ok()?;
    let mut at = 0;
    while let Some(p) = text[at..].find(&format!("{name}(")) {
        let i = at + p;
        at = i + 1;
        if i > 0 && ident(b[i - 1]) {
            continue;
        }
        let mut j = i + name.len();
        let mut depth = 0;
        while j < b.len() {
            match b[j] {
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
            j += 1;
        }
        let mut k = j + 1;
        while k < b.len() && b[k].is_ascii_whitespace() {
            k += 1;
        }
        if k >= b.len() || b[k] != b'{' {
            continue;
        }
        let mut depth = 0;
        for (e, &c) in b.iter().enumerate().skip(k) {
            if c == b'{' {
                depth += 1;
            } else if c == b'}' {
                depth -= 1;
                if depth == 0 {
                    return Some((k + 1, e));
                }
            }
        }
        return None;
    }
    None
}

/// A fresh prefix for the locals: `rx`/`ry`, or with a digit appended until no name in `text` starts with it.
fn prefix(text: &str) -> (String, String) {
    for n in 0..10 {
        let (x, y) = if n == 0 { ("rx".to_string(), "ry".to_string()) } else { (format!("rx{n}_"), format!("ry{n}_")) };
        if !text.contains(&x) && !text.contains(&y) {
            return (x, y);
        }
    }
    ("rect_x".to_string(), "rect_y".to_string())
}

/// `(family, child)`: see the module comment.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let text: String = source.iter().collect();
    let name: String = name.iter().collect();
    if !text.is_ascii() {
        return vec![];
    }
    let b = text.as_bytes();
    let Some((open, close)) = body(b, &name) else { return vec![] };
    let stores = values(b, open, close);
    // (w0 span, w1 span, xh, yh, xl, yl, w0 top bits, w1 tile bits)
    let mut rects: Vec<((usize, usize), (usize, usize), [u64; 4], u64, u64)> = vec![];
    let mut k = 0;
    while k + 1 < stores.len() {
        let (s0, e0, w0) = stores[k];
        let top = w0 >> 24;
        if (top == 0xE4 || top == 0xE5) && w0 <= 0xFFFF_FFFF && e0 - s0 == 10 {
            let (s1, e1, w1) = stores[k + 1];
            let between = &text[e0..s1];
            if w1 <= 0xFFFF_FFFF && w1 >> 27 == 0 && between.len() < 200 && !between.contains('{') && !between.contains('}') {
                let xy = [(w0 >> 12) & 0xFFF, w0 & 0xFFF, (w1 >> 12) & 0xFFF, w1 & 0xFFF];
                rects.push(((s0, e0), (s1, e1), xy, top, w1 & 0x0700_0000));
                k += 2;
                continue;
            }
        }
        k += 1;
    }
    if rects.is_empty() {
        return vec![];
    }
    let mut xs: Vec<u64> = vec![];
    let mut ys: Vec<u64> = vec![];
    let mut uses: std::collections::BTreeMap<(bool, u64), usize> = Default::default();
    for r in &rects {
        for (i, &v) in r.2.iter().enumerate() {
            if v % 4 != 0 {
                continue;
            }
            let is_x = i % 2 == 0;
            let list = if is_x { &mut xs } else { &mut ys };
            if !list.contains(&(v / 4)) {
                list.push(v / 4);
            }
            *uses.entry((is_x, v)).or_default() += 1;
        }
    }
    if rects.len() < 2 && uses.values().all(|&n| n < 2) {
        return vec![];
    }
    xs.sort();
    ys.sort();
    let (px, py) = prefix(&text);
    let coord = |v: u64, is_x: bool| -> String {
        if v % 4 != 0 {
            return format!("0x{v:X}");
        }
        let (list, p) = if is_x { (&xs, &px) } else { (&ys, &py) };
        let i = list.iter().position(|&c| c == v / 4).unwrap();
        format!("(({p}{i} << 2) & 0xFFF)")
    };
    let word = |x: u64, y: u64, high: String| -> String {
        format!("({high}({} << 12) | {})", coord(x, true), coord(y, false))
    };
    let mut decl = String::new();
    let indent = {
        let mut p = open;
        while p < close && b[p].is_ascii_whitespace() {
            p += 1;
        }
        let line = text[..p].rfind('\n').map_or(p, |n| n + 1);
        let pad = &text[line..p];
        if pad.trim().is_empty() && !pad.is_empty() { pad.to_string() } else { "    ".to_string() }
    };
    for (list, p) in [(&xs, &px), (&ys, &py)] {
        if list.is_empty() {
            continue;
        }
        let items: Vec<String> = list.iter().enumerate().map(|(i, v)| format!("{p}{i} = {v}")).collect();
        decl.push_str(&format!("\n{indent}s32 {};", items.join(", ")));
    }
    let build = |second: bool| -> String {
        let mut edits: Vec<(usize, usize, String)> = vec![(open, open, decl.clone())];
        for (w0, w1, xy, top, tile) in &rects {
            edits.push((w0.0, w0.1, word(xy[0], xy[1], format!("0x{top:X}000000 | "))));
            if second {
                let high = if *tile != 0 { format!("0x{tile:08X} | ") } else { String::new() };
                edits.push((w1.0, w1.1, word(xy[2], xy[3], high)));
            }
        }
        edits.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
        let mut out = text.clone();
        for (s, e, t) in edits {
            out.replace_range(s..e, &t);
        }
        out
    };
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for second in [true, false] {
        let child = build(second);
        if child != text && !out.iter().any(|(_, t)| t.iter().collect::<String>() == child) {
            out.push((cs(FAMILY), cs(&child)));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "texrect_coordinate_locals.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn rebuilds_rectangle_words_from_coordinate_locals() {
        let src = "void f(void) {\n    W(0xE42801E0, 0x00080000);\n    W(0xB4000000, 0x80);\n    W(0xE44801E0, 0x00280000);\n    W(0xF65003BC, 0x00480000);\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("s32 rx0 = 32, rx1 = 160, rx2 = 288;"), "{}", out[0]);
        assert!(out[0].contains("s32 ry0 = 0, ry1 = 120;"), "{}", out[0]);
        assert!(
            out[0].contains("W((0xE4000000 | (((rx1 << 2) & 0xFFF) << 12) | ((ry1 << 2) & 0xFFF)), ((((rx0 << 2) & 0xFFF) << 12) | ((ry0 << 2) & 0xFFF)));"),
            "{}",
            out[0]
        );
        assert!(out[0].contains("W((0xE4000000 | (((rx2 << 2) & 0xFFF) << 12) | ((ry1 << 2) & 0xFFF)), ((((rx1 << 2) & 0xFFF) << 12) | ((ry0 << 2) & 0xFFF)));"), "{}", out[0]);
        assert!(out[0].contains("W(0xF65003BC, 0x00480000);"), "{}", out[0]);
        assert!(out[1].contains(", 0x00080000);"), "{}", out[1]);
    }

    #[test]
    fn reads_m2c_field_stores() {
        let src = "void f(void) {\n    void *p;\n    M2C_FIELD(p, s32 *, 0) = 0xE42801E0;\n    M2C_FIELD(p, s32 *, 4) = 0x80000;\n    M2C_FIELD(p, s32 *, 0) = 0xE44801E0;\n    M2C_FIELD(p, s32 *, 4) = 0x280000;\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("M2C_FIELD(p, s32 *, 4) = ((((rx1 << 2) & 0xFFF) << 12) | ((ry0 << 2) & 0xFFF));"), "{}", out[0]);
        assert!(out[0].contains("M2C_FIELD(p, s32 *, 0) = (0xE4000000 |"), "{}", out[0]);
    }

    #[test]
    fn needs_a_rectangle_word_and_a_shared_coordinate() {
        assert!(run("void f(void) {\n    W(0xE7000000, 0);\n    W(0xB4000000, 0x80);\n}\n").is_empty());
        assert!(run("void f(void) {\n    W(0xE42801E1, 0x00080003);\n}\n").is_empty());
        assert!(run("void f(void) {\n    if (0xE42801E0 == x) { g(); }\n}\n").is_empty());
    }
}
