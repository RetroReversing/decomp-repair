//! Rust-only repair: a macro body shared by `goto` written out at every site, with a declaration moved to settle the
//! allocation tie that the longer code makes.
//!
//! An earlier search shares one copy of a table update between four call sites: one macro holds the copy behind a
//! label (`#define DEC_AT(t) { i_ = sel; b_ = &t; tail: { ... b_[i_ - 1] ... } }`) and the others set the same
//! temporaries and jump there (`#define DEC_GO(t) { i_ = sel; b_ = &t; goto tail; }`). GCC 2.8's jump pass already
//! cross-jumps identical copies, and in a 5,800-instruction N64 menu handler (SN GCC 2.8.1 `-O2`) the target kept the
//! FIRST copy that way, with the index and table in fresh temporaries: only the copy written out at every site (the
//! setup expressions substituted into the body) gave the target's registers. Written out, the copies add ~48
//! instructions to every flag's live range, which drops two `s32` flags to the same allocation priority; GCC breaks
//! that tie by pseudo number, i.e. declaration order, and the target's order needs the later flag declared first.
//! Each edit alone is worse (600 -> 1630, and the move alone does nothing), together 600 -> 530, so they are one child.
//!
//! Children: the macros written out (every `GO(` call becomes `AT(`, `AT`'s setup and label removed and the
//! temporaries replaced by their expressions), then that plus each used top-level declaration moved to the top of the
//! function. It declines when the temporaries are written in the shared body or read anywhere else in the function.
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "goto_shared_macro_inline",
    families: &["goto_shared_macro_inline"],
    needs: &["source", "name"],
    order: 61,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "goto_shared_macro_inline";
const LIMIT: usize = 32;

type Text = Vec<char>;
/// A goto macro's setup `(variable, expression)` pairs, its label and the squashed setup text.
type GotoBody = (Vec<(Text, Text)>, Text, String);

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn ident_at(t: &[char], i: usize, word: &[char]) -> bool {
    i + word.len() <= t.len()
        && t[i..i + word.len()] == *word
        && (i == 0 || !ident_char(t[i - 1]))
        && t.get(i + word.len()).is_none_or(|c| !ident_char(*c))
}

/// Every whole-identifier position of `word` in `t[from..to]`.
fn positions(t: &[char], word: &[char], from: usize, to: usize) -> Vec<usize> {
    (from..to.min(t.len())).filter(|&i| ident_at(t, i, word)).collect()
}

fn squash(t: &[char]) -> String {
    t.iter().filter(|c| !c.is_whitespace() && **c != '\\').collect()
}

fn skip_ws(t: &[char], mut i: usize) -> usize {
    while i < t.len() && (t[i].is_whitespace() || (t[i] == '\\' && t.get(i + 1) == Some(&'\n'))) {
        i += 1;
    }
    i
}

struct Define {
    name: Text,
    params: String,
    /// Index of the body's opening `{` and one past its closing `}`.
    open: usize,
    close: usize,
}

/// Every `#define NAME(params) { ... }` (continued with `\`) before `limit`.
fn defines(source: &[char], limit: usize) -> Vec<Define> {
    let mut out = vec![];
    let mut i = 0;
    while i < limit {
        let line_start = i == 0 || source[i - 1] == '\n';
        if !line_start {
            i += 1;
            continue;
        }
        let mut k = i;
        while k < limit && (source[k] == ' ' || source[k] == '\t') {
            k += 1;
        }
        let head: Text = cs("#define");
        if k + head.len() < limit && source[k..k + head.len()] == *head {
            k = skip_ws(source, k + head.len());
            let n0 = k;
            while k < limit && ident_char(source[k]) {
                k += 1;
            }
            let name = source[n0..k].to_vec();
            if !name.is_empty() && source.get(k) == Some(&'(') {
                let p0 = k + 1;
                if let Some(p1) = (p0..limit).find(|&j| source[j] == ')') {
                    let open = skip_ws(source, p1 + 1);
                    if source.get(open) == Some(&'{') {
                        let mut depth = 0i64;
                        let mut j = open;
                        let mut close = None;
                        while j < limit {
                            if source[j] == '\n' && (j == 0 || source[j - 1] != '\\') {
                                break;
                            }
                            match source[j] {
                                '{' => depth += 1,
                                '}' => {
                                    depth -= 1;
                                    if depth == 0 {
                                        close = Some(j + 1);
                                        break;
                                    }
                                }
                                _ => {}
                            }
                            j += 1;
                        }
                        if let Some(close) = close {
                            out.push(Define { name, params: squash(&source[p0..p1]), open, close });
                            i = close;
                            continue;
                        }
                    }
                }
            }
        }
        i += 1;
    }
    out
}

/// `{ a = x; b = y; goto L; }` -> (`[(a, x), (b, y)]`, L, the squashed setup text).
fn goto_body(t: &[char]) -> Option<GotoBody> {
    let inner = &t[1..t.len() - 1];
    let mut stmts: Vec<Text> = vec![];
    let (mut depth, mut start) = (0i64, 0usize);
    for (i, c) in inner.iter().enumerate() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ';' if depth == 0 => {
                stmts.push(inner[start..i].to_vec());
                start = i + 1;
            }
            _ => {}
        }
    }
    if !squash(&inner[start..]).is_empty() || stmts.len() < 2 {
        return None;
    }
    let last = stmts.pop()?;
    let last = squash(&last);
    let label: Text = cs(last.strip_prefix("goto")?);
    if label.is_empty() || !label.iter().all(|c| ident_char(*c)) {
        return None;
    }
    let mut sets = vec![];
    let mut setup = String::new();
    for st in &stmts {
        let eq = st.iter().position(|c| *c == '=')?;
        if matches!(st.get(eq + 1), Some('=')) || eq == 0 || matches!(st[eq - 1], '!' | '<' | '>' | '+' | '-' | '*' | '/' | '&' | '|' | '^') {
            return None;
        }
        let var: Text = st[..eq].iter().filter(|c| !c.is_whitespace() && **c != '\\').copied().collect();
        if var.is_empty() || !var.iter().all(|c| ident_char(*c)) || var[0].is_ascii_digit() {
            return None;
        }
        let expr: Text = cs(s(&st[eq + 1..]).replace("\\\n", " ").trim());
        setup.push_str(&squash(st));
        setup.push(';');
        sets.push((var, expr));
    }
    Some((sets, label, setup))
}

/// Whether `var` is written (`var =`, `var++`, `++var`, `var op=`) or has its address taken in `t`.
fn written(t: &[char], var: &[char]) -> bool {
    for i in positions(t, var, 0, t.len()) {
        let a = skip_ws(t, i + var.len());
        let next: String = t[a..(a + 2).min(t.len())].iter().collect();
        if next.starts_with('=') && !next.starts_with("==") {
            return true;
        }
        if next == "++" || next == "--" || (next.len() == 2 && next.ends_with('=') && "+-*/%&|^".contains(&next[..1])) {
            return true;
        }
        let mut b = i;
        while b > 0 && t[b - 1].is_whitespace() {
            b -= 1;
        }
        if b > 0 && t[b - 1] == '&' && !(b > 1 && t[b - 2] == '&') {
            return true;
        }
        if b > 1 && ((t[b - 1] == '+' && t[b - 2] == '+') || (t[b - 1] == '-' && t[b - 2] == '-')) {
            return true;
        }
    }
    false
}

/// Whether `var` appears in `t[from..to]` other than in its declaration (`TYPE *var;`).
fn used(t: &[char], var: &[char], from: usize, to: usize) -> bool {
    positions(t, var, from, to).into_iter().any(|i| {
        let mut b = i;
        while b > 0 && t[b - 1].is_whitespace() {
            b -= 1;
        }
        let declared = b > 0 && (t[b - 1] == '*' || ident_char(t[b - 1])) && t.get(skip_ws(t, i + var.len())) == Some(&';');
        !declared
    })
}

fn inline_child(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (top, bottom) = (part.opening + 1, part.end.saturating_sub(1));
    let defs = defines(source, part.opening);
    let mut out = vec![];
    for go in &defs {
        let Some((sets, label, setup)) = goto_body(&source[go.open..go.close]) else { continue };
        for at in &defs {
            if at.name == go.name || at.params != go.params {
                continue;
            }
            // The label inside AT's body, followed by `:`, preceded by exactly the same setup.
            let Some(lab) = positions(source, &label, at.open, at.close).into_iter().find(|&i| {
                source.get(skip_ws(source, i + label.len())) == Some(&':')
            }) else {
                continue;
            };
            if squash(&source[at.open + 1..lab]) != setup {
                continue;
            }
            let colon = skip_ws(source, skip_ws(source, lab + label.len()) + 1);
            let rest = &source[colon..at.close];
            if sets.iter().any(|(v, _)| written(rest, v) || used(clean, v, top, bottom)) {
                continue;
            }
            let go_calls = positions(clean, &go.name, top, bottom);
            let at_calls = positions(clean, &at.name, top, bottom);
            if go_calls.is_empty() || at_calls.is_empty() {
                continue;
            }
            let mut body: Text = vec![];
            let mut i = 0;
            'walk: while i < rest.len() {
                for (v, e) in &sets {
                    if ident_at(rest, i, v) {
                        body.push('(');
                        body.extend_from_slice(e);
                        body.push(')');
                        i += v.len();
                        continue 'walk;
                    }
                }
                body.push(rest[i]);
                i += 1;
            }
            let mut edits = vec![(at.open + 1, at.close, [vec![' '], body].concat())];
            for c in go_calls {
                edits.push((c, c + go.name.len(), at.name.clone()));
            }
            out.push(edit(source, &edits));
        }
    }
    out
}

/// The child with each used top-level declaration moved to the top of the function.
fn declaration_moves(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (top, bottom) = (part.opening + 1, part.end.saturating_sub(1));
    let first = match (top..bottom).find(|&i| clean[i] == '\n') {
        Some(i) => i + 1,
        None => return vec![],
    };
    let mut out = vec![];
    let mut line = first;
    let mut index = 0;
    while line < bottom && out.len() < LIMIT {
        let eol = (line..bottom).find(|&i| clean[i] == '\n').unwrap_or(bottom);
        let text = s(&clean[line..eol]);
        let t = text.trim();
        let words: Vec<&str> = t.trim_end_matches(';').split_whitespace().collect();
        let is_decl = t.ends_with(';')
            && words.len() >= 2
            && !t.contains('=')
            && !t.contains('(')
            && !t.contains('[')
            && !t.contains(',')
            && !matches!(words[0], "return" | "goto" | "break" | "continue");
        if !is_decl {
            if t.is_empty() {
                line = eol + 1;
                continue;
            }
            break;
        }
        let var: Text = cs(words[words.len() - 1].trim_start_matches('*'));
        if index > 0 && !positions(clean, &var, eol, bottom).is_empty() {
            let moved = source[line..=eol.min(source.len() - 1)].to_vec();
            out.push(edit(source, &[(first, first, moved), (line, eol + 1, vec![])]));
        }
        index += 1;
        line = eol + 1;
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let mut out: Vec<(Text, Text)> = vec![];
    for child in inline_child(source, name) {
        if out.len() >= LIMIT {
            break;
        }
        for moved in declaration_moves(&child, name) {
            if out.len() + 1 >= LIMIT {
                break;
            }
            out.push((cs(FAMILY), moved));
        }
        out.insert(0, (cs(FAMILY), child));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "goto_shared_macro_inline.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "#define DEC_AT(t) { \\\n    i_ = sel; b_ = &t; \\\n    tail: { u8 *p_ = b_ + (i_ - 1); \\\n    *p_ -= 1; } }\n#define DEC_GO(t) { i_ = sel; b_ = &t; goto tail; }\nvoid f(void) {\n    s32 a;\n    u8 *b_;\n    u8 i_;\n    s32 c;\n    if (a) DEC_AT(x)\n    else if (c) DEC_GO(y)\n    g(c);\n}\n";

    #[test]
    fn writes_the_shared_body_out_and_moves_a_declaration_with_it() {
        let res = variants(&cs(SRC), &cs("f"));
        let first = s(&res[0].1);
        assert!(first.contains("#define DEC_AT(t) { { u8 *p_ = (&t) + ((sel) - 1); \\\n    *p_ -= 1; } }"), "{first}");
        assert!(first.contains("else if (c) DEC_AT(y)"), "{first}");
        assert!(!first.contains("tail:"), "{first}");
        // The combined child: written out AND `c` moved to the top, as one candidate.
        assert!(res.iter().any(|(_, t)| s(t).contains("void f(void) {\n    s32 c;\n    s32 a;\n    u8 *b_;\n    u8 i_;\n    if (a) DEC_AT(x)")), "{res:?}");
    }

    #[test]
    fn declines_when_the_temporaries_are_written_or_read_elsewhere() {
        let written = SRC.replace("*p_ -= 1;", "*p_ -= 1; i_++;");
        assert!(variants(&cs(&written), &cs("f")).is_empty());
        let read = SRC.replace("g(c);", "g(i_);");
        assert!(variants(&cs(&read), &cs("f")).is_empty());
        let other = SRC.replace("goto tail;", "goto elsewhere;");
        assert!(variants(&cs(&other), &cs("f")).is_empty());
    }
}
