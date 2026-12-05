//! A hand-guarded counted `do { } while` with a loop-invariant local set between the guard and the `do`, written back
//! as the `for` loop the game had, the invariant inline where the body reads it.
//!
//! Why (an N64 SN GCC 2.7.2 `-O1` function, 223 instructions, saved best 2 after six agents): the target computes
//! `(arg2 & 0xFF) != 0` after the loop's `blez` guard, stores it to `0x14($sp)` and reloads it in the body, in a
//! 0x58 frame. Agents had written the loop as `i = 0; if (N > 0) { flag = f(arg2); do { .. } while (i < N); }` to get
//! the store after the guard, and two unused `volatile` pads to grow the frame; the spill then sat at 0x1C. Written as
//! `for (i = 0; i < N; i++)` with `f(arg2)` in the condition, loop.c hoists the invariant into the preheader (after the
//! guard jump.c copies for a `for`), reload spills that pseudo at 0x14, and the stale pseudos of the copied entry test
//! take the 8 frame bytes the pads stood for (hypothesis from the `.greg` dumps: the copied test's `lt` pseudos get
//! stack slots after the spilled one). The loop form and the pad drop only pay off together (with the pads: 24), so
//! the combined child is offered as well as the plain ones.
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "guarded_do_invariant_for",
    families: &["guarded_do_invariant_for"],
    needs: &["source", "name"],
    order: 158,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "guarded_do_invariant_for";
const LIMIT: usize = 8;

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn skip_ws(t: &[char], mut i: usize) -> usize {
    while i < t.len() && t[i].is_whitespace() {
        i += 1;
    }
    i
}

fn ident_at(t: &[char], i: usize) -> Option<(String, usize)> {
    if i >= t.len() || !(t[i].is_ascii_alphabetic() || t[i] == '_') || (i > 0 && is_ident_char(t[i - 1])) {
        return None;
    }
    let mut j = i;
    while j < t.len() && is_ident_char(t[j]) {
        j += 1;
    }
    Some((t[i..j].iter().collect(), j))
}

fn lit(t: &[char], i: usize, s: &str) -> Option<usize> {
    let s: Vec<char> = s.chars().collect();
    if t.len() >= i + s.len() && t[i..i + s.len()] == s[..] {
        Some(i + s.len())
    } else {
        None
    }
}

/// Index after the bracket matching the one at `i`.
fn close(t: &[char], i: usize, open: char, shut: char) -> Option<usize> {
    let mut depth = 0i32;
    for (k, &c) in t.iter().enumerate().skip(i) {
        if c == open {
            depth += 1;
        } else if c == shut {
            depth -= 1;
            if depth == 0 {
                return Some(k + 1);
            }
        }
    }
    None
}

fn squash(t: &[char]) -> String {
    t.iter().filter(|c| !c.is_whitespace()).collect()
}

fn idents(t: &str) -> Vec<String> {
    let c: Vec<char> = t.chars().collect();
    let mut out = vec![];
    let mut i = 0;
    while i < c.len() {
        if let Some((w, j)) = ident_at(&c, i) {
            out.push(w);
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

/// Positions of `name` as a whole word in `t`.
fn word_hits(t: &[char], name: &str) -> Vec<usize> {
    let n: Vec<char> = name.chars().collect();
    let mut out = vec![];
    let mut i = 0;
    while i + n.len() <= t.len() {
        if t[i..i + n.len()] == n[..]
            && (i == 0 || !is_ident_char(t[i - 1]))
            && (i + n.len() == t.len() || !is_ident_char(t[i + n.len()]))
        {
            out.push(i);
            i += n.len();
        } else {
            i += 1;
        }
    }
    out
}

/// Whether `body` assigns `name` (`name =`, `name op=`, `name++`, `++name`, `--`).
fn assigns(body: &[char], name: &str) -> bool {
    for h in word_hits(body, name) {
        let after = skip_ws(body, h + name.chars().count());
        let rest: String = body[after..body.len().min(after + 3)].iter().collect();
        if rest.starts_with("++") || rest.starts_with("--") {
            return true;
        }
        if rest.starts_with('=') && !rest.starts_with("==") {
            return true;
        }
        let ops = ["+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>="];
        if ops.iter().any(|o| rest.starts_with(o)) {
            return true;
        }
        let mut b = h;
        while b > 0 && body[b - 1].is_whitespace() {
            b -= 1;
        }
        if b >= 2 && ((body[b - 1] == '+' && body[b - 2] == '+') || (body[b - 1] == '-' && body[b - 2] == '-')) {
            return true;
        }
        if b >= 1 && body[b - 1] == '&' && (b < 2 || body[b - 2] != '&') {
            return true; // address taken: treat as written
        }
    }
    false
}

struct Site {
    start: usize,
    end: usize,
    counter: String,
    bound: String,
    invariants: Vec<(String, String)>,
    body: String,
}

/// `V = 0; if (B > 0 | 0 < B | V < B) { [T = E;]* do { BODY V++; } while (V < B); }` at `at`.
fn site_at(t: &[char], at: usize) -> Option<Site> {
    let (v, i) = ident_at(t, at)?;
    let i = skip_ws(t, i);
    let i = lit(t, i, "=")?;
    let i = skip_ws(t, i);
    let i = lit(t, i, "0")?;
    let i = skip_ws(t, i);
    let i = lit(t, i, ";")?;
    let i = skip_ws(t, i);
    let (kw, i) = ident_at(t, i)?;
    if kw != "if" {
        return None;
    }
    let i = skip_ws(t, i);
    if t.get(i) != Some(&'(') {
        return None;
    }
    let cond_end = close(t, i, '(', ')')?;
    let cond = squash(&t[i + 1..cond_end - 1]);
    let bound = if let Some(b) = cond.strip_suffix(">0") {
        b.to_string()
    } else if let Some(b) = cond.strip_prefix("0<") {
        b.to_string()
    } else if let Some(b) = cond.strip_prefix(&format!("{v}<")) {
        b.to_string()
    } else {
        return None;
    };
    if bound.is_empty() || bound.contains('(') {
        return None; // a call in the bound is evaluated every iteration by a `for`; keep away from it
    }
    let i = skip_ws(t, cond_end);
    if t.get(i) != Some(&'{') {
        return None;
    }
    let block_end = close(t, i, '{', '}')?;
    let mut k = skip_ws(t, i + 1);
    let mut invariants = vec![];
    loop {
        let (w, j) = ident_at(t, k)?;
        if w == "do" {
            k = skip_ws(t, j);
            break;
        }
        let j = skip_ws(t, j);
        let j = lit(t, j, "=")?;
        if t.get(j) == Some(&'=') {
            return None;
        }
        let semi = (j..block_end).find(|&p| t[p] == ';')?;
        let e: String = t[j..semi].iter().collect();
        if e.contains('{') || e.contains('}') {
            return None;
        }
        invariants.push((w, e.trim().to_string()));
        k = skip_ws(t, semi + 1);
    }
    if t.get(k) != Some(&'{') {
        return None;
    }
    let do_end = close(t, k, '{', '}')?;
    let w = skip_ws(t, do_end);
    let (kw, w) = ident_at(t, w)?;
    if kw != "while" {
        return None;
    }
    let w = skip_ws(t, w);
    if t.get(w) != Some(&'(') {
        return None;
    }
    let wc_end = close(t, w, '(', ')')?;
    if squash(&t[w + 1..wc_end - 1]) != format!("{v}<{bound}") {
        return None;
    }
    let w = skip_ws(t, wc_end);
    let w = lit(t, w, ";")?;
    if skip_ws(t, w) != block_end - 1 {
        return None;
    }
    // The body must end with the counter's step and step it nowhere else.
    let inner = &t[k + 1..do_end - 1];
    let mut e = inner.len();
    while e > 0 && inner[e - 1].is_whitespace() {
        e -= 1;
    }
    if e == 0 || inner[e - 1] != ';' {
        return None;
    }
    let semi = e - 1;
    let mut s = semi;
    while s > 0 && inner[s - 1] != ';' && inner[s - 1] != '{' && inner[s - 1] != '}' {
        s -= 1;
    }
    let step = squash(&inner[s..semi]);
    if step != format!("{v}++") && step != format!("++{v}") && step != format!("{v}+=1") {
        return None;
    }
    let body = &inner[..s];
    if assigns(body, &v) || !word_hits(body, "continue").is_empty() {
        return None;
    }
    // Every invariant reads nothing the body or a later invariant writes, and is not the counter.
    for (n, (name, expr)) in invariants.iter().enumerate() {
        if name == &v || assigns(body, name) {
            return None;
        }
        for id in idents(expr) {
            if id == v || assigns(body, &id) || invariants[n..].iter().any(|(m, _)| m == &id) {
                return None;
            }
        }
    }
    Some(Site { start: at, end: block_end, counter: v, bound, invariants, body: body.iter().collect() })
}

/// `volatile T name;` declarations whose name is used nowhere else in `func`: a search's frame pads.
fn unused_volatile_pads(func: &[char]) -> Vec<(usize, usize)> {
    let mut out = vec![];
    for h in word_hits(func, "volatile") {
        let mut ls = h;
        while ls > 0 && func[ls - 1] != '\n' && func[ls - 1] != ';' && func[ls - 1] != '{' && func[ls - 1] != '}' {
            ls -= 1;
        }
        if func[ls..h].iter().any(|c| !c.is_whitespace()) {
            continue; // a cast or a qualifier mid-statement, not a declaration
        }
        let Some(semi) = (h..func.len()).find(|&p| func[p] == ';') else { continue };
        let decl: String = func[h..semi].iter().collect();
        if decl.contains('(') || decl.contains('=') || decl.contains(',') || decl.contains('[') || decl.contains('*') {
            continue;
        }
        let words = idents(&decl);
        let Some(name) = words.last() else { continue };
        if words.len() < 3 || word_hits(func, name).len() != 1 {
            continue;
        }
        let mut le = semi + 1;
        while le < func.len() && func[le] != '\n' && func[le].is_whitespace() {
            le += 1;
        }
        if le < func.len() && func[le] == '\n' {
            le += 1;
        }
        let mut ls2 = ls;
        while ls2 > 0 && func[ls2 - 1] != '\n' && func[ls2 - 1].is_whitespace() {
            ls2 -= 1;
        }
        out.push((ls2, le));
    }
    out
}

fn substitute(body: &str, name: &str, expr: &str) -> String {
    let b: Vec<char> = body.chars().collect();
    let n = name.chars().count();
    let mut out = String::new();
    let mut last = 0;
    for h in word_hits(&b, name) {
        out.extend(b[last..h].iter());
        out.push('(');
        out.push_str(expr);
        out.push(')');
        last = h + n;
    }
    out.extend(b[last..].iter());
    out
}

fn remove_spans(t: &[char], spans: &[(usize, usize)]) -> Vec<char> {
    let mut out = vec![];
    let mut last = 0;
    let mut s = spans.to_vec();
    s.sort();
    for (a, b) in s {
        if a < last {
            continue;
        }
        out.extend_from_slice(&t[last..a]);
        last = b;
    }
    out.extend_from_slice(&t[last..]);
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let name: String = name.iter().collect();
    let Some(def) = word_hits(source, &name).into_iter().find(|&h| {
        let after = skip_ws(source, h + name.chars().count());
        source.get(after) == Some(&'(')
            && close(source, after, '(', ')').map(|e| source.get(skip_ws(source, e)) == Some(&'{')).unwrap_or(false)
    }) else {
        return vec![];
    };
    let open = skip_ws(source, close(source, skip_ws(source, def + name.chars().count()), '(', ')').unwrap());
    let Some(func_end) = close(source, open, '{', '}') else { return vec![] };
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let mut push = |text: Vec<char>, out: &mut Vec<(Vec<char>, Vec<char>)>| {
        if text != source && !out.iter().any(|(_, t)| *t == text) && out.len() < LIMIT {
            out.push((cs(FAMILY), text));
        }
    };
    let mut at = open + 1;
    while at < func_end {
        let site = if at > 0 && is_ident_char(source[at - 1]) { None } else { site_at(source, at) };
        let Some(site) = site else {
            at += 1;
            continue;
        };
        let rest_uses = |n: &str| {
            let outside: Vec<char> = source[open..site.start].iter().chain(source[site.end..func_end].iter()).copied().collect();
            word_hits(&outside, n)
        };
        let (v, b) = (&site.counter, &site.bound);
        let header = format!("for ({v} = 0; {v} < {b}; {v}++)\n  {{");
        // Kept as the body's first statements (loop.c hoists them back out).
        let kept: String = site.invariants.iter().map(|(n, e)| format!("\n    {n} = {e};")).collect();
        let a = format!("{header}{kept}{}\n  }}", site.body.trim_end());
        // Inline where the local is read only in the body (and declared once outside).
        let mut inlined = site.body.clone();
        let mut ok = true;
        for (n, e) in site.invariants.iter().rev() {
            if rest_uses(n).len() > 1 {
                ok = false;
                break;
            }
            inlined = substitute(&inlined, n, e);
        }
        let mut forms = vec![a];
        if ok && !site.invariants.is_empty() {
            forms.insert(0, format!("{header}{}\n  }}", inlined.trim_end()));
        }
        for form in forms {
            let mut text: Vec<char> = source[..site.start].to_vec();
            text.extend(form.chars());
            text.extend_from_slice(&source[site.end..]);
            let pads = {
                let shift = (text.len() as isize) - (source.len() as isize);
                let fend = (func_end as isize + shift) as usize;
                unused_volatile_pads(&text[open..fend]).into_iter().map(|(x, y)| (x + open, y + open)).collect::<Vec<_>>()
            };
            if !pads.is_empty() {
                // Together first: the pads were only there to make the `do` form's frame (see the module note).
                push(remove_spans(&text, &pads), &mut out);
            }
            push(text, &mut out);
        }
        at = site.end;
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_do_invariant_for.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "s32 f(s16 *a, s32 arg2)\n{\n  s32 i;\n  s32 best;\n  volatile s32 pad;\n  s32 flag;\n  volatile s32 pad2;\n  u8 *p;\n  best = 0;\n  i = 0;\n  if (N > 0)\n  {\n    flag = g(arg2 & 0xFF);\n    do\n    {\n      p = T + (i * 0x270);\n      if (g(p[4]) & (flag & 1))\n      {\n        best = i;\n      }\n      i++;\n    }\n    while (i < N);\n  }\n  return best;\n}\n";

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn writes_the_for_loop_with_the_invariant_inline_and_the_pads_dropped() {
        let out = texts(SRC);
        let first = &out[0];
        assert!(first.contains("for (i = 0; i < N; i++)"), "{first}");
        assert!(first.contains("if (g(p[4]) & ((g(arg2 & 0xFF)) & 1))"), "{first}");
        assert!(!first.contains("volatile"), "{first}");
        assert!(!first.contains("do\n"), "{first}");
        assert!(!first.contains("flag ="), "{first}");
        // The plain loop form keeps the pads, and a child keeps the assignment as the body's first statement.
        assert!(out.iter().any(|t| t.contains("volatile s32 pad;") && t.contains("for (i = 0;")));
        assert!(out.iter().any(|t| t.contains("{\n    flag = g(arg2 & 0xFF);\n") && t.contains("for (i = 0;")));
    }

    #[test]
    fn leaves_loops_whose_invariant_the_body_writes() {
        let src = SRC.replace("best = i;", "best = i; flag = 0;");
        let out = texts(&src);
        assert!(out.is_empty(), "{out:?}");
    }

    #[test]
    fn leaves_a_body_that_steps_the_counter_elsewhere() {
        let src = SRC.replace("best = i;", "best = i; i += 2;");
        assert!(texts(&src).is_empty());
    }

    #[test]
    fn keeps_used_volatiles() {
        let src = SRC.replace("best = 0;", "best = 0; pad = 1;");
        let out = texts(&src);
        assert!(out[0].contains("volatile s32 pad;") && !out[0].contains("volatile s32 pad2;"), "{}", out[0]);
    }
}
