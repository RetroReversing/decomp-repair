//! Rust-only repair: a counter's constant start written above the call in front of it, so the counter crosses that call
//! and takes a saved register, offered together with the assignment webs that then belong in other variables.
//!
//! ```text
//! /* mode 2 */ n2 = 0; .. list[n2++] = o; .. f(list, n2);           /* mode 2 */ n = 0; .. list[n++] = o; .. f(list, n);
//! loop:      t = T[i]; .. use(t) ..                                loop:      t = T[i]; .. use(t) ..
//! /* mode 3 */ n2 = 0;                                           /* mode 3 */ n2 = 0;
//!            g();                                         ->                n = 1;
//!            list[0] = o; n = 1; .. f(list, n); f(l2, n2);                  g();
//! loop:      n = T[i]; .. use(n) ..                                         list[0] = o; .. f(list, n); f(l2, n2);
//!                                                                 loop:      t = T[i]; .. use(t) ..
//! ```
//!
//! Why: on a 1537-instruction N64 draw routine (SN GCC 2.7.2 `-G0 -mips3 -O2`) the target keeps a list count in a saved
//! register (`$s2`) although its `li 1` comes after the call in front of it. GCC 2.7's sched.c only stops a pseudo's set
//! from moving across a call when the pseudo crosses no call yet (`reg_n_calls_crossed == 0`); a count written above the
//! call crosses it, so it is given a callee-saved register and the first scheduler then sinks the `li` below the call.
//! The rest is which C variable holds which value: global.c merges a dying temporary's register preferences into the
//! variable it is copied to (`expand_preferences`), so a table value copied into the count (an `a1` argument of
//! `f(list, n)`) loaded into `$a1` where the target has `$a0`, and a variable that holds both the earlier mode's count and
//! this one ranks above the second count. From the saved best at 65 (count started after the call, the last loop's value
//! in the count, the earlier mode's count in the second count): the start above the call alone 65, the loop's value
//! moved to the loops' variable alone 481, the earlier count moved alone 80, the first two together 30, all three 0.
//! `statement_hoist_over_call` and the web families offer each edit alone; none offers them together.
//!
//! A web (an assignment of a scalar local and every read it reaches, joined where two assignments reach one read) moves
//! to another local of the same type only where that local is dead over the whole web, so each child is the same
//! program. Functions with `goto` are declined.

use super::cs;
use super::integer_repair_support::{edit, view};
use super::local_web_split::is_loop;
use super::RustRepairMeta;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "call_crossing_web_moves",
    families: &["call_crossing_web_moves"],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "call_crossing_web_moves";
const LIMIT: usize = 48;
/// How many statements may sit between the call and the constant start it is moved above.
const REACH: usize = 2;
const INT_TYPES: [&str; 14] =
    ["s32", "u32", "s16", "u16", "s8", "u8", "int", "short", "long", "char", "unsigned", "signed", "size_t", "s64"];

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn skip_back_ws(t: &[char], mut at: usize, lo: usize) -> usize {
    while at > lo && t[at - 1].is_whitespace() {
        at -= 1;
    }
    at
}

fn skip_ws(t: &[char], mut at: usize, hi: usize) -> usize {
    while at < hi && t[at].is_whitespace() {
        at += 1;
    }
    at
}

fn line_start(t: &[char], at: usize) -> usize {
    t[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1)
}

fn line_end(t: &[char], at: usize) -> usize {
    t[at..].iter().position(|&c| c == '\n').map_or(t.len(), |p| at + p + 1)
}

/// Every `{ .. }` pair inside `lo..hi`, by its opening brace.
fn blocks(clean: &[char], lo: usize, hi: usize) -> Vec<(usize, usize)> {
    let (mut stack, mut out) = (vec![], vec![]);
    for at in lo..hi {
        match clean[at] {
            '{' => stack.push(at),
            '}' => {
                if let Some(o) = stack.pop() {
                    out.push((o, at));
                }
            }
            _ => {}
        }
    }
    out.sort();
    out
}

fn innermost(blocks: &[(usize, usize)], pos: usize) -> (usize, usize) {
    let mut best = (0, usize::MAX);
    for &(a, b) in blocks {
        if a < pos && pos < b && (best.1 == usize::MAX || a > best.0) {
            best = (a, b);
        }
    }
    best
}

fn encloses(block: (usize, usize), pos: usize) -> bool {
    block.0 < pos && pos < block.1
}

/// Parenthesis depth in front of every position of `lo..hi`.
fn depths(clean: &[char], lo: usize, hi: usize) -> Vec<i64> {
    let mut out = vec![0; hi - lo];
    let mut d = 0;
    for at in lo..hi {
        out[at - lo] = d;
        match clean[at] {
            '(' => d += 1,
            ')' => d -= 1,
            _ => {}
        }
    }
    out
}

struct Local {
    name: Text,
    ty: Text,
    decl: (usize, usize),
}

/// The function's own scalar integer locals, one declarator per line at the top of its body.
fn locals(clean: &[char], lo: usize, hi: usize, blocks_: &[(usize, usize)], function: (usize, usize)) -> Vec<Local> {
    let mut out: Vec<Local> = vec![];
    let mut at = lo;
    while at < hi {
        let end = line_end(clean, at).min(hi);
        let line: Text = clean[at..end].to_vec();
        let text = s(&line);
        let trimmed = text.trim();
        if innermost(blocks_, at) == function {
            if let Some(body) = trimmed.strip_suffix(';') {
                let words: Vec<&str> = body.split_whitespace().collect();
                if words.len() >= 2 {
                    let name = words[words.len() - 1];
                    let ty = &words[..words.len() - 1];
                    let plain = name.chars().all(ident) && !name.starts_with(|c: char| c.is_ascii_digit());
                    if plain && ty.iter().all(|w| INT_TYPES.contains(w)) {
                        let col = at + line.iter().position(|c| !c.is_whitespace()).unwrap_or(0);
                        out.push(Local { name: cs(name), ty: cs(&ty.join(" ")), decl: (col, end) });
                    }
                }
            }
        }
        at = end;
    }
    let mut seen: Vec<Text> = vec![];
    let dup: Vec<Text> = out.iter().filter_map(|l| if seen.contains(&l.name) { Some(l.name.clone()) } else { seen.push(l.name.clone()); None }).collect();
    out.retain(|l| !dup.contains(&l.name));
    out
}

fn mentions(clean: &[char], name: &[char], lo: usize, hi: usize) -> Vec<usize> {
    let mut out = vec![];
    let n = name.len();
    let mut at = lo;
    while at + n <= hi {
        if clean[at..at + n] == *name
            && (at == 0 || !ident(clean[at - 1]))
            && (at + n >= clean.len() || !ident(clean[at + n]))
        {
            let before = skip_back_ws(clean, at, lo);
            let member = before > 0 && (clean[before - 1] == '.' || (before > 1 && clean[before - 2] == '-' && clean[before - 1] == '>'));
            if !member {
                out.push(at);
            }
            at += n;
        } else {
            at += 1;
        }
    }
    out
}

#[derive(Clone)]
struct Assign {
    at: usize,
    stmt_end: usize,
    block: (usize, usize),
    constant: bool,
}

struct Web {
    members: Vec<usize>,
    lo: usize,
    hi: usize,
    assigns: Vec<usize>,
}

struct Var {
    local: usize,
    assigns: Vec<Assign>,
    webs: Vec<Web>,
}

fn find(parent: &mut [usize], mut k: usize) -> usize {
    while parent[k] != k {
        parent[k] = parent[parent[k]];
        k = parent[k];
    }
    k
}

fn constant_rhs(t: &[char]) -> bool {
    let x: String = t.iter().filter(|c| !c.is_whitespace()).collect();
    let x = x.strip_prefix('-').unwrap_or(&x);
    !x.is_empty()
        && (x.chars().all(|c| c.is_ascii_digit())
            || (x.len() > 2 && (x.starts_with("0x") || x.starts_with("0X")) && x[2..].chars().all(|c| c.is_ascii_hexdigit())))
}

/// The assignment webs of one local, or `None` when one of its reads has no assignment that reaches it first.
#[allow(clippy::too_many_arguments)]
fn analyse(
    clean: &[char], local: &Local, k: usize, lo: usize, hi: usize, blocks_: &[(usize, usize)], parens: &[i64], loops: &[(usize, usize)],
    headers: &[(usize, usize)],
) -> Option<Var> {
    let all = mentions(clean, &local.name, lo, hi);
    let found: Vec<usize> = all.into_iter().filter(|&m| !(local.decl.0 <= m && m < local.decl.1)).collect();
    let mut assigns: Vec<Assign> = vec![];
    let mut reads: Vec<usize> = vec![];
    for &m in &found {
        if headers.iter().any(|&(a, b)| a < m && m < b) {
            return None;
        }
        let before = skip_back_ws(clean, m, lo);
        if before > lo && clean[before - 1] == '&' && !(before > lo + 1 && clean[before - 2] == '&') {
            return None;
        }
        let after = skip_ws(clean, m + local.name.len(), hi);
        let assign = after + 1 < hi
            && clean[after] == '='
            && clean[after + 1] != '='
            && parens[m - lo] == 0
            && before > lo
            && matches!(clean[before - 1], ';' | '{' | '}');
        if !assign {
            reads.push(m);
            continue;
        }
        let mut stop = after;
        let mut d = 0i64;
        while stop < hi {
            match clean[stop] {
                '(' => d += 1,
                ')' => d -= 1,
                ';' if d == 0 => break,
                _ => {}
            }
            stop += 1;
        }
        if stop >= hi {
            return None;
        }
        let constant = constant_rhs(&clean[after + 1..stop]);
        assigns.push(Assign { at: m, stmt_end: stop + 1, block: innermost(blocks_, m), constant });
    }
    if assigns.is_empty() {
        return None;
    }
    let mut parent: Vec<usize> = (0..assigns.len()).collect();
    let mut owned: Vec<(usize, usize)> = vec![];
    for &r in &reads {
        // the latest assignment before the read whose block holds the read
        let owner = (0..assigns.len()).filter(|&a| assigns[a].stmt_end <= r && encloses(assigns[a].block, r)).max_by_key(|&a| assigns[a].at)?;
        owned.push((r, owner));
        for a in 0..assigns.len() {
            if a == owner {
                continue;
            }
            let other = &assigns[a];
            // an assignment between the owner and the read that does not hold the read may reach it
            let between = assigns[owner].at < other.at && other.stmt_end <= r;
            // so may one later in a loop that holds the read but not the owner
            let carried = loops.iter().any(|&l| encloses(l, r) && encloses(l, other.at) && !encloses(l, assigns[owner].at));
            if between || carried {
                let (x, y) = (find(&mut parent, a), find(&mut parent, owner));
                parent[x] = y;
            }
        }
    }
    // an assignment that reads the local itself joins the web that reaches that read
    for (r, owner) in owned.clone() {
        for a in 0..assigns.len() {
            if assigns[a].at < r && r < assigns[a].stmt_end {
                let (x, y) = (find(&mut parent, a), find(&mut parent, owner));
                parent[x] = y;
            }
        }
    }
    let mut webs: Vec<Web> = vec![];
    let mut roots: Vec<usize> = vec![];
    for a in 0..assigns.len() {
        let root = find(&mut parent, a);
        let at = match roots.iter().position(|&x| x == root) {
            Some(p) => p,
            None => {
                roots.push(root);
                webs.push(Web { members: vec![], lo: usize::MAX, hi: 0, assigns: vec![] });
                webs.len() - 1
            }
        };
        webs[at].assigns.push(a);
        webs[at].members.push(assigns[a].at);
    }
    for (r, owner) in owned {
        let root = find(&mut parent, owner);
        let at = roots.iter().position(|&x| x == root).unwrap();
        webs[at].members.push(r);
    }
    for w in &mut webs {
        w.members.sort();
        w.lo = w.members[0];
        w.hi = *w.members.last().unwrap() + local.name.len();
        // a web that a loop carries around lives through the whole loop
        for &l in loops {
            let inside = w.members.iter().filter(|&&m| encloses(l, m)).count();
            if inside > 0 && w.assigns.iter().any(|&a| !encloses(l, assigns[a].at)) {
                let outer_reads = w.members.iter().any(|&m| encloses(l, m) && !w.assigns.iter().any(|&a| assigns[a].at == m));
                let inner_assign = w.assigns.iter().any(|&a| encloses(l, assigns[a].at));
                if outer_reads && inner_assign {
                    w.lo = w.lo.min(l.0);
                    w.hi = w.hi.max(l.1);
                }
            }
        }
    }
    webs.sort_by_key(|w| w.lo);
    Some(Var { local: k, assigns, webs })
}

/// May `web` (of another local) be written in `var`: `var` is dead over it.
fn free_over(var: &Var, web: &Web) -> bool {
    var.webs.iter().all(|w| w.hi <= web.lo || web.hi <= w.lo)
}

struct Move {
    from: usize,
    web: usize,
    to: usize,
    gap: usize,
}

fn moves_between(vars: &[Var], locals_: &[Local], v: usize, outward: bool) -> Vec<Move> {
    let mut out = vec![];
    for (o, other) in vars.iter().enumerate() {
        if o == v || locals_[other.local].ty != locals_[vars[v].local].ty {
            continue;
        }
        let (from, to) = if outward { (v, o) } else { (o, v) };
        for (k, web) in vars[from].webs.iter().enumerate() {
            if vars[from].webs.len() < 2 && outward {
                continue;
            }
            if !free_over(&vars[to], web) {
                continue;
            }
            let gap = vars[to].webs.iter().map(|w| if w.hi <= web.lo { web.lo - w.hi } else { w.lo.saturating_sub(web.hi) }).min().unwrap_or(usize::MAX);
            out.push(Move { from, web: k, to, gap });
        }
    }
    out.sort_by_key(|m| (m.gap, m.from, m.web, m.to));
    out
}

/// The call statement a constant start may move above: `(line start of the call, line start of the start)`.
fn hoist_site(clean: &[char], name: &[char], a: &Assign, lo: usize) -> Option<(usize, usize)> {
    if !a.constant {
        return None;
    }
    let start_line = line_start(clean, a.at);
    if clean[start_line..a.at].iter().any(|c| !c.is_whitespace()) {
        return None;
    }
    let mut cursor = start_line;
    for _ in 0..=REACH {
        // the statement that ends right above `cursor`
        let end = skip_back_ws(clean, cursor, lo);
        if end <= lo || clean[end - 1] != ';' {
            return None;
        }
        let begin = line_start(clean, end - 1);
        if begin <= a.block.0 || clean[begin..end].iter().any(|&c| c == '{' || c == '}') {
            return None;
        }
        let stmt: Text = clean[begin..end].to_vec();
        if !mentions(&stmt, name, 0, stmt.len()).is_empty() {
            return None;
        }
        let text = s(&stmt);
        let t = text.trim();
        let callee: String = t.chars().take_while(|&c| ident(c)).collect();
        let rest = t[callee.len()..].trim_start();
        let keyword = ["if", "for", "while", "switch", "return", "sizeof", "do"].contains(&callee.as_str());
        if !callee.is_empty() && !keyword && rest.starts_with('(') && t.ends_with(");") {
            return Some((begin, start_line));
        }
        cursor = begin;
    }
    None
}

fn hoisted(source: &[char], call_line: usize, start_line: usize) -> Vec<(usize, usize, Text)> {
    let end = line_end(source, start_line);
    let moved: Text = source[start_line..end].to_vec();
    let indent: Text = source[call_line..].iter().take_while(|c| **c == ' ' || **c == '\t').copied().collect();
    let body: Text = moved.iter().skip_while(|c| **c == ' ' || **c == '\t').copied().collect();
    let mut line = indent;
    line.extend(body);
    vec![(call_line, call_line, line), (start_line, end, vec![])]
}

fn renamed(vars: &[Var], locals_: &[Local], m: &Move) -> Vec<(usize, usize, Text)> {
    let from = &locals_[vars[m.from].local].name;
    let to = &locals_[vars[m.to].local].name;
    vars[m.from].webs[m.web].members.iter().map(|&p| (p, p + from.len(), to.clone())).collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = part.clean.clone();
    let Some(closing) = clean[..part.end.min(clean.len())].iter().rposition(|&c| c == '}') else { return vec![] };
    let (lo, hi) = (part.opening + 1, closing);
    let body = s(&clean[lo..hi]);
    if body.contains("goto") || body.contains("asm") {
        return vec![];
    }
    let mut blocks_ = blocks(&clean, lo, hi);
    let function = (part.opening, closing);
    blocks_.push(function);
    blocks_.sort();
    let parens = depths(&clean, lo, hi);
    let loops: Vec<(usize, usize)> = blocks_.iter().copied().filter(|&b| b != function && is_loop(&clean, b)).collect();
    // `for (..)` headers: a local named there is a loop counter, never moved
    let mut headers = vec![];
    let mut at = lo;
    while at + 3 < hi {
        if clean[at..at + 3] == cs("for")[..] && (at == 0 || !ident(clean[at - 1])) && !ident(clean[at + 3]) {
            let open = skip_ws(&clean, at + 3, hi);
            if open < hi && clean[open] == '(' {
                let base = parens[open - lo];
                let mut close = open + 1;
                while close < hi && !(clean[close] == ')' && parens[close - lo] == base + 1) {
                    close += 1;
                }
                headers.push((open, close));
            }
        }
        at += 1;
    }
    let locals_ = locals(&clean, lo, hi, &blocks_, function);
    let vars: Vec<Var> = locals_.iter().enumerate().filter_map(|(k, l)| analyse(&clean, l, k, lo, hi, &blocks_, &parens, &loops, &headers)).collect();
    let mut out: Vec<Text> = vec![];
    let push = |edits: Vec<(usize, usize, Text)>, out: &mut Vec<Text>| {
        let child = edit(source, &edits);
        if child.as_slice() != source && !out.contains(&child) {
            out.push(child);
        }
    };
    for (v, var) in vars.iter().enumerate() {
        let vname = &locals_[var.local].name;
        for a in &var.assigns {
            let Some((call_line, start_line)) = hoist_site(&clean, vname, a, lo) else { continue };
            let base = hoisted(source, call_line, start_line);
            // the web the start belongs to stays in its variable
            let own = var.webs.iter().position(|w| w.members.contains(&a.at)).unwrap();
            let outs: Vec<Move> = moves_between(&vars, &locals_, v, true).into_iter().filter(|m| m.web != own).collect();
            let ins: Vec<Move> = moves_between(&vars, &locals_, v, false);
            push(base.clone(), &mut out);
            for m in outs.iter().chain(ins.iter()) {
                let mut e = base.clone();
                e.extend(renamed(&vars, &locals_, m));
                push(e, &mut out);
            }
            for o in &outs {
                for i in &ins {
                    // the web moved in must not overlap the one moved out of the same variable's place
                    let (wo, wi) = (&vars[o.from].webs[o.web], &vars[i.from].webs[i.web]);
                    if o.to == i.from && !(wo.hi <= wi.lo || wi.hi <= wo.lo) {
                        continue;
                    }
                    let mut e = base.clone();
                    e.extend(renamed(&vars, &locals_, o));
                    e.extend(renamed(&vars, &locals_, i));
                    push(e, &mut out);
                }
            }
        }
    }
    out.into_iter().take(LIMIT).map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_crossing_web_moves.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| s(&t)).collect()
    }

    const SRC: &str = "void f(s32 mode) {
    s32 n;
    s32 n2;
    s32 t;
    s32 i;

    if (mode == 2) {
        n2 = 0;
        for (i = 0; i < 8; i++) {
            if (T[i]) {
                L[n2++] = i;
            }
        }
        g(L, n2);
        for (i = 0; i < 32; i++) {
            if (T[i] != -1) {
                t = T[i];
                h(t, i);
            }
        }
    }
    n2 = 0;
    k();
    L[0] = 1;
    n = 1;
    for (i = 0; i < 8; i++) {
        if (T[i]) {
            L[n++] = i;
        } else {
            M[n2++] = i;
        }
    }
    g(L, n);
    g(M, n2);
    for (i = 0; i < 32; i++) {
        if (T[i] != -1) {
            n = T[i];
            h(n, i);
        }
    }
}
";

    const WANT: &str = "void f(s32 mode) {
    s32 n;
    s32 n2;
    s32 t;
    s32 i;

    if (mode == 2) {
        n = 0;
        for (i = 0; i < 8; i++) {
            if (T[i]) {
                L[n++] = i;
            }
        }
        g(L, n);
        for (i = 0; i < 32; i++) {
            if (T[i] != -1) {
                t = T[i];
                h(t, i);
            }
        }
    }
    n2 = 0;
    n = 1;
    k();
    L[0] = 1;
    for (i = 0; i < 8; i++) {
        if (T[i]) {
            L[n++] = i;
        } else {
            M[n2++] = i;
        }
    }
    g(L, n);
    g(M, n2);
    for (i = 0; i < 32; i++) {
        if (T[i] != -1) {
            t = T[i];
            h(t, i);
        }
    }
}
";

    #[test]
    fn offers_the_start_above_the_call_with_both_web_moves() {
        let k = kids(SRC);
        assert!(k.contains(&WANT.to_string()), "{k:#?}");
        // the start above the call alone, and with each move alone
        assert!(k[0].contains("    n2 = 0;\n    n = 1;\n    k();\n    L[0] = 1;\n    for"), "{}", k[0]);
        assert!(k.iter().any(|c| c.contains("            t = T[i];\n            h(t, i);") && c.contains("L[n2++] = i;\n            }\n        }\n        g(L, n2);")), "{k:#?}");
        assert!(k.len() <= LIMIT);
    }

    #[test]
    fn never_moves_a_web_into_a_variable_live_over_it() {
        for c in kids(SRC) {
            // the second count is live from its start to g(M, n2): nothing of n's moves into it there
            assert!(!c.contains("L[n2++] = i;\n        } else"), "{c}");
            // loop counters stay
            assert_eq!(c.matches("for (i = 0;").count(), 4, "{c}");
        }
    }

    #[test]
    fn declines_without_a_call_above_a_constant_start_and_with_goto() {
        let no_call = SRC.replace("    k();\n", "");
        assert!(kids(&no_call).is_empty(), "{:#?}", kids(&no_call));
        let read = SRC.replace("    k();\n    L[0] = 1;\n", "    k();\n    L[0] = n;\n");
        assert!(kids(&read).is_empty(), "{:#?}", kids(&read));
        let jump = SRC.replace("    g(M, n2);\n", "    g(M, n2);\n    goto out;\nout:\n");
        assert!(kids(&jump).is_empty());
    }
}
