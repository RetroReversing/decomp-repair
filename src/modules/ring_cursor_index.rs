//! A cursor walked through a ring buffer beside its index, reset to the buffer's start when the index wraps, written as
//! the index into the buffer's array: `p = (Rec *)((u8 *)r + i * 12); .. p->pts[0].x ..; p = (Rec *)((u8 *)p + 12);
//! i++; if (i == 15) { p = r; i = 0; }` (or `p = &r->pts[i]; .. p->x ..; p++; i++; if (..) { p = r->pts; i = 0; }`)
//! as `.. r->pts[i].x ..; i++; if (i == 15) { i = 0; }`. A `do { } while (0)` holding only the two resets goes too.
//!
//! Why (an N64 SN GCC 2.8.1 `-O2 -mfp64` 644-instruction particle trail, docs/learnings in decompdecomp): loop.c
//! (`basic_induction_var`) takes `i = 0` as a biv "increment" of a loop with no inner loop, so `&r->pts[i]` is a giv of
//! `i` that strength reduction keeps in a register stepped by 12 and set to `r` where `i` is reset (the target's
//! `addiu $a2, $a2, 0xc` .. `move $a2, $s2; move $s0, $zero`), its start copied from the address the code before the
//! loop computed (`move $a2, $s3`). A user cursor is a biv of its own that loop.c eliminates into givs (`addiu $a2,
//! $s2, 0x10` and offsets -8, -4, 0) unless the loop has an inner loop, which is why searches kept a `do { } while (0)`
//! around the reset; and its pseudo outranked the buffer pointer for a saved register. The index form is the source.
//!
//! The cursor must appear only in its start, its steps (each beside the index's `++`), its resets (each beside the
//! index's `= 0`) and reads of the buffer's element (`p->pts[0]` for a cursor typed as the buffer, `p->` for one typed
//! as the element).
use super::csource::find;
use super::RustRepairMeta;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "ring_cursor_index",
    families: &["ring_cursor_index"],
    needs: &["source", "name"],
    order: 1005,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "ring_cursor_index";
const NEAR: usize = 3;
type S = Vec<char>;

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_ident(s: &str) -> bool {
    !s.is_empty() && !s.starts_with(|c: char| c.is_ascii_digit()) && s.chars().all(ident_char)
}

fn is_atom(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| ident_char(c) || c == '<' || c == '>' || c == '.')
}

/// A statement without whitespace, `sizeof(X)` as `sizeof<X>`, and the parentheses around atoms, around a cast atom
/// and around a product added to something dropped: `(T *) (((u8 *) b) + (i * (sizeof(E))))` is `(T*)((u8*)b+i*sizeof<E>)`.
fn canon(text: &str) -> String {
    let mut s: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    while let Some(at) = s.find("sizeof(") {
        let rest = &s[at + 7..];
        let Some(end) = rest.find(')') else { break };
        let inner = rest[..end].to_string();
        if !is_atom(&inner) {
            break;
        }
        s = format!("{}sizeof<{}>{}", &s[..at], inner, &rest[end + 1..]);
    }
    loop {
        let c: Vec<char> = s.chars().collect();
        let mut changed = None;
        for i in 0..c.len() {
            if c[i] != '(' || (i > 0 && (ident_char(c[i - 1]) || c[i - 1] == ')' || c[i - 1] == ']')) {
                continue;
            }
            let Some(j) = (i + 1..c.len()).find(|&j| c[j] == '(' || c[j] == ')') else { continue };
            if c[j] == ')' {
                let inner: String = c[i + 1..j].iter().collect();
                let after = c.get(j + 1).copied();
                let product = inner.split('*').count() == 2 && inner.split('*').all(is_atom)
                    && i > 0 && c[i - 1] == '+' && matches!(after, Some(')') | Some(';'));
                // `(T*)` is a cast, kept; `(x)` and `(a*b)` after `+` are dropped.
                if is_atom(&inner) || product {
                    changed = Some((i, j));
                    break;
                }
                continue;
            }
            // `((T*)x)`: a cast applied to an atom, in parentheses of its own.
            let Some(k) = (j + 1..c.len()).find(|&k| c[k] == ')') else { continue };
            let cast: String = c[j + 1..k].iter().collect();
            if !cast.ends_with('*') || !is_ident(cast.trim_end_matches('*')) {
                continue;
            }
            let Some(m) = (k + 1..c.len()).find(|&m| !(ident_char(c[m]) || c[m] == '<' || c[m] == '>')) else { continue };
            if m > k + 1 && c[m] == ')' {
                changed = Some((i, m));
                break;
            }
        }
        let Some((i, j)) = changed else { break };
        let c: Vec<char> = s.chars().collect();
        s = c[..i].iter().chain(&c[i + 1..j]).chain(&c[j + 1..]).collect();
    }
    s
}

#[derive(Clone, Copy, PartialEq)]
enum Form {
    /// the cursor has the buffer's type: `p->F[0]` reads the element
    Record,
    /// the cursor points at the element: `p->x` reads it
    Element,
}

struct Cursor {
    p: String,
    base: String,
    index: String,
    field: String,
    form: Form,
    size: String,
}

const BYTES: &[&str] = &["u8", "s8", "char"];

/// `p=(T*)((u8*)b+i*K);` or `p=&b->F[i];`, the cursor's start.
fn start(c: &str) -> Option<(String, String, String, String, Option<String>)> {
    let (lhs, rhs) = c.strip_suffix(';')?.split_once('=')?;
    if !is_ident(lhs) {
        return None;
    }
    if let Some(r) = rhs.strip_prefix('&') {
        let (b, rest) = r.split_once("->")?;
        let (f, rest) = rest.split_once('[')?;
        let i = rest.strip_suffix(']')?;
        if is_ident(b) && is_ident(f) && is_ident(i) && i != lhs && b != lhs {
            return Some((lhs.into(), b.into(), i.into(), f.into(), None));
        }
        return None;
    }
    let r = rhs.strip_prefix('(')?;
    let (ty, r) = r.split_once(")(")?;
    if !ty.ends_with('*') || !is_ident(ty.trim_end_matches('*')) {
        return None;
    }
    let r = r.strip_suffix(')')?.strip_prefix('(')?;
    let (cast, r) = r.split_once(')')?;
    if !BYTES.contains(&cast.trim_end_matches('*')) || !cast.ends_with('*') {
        return None;
    }
    let (b, prod) = r.split_once('+')?;
    let (x, y) = prod.split_once('*')?;
    let (i, k) = if is_ident(x) && !x.starts_with("sizeof") { (x, y) } else { (y, x) };
    if is_ident(b) && is_ident(i) && is_atom(k) && i != lhs && b != lhs {
        return Some((lhs.into(), b.into(), i.into(), String::new(), Some(k.into())));
    }
    None
}

fn is_step(c: &str, cur: &Cursor) -> bool {
    let p = &cur.p;
    match cur.form {
        Form::Element => [format!("{p}++;"), format!("++{p};"), format!("{p}+=1;"), format!("{p}={p}+1;")].contains(&c.to_string()),
        Form::Record => BYTES.iter().any(|b| {
            c.strip_prefix(&format!("{p}=(")).and_then(|r| r.split_once(")((")).is_some_and(|(ty, r)| {
                ty.ends_with('*') && r == format!("{b}*){p}+{});", cur.size)
            })
        }),
    }
}

fn is_reset(c: &str, cur: &Cursor) -> bool {
    let (p, b, f) = (&cur.p, &cur.base, &cur.field);
    match cur.form {
        Form::Record => c == format!("{p}={b};"),
        Form::Element => c == format!("{p}={b}->{f};") || c == format!("{p}=&{b}->{f}[0];"),
    }
}

fn index_step(c: &str, i: &str) -> bool {
    [format!("{i}++;"), format!("++{i};"), format!("{i}+=1;"), format!("{i}={i}+1;")].contains(&c.to_string())
}

/// The spans of `p` as a word in `line`.
fn words(line: &[char], w: &[char]) -> Vec<usize> {
    let mut out = vec![];
    let mut i = 0;
    while i + w.len() <= line.len() {
        if line[i..i + w.len()] == *w && (i == 0 || !ident_char(line[i - 1]))
            && line.get(i + w.len()).is_none_or(|&c| !ident_char(c))
        {
            out.push(i);
            i += w.len();
        } else {
            i += 1;
        }
    }
    out
}

fn skip_ws(t: &[char], mut i: usize) -> usize {
    while i < t.len() && t[i].is_whitespace() {
        i += 1;
    }
    i
}

fn eat(t: &[char], i: usize, s: &str) -> Option<usize> {
    let i = skip_ws(t, i);
    let c: Vec<char> = s.chars().collect();
    (t.len() >= i + c.len() && t[i..i + c.len()] == c[..]).then_some(i + c.len())
}

/// The end of the element read at `at` (the cursor's word): `p->F[0]` (record) or `p->` (element), or None.
fn read_end(t: &[char], at: usize, cur: &Cursor) -> Option<usize> {
    let i = eat(t, at + cur.p.chars().count(), "->")?;
    if cur.form == Form::Element {
        return Some(i);
    }
    let i = eat(t, i, &cur.field)?;
    let i = eat(t, i, "[")?;
    let i = eat(t, i, "0")?;
    eat(t, i, "]")
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(S, S)> {
    let Some((lo, hi)) = find(source, name) else { return vec![] };
    let hi = hi.min(source.len());
    let Some(open) = (lo..hi).find(|&i| source[i] == '{') else { return vec![] };
    let mut spans = vec![];
    let mut s = open + 1;
    for i in open + 1..hi {
        if source[i] == '\n' {
            spans.push((s, i));
            s = i + 1;
        }
    }
    let lines: Vec<String> = spans.iter().map(|&(a, b)| source[a..b].iter().collect()).collect();
    let canons: Vec<String> = lines.iter().map(|l| canon(l)).collect();
    let mut out: Vec<(S, S)> = vec![];
    for (n, c) in canons.iter().enumerate() {
        let Some((p, base, index, field, size)) = start(c) else { continue };
        let cur = Cursor {
            form: if size.is_some() { Form::Record } else { Form::Element },
            size: size.unwrap_or_default(),
            field,
            p,
            base,
            index,
        };
        let pw: Vec<char> = cur.p.chars().collect();
        // Every other line naming the cursor: a step, a reset, a declaration or reads of the element.
        let (mut drop, mut steps, mut resets) = (vec![n], 0, 0);
        let mut field = cur.field.clone();
        let mut ok = true;
        for (m, l) in lines.iter().enumerate() {
            if m == n {
                continue;
            }
            let lc: Vec<char> = l.chars().collect();
            let at = words(&lc, &pw);
            if at.is_empty() {
                continue;
            }
            let near = |test: &dyn Fn(&str) -> bool| {
                (m.saturating_sub(NEAR)..(m + NEAR + 1).min(lines.len())).any(|k| k != m && test(&canons[k]))
            };
            if m < n {
                // only the declaration may come first
                let decl = canons[m].trim_end_matches(';');
                if decl.ends_with(&format!("*{}", cur.p)) && is_ident(decl[..decl.len() - cur.p.len()].trim_end_matches('*')) {
                    drop.push(m);
                    continue;
                }
                ok = false;
                break;
            }
            if is_step(&canons[m], &cur) {
                if !near(&|c| index_step(c, &cur.index)) {
                    ok = false;
                    break;
                }
                steps += 1;
                drop.push(m);
                continue;
            }
            if is_reset(&canons[m], &cur) {
                if !near(&|c| c == format!("{}=0;", cur.index)) {
                    ok = false;
                    break;
                }
                resets += 1;
                drop.push(m);
                continue;
            }
            if cur.form == Form::Record && field.is_empty() {
                // the buffer's array member is the one the first read names: `p->F[0]`
                let Some(i) = eat(&lc, at[0] + pw.len(), "->") else { ok = false; break };
                let j = skip_ws(&lc, i);
                let k = (j..lc.len()).find(|&k| !ident_char(lc[k])).unwrap_or(lc.len());
                field = lc[j..k].iter().collect();
            }
            let cur2 = Cursor { field: field.clone(), p: cur.p.clone(), base: cur.base.clone(), index: cur.index.clone(), form: cur.form, size: cur.size.clone() };
            if !at.iter().all(|&a| read_end(&lc, a, &cur2).is_some()) {
                ok = false;
                break;
            }
        }
        if !ok || steps == 0 || resets == 0 || field.is_empty() {
            continue;
        }
        let cur = Cursor { field, ..cur };
        let mut text: S = vec![];
        let mut last = 0;
        let mut drop_spans: Vec<(usize, usize)> = drop.iter().map(|&m| (spans[m].0, spans[m].1 + 1)).collect();
        drop_spans.sort();
        // a `do {` .. `} while (0);` around a reset and the index's `= 0` only: unwrapped
        for &m in &drop {
            if !is_reset(&canons[m], &cur) {
                continue;
            }
            // `do {`, the reset, `i = 0;`, `} while (0);`, on lines of their own (either reset first)
            let zero = format!("{}=0;", cur.index);
            let filled: Vec<usize> = (0..canons.len()).filter(|&k| !canons[k].is_empty()).collect();
            let Some(at) = filled.iter().position(|&k| k == m) else { continue };
            let (first, after) = if at + 1 < filled.len() && canons[filled[at + 1]] == zero {
                (at, at + 2)
            } else if at > 0 && canons[filled[at - 1]] == zero {
                (at - 1, at + 1)
            } else {
                continue;
            };
            let mut head = vec![];
            if first >= 1 && canons[filled[first - 1]] == "do{" {
                head.push(filled[first - 1]);
            } else if first >= 2 && canons[filled[first - 1]] == "{" && canons[filled[first - 2]] == "do" {
                head.extend([filled[first - 2], filled[first - 1]]);
            } else {
                continue;
            }
            let mut tail = vec![];
            if after < filled.len() && canons[filled[after]] == "}while(0);" {
                tail.push(filled[after]);
            } else if after + 1 < filled.len() && canons[filled[after]] == "}" && canons[filled[after + 1]] == "while(0);" {
                tail.extend([filled[after], filled[after + 1]]);
            } else {
                continue;
            }
            for k in head.into_iter().chain(tail) {
                drop_spans.push((spans[k].0, spans[k].1 + 1));
            }
        }
        drop_spans.sort();
        drop_spans.dedup();
        let read: S = format!("{}->{}[{}]", cur.base, cur.field, cur.index).chars().collect();
        for &(a, b) in &drop_spans {
            if a < last {
                continue;
            }
            text.extend(rewrite(&source[last..a], &pw, &read, &cur));
            last = b;
        }
        text.extend(rewrite(&source[last..], &pw, &read, &cur));
        if text != source && !out.iter().any(|(_, t)| *t == text) {
            out.push((FAMILY.chars().collect(), text));
        }
    }
    out
}

/// `chunk` with every element read through the cursor written through the base and index.
fn rewrite(chunk: &[char], pw: &[char], read: &[char], cur: &Cursor) -> S {
    let mut out = vec![];
    let mut i = 0;
    for a in words(chunk, pw) {
        let Some(e) = read_end(chunk, a, cur) else { continue };
        out.extend_from_slice(&chunk[i..a]);
        out.extend_from_slice(read);
        if cur.form == Form::Element {
            out.push('.');
        }
        i = e;
    }
    out.extend_from_slice(&chunk[i..]);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ring_cursor_index.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::cs;
    use super::*;

    const SRC: &str = "void f(Trail *trail, Vec *pos, Vtx *v, u32 n) {
    Trail *point;
    s32 index;
    u32 i;
    index = trail->index;
    point = (Trail *) (((u8 *) trail) + (index * (sizeof(Vec))));
    lo.x = point->points[0].x - pos->x;
    for (i = 0; i < n; i++) {
        v[i].x = lo.x;
        point = (Trail *) (((u8 *) point) + (sizeof(Vec)));
        index++;
        if (index == 15)
        {
            do
            {
                point = trail;
                index = 0;
            }
            while (0);
        }
        lo.x = point->points[0].x - pos->x;
    }
}
";

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn reads_the_ring_through_its_index() {
        let out = texts(SRC);
        assert_eq!(out.len(), 1, "{out:?}");
        let t = &out[0];
        assert!(!t.contains("point =") && !t.contains("*point"), "{t}");
        assert!(!t.contains("while (0)"), "{t}");
        assert_eq!(t.matches("lo.x = trail->points[index].x - pos->x;").count(), 2, "{t}");
        assert!(t.contains("        index++;\n        if (index == 15)\n        {\n                index = 0;\n        }\n"), "{t}");
    }

    #[test]
    fn element_cursor() {
        let src = "void f(Trail *trail, Vec *pos, u32 n) {
    Vec *pt;
    s32 index;
    index = trail->index;
    pt = &trail->points[index];
    a = pt->x;
    while (n--) {
        pt++;
        index++;
        if (index == 15) {
            index = 0;
            pt = trail->points;
        }
        a += pt->x + pt->y;
    }
}
";
        let out = texts(src);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("a = trail->points[index].x;"), "{}", out[0]);
        assert!(out[0].contains("a += trail->points[index].x + trail->points[index].y;"), "{}", out[0]);
        assert!(!out[0].contains("pt"), "{}", out[0]);
    }

    #[test]
    fn needs_the_index_reset_beside_the_cursor_reset() {
        let src = SRC.replace("                index = 0;\n", "");
        assert!(texts(&src).is_empty());
    }

    #[test]
    fn keeps_a_cursor_used_otherwise() {
        let src = SRC.replace("        v[i].x = lo.x;\n", "        v[i].x = lo.x;\n        g(point);\n");
        assert!(texts(&src).is_empty());
    }
}
