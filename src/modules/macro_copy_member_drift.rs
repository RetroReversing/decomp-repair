//! Rust-only repair: one expansion of a macro the function repeats reads a sibling member of a record its other
//! expansions do not (the original's copy-and-paste slip, kept by its compiler).
//!
//! Observed on SN64 GCC 2.7.2 (`-G0 -mips3 -O2 -mgas -meb -mhard-float`), a 4518-instruction primitive-list renderer of
//! an N64 game. Its environment-map path repeats one block per vertex (seven copies across the triangle and quad
//! cases), each ending `vec[0] -= obj->px; vec[1] -= obj->py;` before a call. The target's third triangle copy loads
//! `0x50(obj)` (the record's `pz`) where every other copy loads `0x4C` (`py`): the game subtracts the wrong member
//! there. Written as one macro, every expansion reads `py`, and no spelling search reaches it: an operand row the judge
//! charges in full, and a load the allocator sees in every copy.
//!
//! Evidence, read from the target: a member `F` that the source reads more often than the target loads its offset off
//! a non-stack register, and a sibling member `G` of the same record and width that the target loads *more* often
//! than the source reads it (common-subexpression elimination only ever removes loads, so a surplus is a real
//! difference). For a function-like macro of the file whose body reads `V->F` through a pointer `V` of that record,
//! each expansion in the function gets one child: the macro takes the member as a new last parameter (the body reads
//! `V->param` where it read `V->F`), every other expansion passes `F`, and this one passes `G`. Expansions inside other
//! macros' bodies pass `F` too; only expansions written in the function body are varied. At most `LIMIT` children.
//!
//! The sibling `copied_loop_step_drop` family covers the other slip of this kind seen in the same file (a loop copy
//! that never steps its index pointer).
use super::csource::blank;
use super::field_offsets::Layouts;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::re;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "macro_copy_member_drift",
    families: &["macro_copy_member_drift"],
    needs: &["source", "name", "header", "asm"],
    order: 64,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "macro_copy_member_drift";
const LIMIT: usize = 16;

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Positions of `w` as a whole word in `t[lo..hi]`.
fn words(t: &[char], w: &[char], lo: usize, hi: usize) -> Vec<usize> {
    let mut out = vec![];
    if w.is_empty() || hi > t.len() {
        return out;
    }
    let mut i = lo;
    while i + w.len() <= hi {
        if t[i..i + w.len()] == *w
            && (i == 0 || !is_word(t[i - 1]))
            && (i + w.len() >= t.len() || !is_word(t[i + w.len()]))
        {
            out.push(i);
            i += w.len();
        } else {
            i += 1;
        }
    }
    out
}

fn skip_space(t: &[char], mut i: usize, hi: usize) -> usize {
    while i < hi && (t[i] == ' ' || t[i] == '\t' || t[i] == '\\' || t[i] == '\n' || t[i] == '\r') {
        i += 1;
    }
    i
}

/// The index of the `)` matching the `(` at `open`, within `hi`.
fn close_paren(t: &[char], open: usize, hi: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (i, &c) in t.iter().enumerate().take(hi).skip(open) {
        if c == '(' {
            depth += 1;
        } else if c == ')' {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// Reads of `v->m` in `t[lo..hi]` (not the left side of an assignment): the member name's positions.
fn member_reads(t: &[char], v: &[char], m: &[char], lo: usize, hi: usize) -> Vec<usize> {
    let mut out = vec![];
    for at in words(t, v, lo, hi) {
        if at > 0 && (t[at - 1] == '.' || t[at - 1] == '>') {
            continue;
        }
        let mut i = skip_space(t, at + v.len(), hi);
        if !(i + 1 < hi && t[i] == '-' && t[i + 1] == '>') {
            continue;
        }
        i = skip_space(t, i + 2, hi);
        if i + m.len() > hi || t[i..i + m.len()] != *m || (i + m.len() < t.len() && is_word(t[i + m.len()])) {
            continue;
        }
        let after = skip_space(t, i + m.len(), hi);
        let assigned = after < hi
            && (t[after] == '=' && t.get(after + 1) != Some(&'=')
                || (after + 1 < hi && "+-*/|&^".contains(t[after]) && t[after + 1] == '=')
                || (after + 1 < hi && (t[after] == '+' || t[after] == '-') && t[after + 1] == t[after]));
        if !assigned {
            out.push(i);
        }
    }
    out
}

struct Macro {
    name: Text,
    params: Vec<Text>,
    /// Index of the `)` closing the parameter list.
    close: usize,
    /// The body's span (after the parameter list, to the end of the last continuation line).
    body: (usize, usize),
}

/// Every function-like `#define` of the source with its continuation lines.
fn macros(clean: &[char]) -> Vec<Macro> {
    let mut out = vec![];
    let mut start = 0usize;
    let mut i = 0usize;
    let n = clean.len();
    while start < n {
        // one logical line: up to a newline not preceded by a backslash
        let mut end = start;
        while end < n && clean[end] != '\n' {
            end += 1;
        }
        let mut logical_end = end;
        while logical_end < n && logical_end > start && {
            let mut k = logical_end;
            while k > start && (clean[k - 1] == ' ' || clean[k - 1] == '\t' || clean[k - 1] == '\r') {
                k -= 1;
            }
            k > start && clean[k - 1] == '\\'
        } {
            let mut e = logical_end + 1;
            while e < n && clean[e] != '\n' {
                e += 1;
            }
            logical_end = e;
        }
        let mut j = skip_space(clean, start, logical_end);
        if j < logical_end && clean[j] == '#' {
            j = skip_space(clean, j + 1, logical_end);
            if logical_end - j >= 6 && st(&clean[j..j + 6]) == "define" {
                j = skip_space(clean, j + 6, logical_end);
                let name_start = j;
                while j < logical_end && is_word(clean[j]) {
                    j += 1;
                }
                if j > name_start && j < logical_end && clean[j] == '(' {
                    if let Some(close) = close_paren(clean, j, logical_end) {
                        let params: Vec<Text> = clean[j + 1..close]
                            .split(|&c| c == ',')
                            .map(|p| p.iter().filter(|c| !c.is_whitespace()).copied().collect::<Text>())
                            .filter(|p| !p.is_empty())
                            .collect();
                        if params.iter().all(|p| p.iter().all(|&c| is_word(c))) {
                            out.push(Macro { name: clean[name_start..j].to_vec(), params, close, body: (close + 1, logical_end) });
                        }
                    }
                }
            }
        }
        i += 1;
        start = logical_end + 1;
        if i > 100_000 {
            break;
        }
    }
    out
}

/// Expansions of `m` in `t[lo..hi]`: the `(` and its matching `)`.
fn calls(t: &[char], m: &Macro, lo: usize, hi: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    for at in words(t, &m.name, lo, hi) {
        let open = skip_space(t, at + m.name.len(), hi);
        if open < hi && t[open] == '(' {
            if let Some(close) = close_paren(t, open, hi) {
                out.push((open, close));
            }
        }
    }
    out
}

/// How many times `v->m` is read once every macro in `t[lo..hi]` is expanded.
fn expanded_reads(t: &[char], ms: &[Macro], v: &[char], m: &[char], lo: usize, hi: usize, depth: usize) -> usize {
    let mut n = member_reads(t, v, m, lo, hi).len();
    if depth == 0 {
        return n;
    }
    for mac in ms {
        let k = calls(t, mac, lo, hi).len();
        if k > 0 {
            n += k * expanded_reads(t, ms, v, m, mac.body.0, mac.body.1, depth - 1);
        }
    }
    n
}

/// Loads off a register other than the stack, frame and global pointers, counted by offset.
fn target_loads(asm: &[char]) -> Vec<(i128, usize)> {
    let load = re(r"^(?:lbu|lb|lhu|lh|lw|lwc1)\s+\$\w+,\s*(-?(?:0x[0-9A-Fa-f]+|\d+))\(\$(\w+)\)\s*$");
    let mut out: Vec<(i128, usize)> = vec![];
    for line in asm.split(|&c| c == '\n') {
        let s = st(line);
        let s = match s.rfind("*/") {
            Some(i) => s[i + 2..].to_string(),
            None => s,
        };
        let s = s.trim();
        let t: Text = s.chars().collect();
        let Some(m) = load.match_at(&t, 0) else { continue };
        let (Some(a), Some(b)) = (m[2], m[3]) else { continue };
        let (Some(ra), Some(rb)) = (m[4], m[5]) else { continue };
        let reg = st(&t[ra..rb]);
        if ["sp", "gp", "fp", "29", "28", "30"].contains(&reg.as_str()) {
            continue;
        }
        let txt = st(&t[a..b]);
        let (neg, body) = match txt.strip_prefix('-') {
            Some(r) => (true, r.to_string()),
            None => (false, txt.clone()),
        };
        let v = if let Some(h) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
            i128::from_str_radix(h, 16).ok()
        } else {
            body.parse::<i128>().ok()
        };
        let Some(mut v) = v else { continue };
        if neg {
            v = -v;
        }
        match out.iter_mut().find(|(o, _)| *o == v) {
            Some(e) => e.1 += 1,
            None => out.push((v, 1)),
        }
    }
    out
}

fn fresh(clean: &[char], base: &[char]) -> Text {
    let mut k = 0;
    loop {
        let mut name = cs("m_");
        name.extend_from_slice(base);
        if k > 0 {
            name.extend(format!("{k}").chars());
        }
        if words(clean, &name, 0, clean.len()).is_empty() {
            return name;
        }
        k += 1;
    }
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    if asm.is_empty() {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let clean = blank(source);
    if clean.len() != source.len() {
        return vec![];
    }
    let ms = macros(&clean);
    if ms.is_empty() {
        return vec![];
    }
    let theirs = target_loads(asm);
    let count = |off: i128| theirs.iter().find(|(o, _)| *o == off).map_or(0, |e| e.1);
    let mut layouts = Layouts::new(source, header);
    let Some(records) = layouts.pointer_records(source) else { return vec![] };
    let (lo, hi) = (part.opening, part.end);
    let mut out: Vec<(Text, Text)> = vec![];
    for (var, members) in &records {
        let plain: Vec<_> = members.iter().filter(|m| !m.has_dims && (m.size == 1 || m.size == 2 || m.size == 4)).collect();
        // members read through `var` in the function, expected against the target's loads of their offsets
        let mut short: Vec<(usize, usize)> = vec![]; // (member index, deficit)
        let mut over: Vec<usize> = vec![];
        for (k, m) in plain.iter().enumerate() {
            let mine = expanded_reads(&clean, &ms, var, &m.name, lo, hi, 8);
            if mine == 0 && count(m.offset) == 0 {
                continue;
            }
            let theirs_n = count(m.offset);
            if mine > theirs_n && mine > 0 {
                short.push((k, mine - theirs_n));
            }
            if theirs_n > mine && mine > 0 {
                over.push(k);
            }
        }
        for &(f, _) in &short {
            for &g in &over {
                let (fm, gm) = (plain[f], plain[g]);
                if fm.size != gm.size {
                    continue;
                }
                for mac in &ms {
                    let reads = member_reads(&clean, var, &fm.name, mac.body.0, mac.body.1);
                    if reads.is_empty() || member_reads(&clean, var, &gm.name, mac.body.0, mac.body.1).is_empty() {
                        continue;
                    }
                    let mine = calls(&clean, mac, lo, hi);
                    if mine.len() < 2 {
                        continue;
                    }
                    let param = fresh(&clean, &fm.name);
                    // the shared edits: the new parameter, the body's reads, every expansion outside the function body
                    let mut shared: Vec<(usize, usize, Text)> = vec![];
                    let mut head = vec![];
                    if !mac.params.is_empty() {
                        head.extend(cs(", "));
                    }
                    head.extend_from_slice(&param);
                    shared.push((mac.close, mac.close, head));
                    for &r in &reads {
                        shared.push((r, r + fm.name.len(), param.clone()));
                    }
                    let arg = |m: &[char], open: usize, close: usize| -> (usize, usize, Text) {
                        let empty = clean[open + 1..close].iter().all(|c| c.is_whitespace());
                        let mut t = vec![];
                        if !empty {
                            t.extend(cs(", "));
                        }
                        t.extend_from_slice(m);
                        (close, close, t)
                    };
                    for (open, close) in calls(&clean, mac, 0, clean.len()) {
                        // the `#define` line's own parameter list is not an expansion
                        if close == mac.close || (open > lo && close < hi) {
                            continue;
                        }
                        if open > mac.body.0 && close < mac.body.1 {
                            continue;
                        }
                        shared.push(arg(&fm.name, open, close));
                    }
                    for pick in 0..mine.len() {
                        let mut edits = shared.clone();
                        for (k, &(o, c)) in mine.iter().enumerate() {
                            edits.push(arg(if k == pick { &gm.name } else { &fm.name }, o, c));
                        }
                        out.push((cs(FAMILY), edit(source, &edits)));
                        if out.len() >= LIMIT {
                            return out;
                        }
                    }
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "macro_copy_member_drift.variants" => {
            let h = a.get(2).map_or(vec![], |x| text(x));
            let asm = a.get(3).map_or(vec![], |x| text(x));
            let v = variants(&text(a[0]), &text(a[1]), &h, &asm);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "typedef struct { char pad[0x48]; int px, py, pz; } Model;\n\
#define ENV(I) \\\n    vec[0] = obj->pz + (I); \\\n    vec[0] -= obj->px; \\\n    vec[1] -= obj->py; \\\n    use(vec);\n\
void f(Model *obj, int *vec) {\n    ENV(0)\n    ENV(1)\n    ENV(2)\n}\n";

    fn asm(offsets: &[&str]) -> String {
        offsets.iter().map(|o| format!("    lw $v1, {o}($t7)\n")).collect()
    }

    fn children(src: &str, a: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(""), &cs(a)).into_iter().map(|(_, c)| st(&c)).collect()
    }

    #[test]
    fn swaps_the_member_one_expansion_reads_in_the_target() {
        // the third copy reads pz where the others read py
        let a = asm(&["0x50", "0x48", "0x4C", "0x50", "0x48", "0x4C", "0x50", "0x48", "0x50"]);
        let out = children(SRC, &a);
        assert_eq!(out.len(), 3, "{out:?}");
        let want = "#define ENV(I, m_py) \\\n    vec[0] = obj->pz + (I); \\\n    vec[0] -= obj->px; \\\n    vec[1] -= obj->m_py; \\\n    use(vec);\nvoid f(Model *obj, int *vec) {\n    ENV(0, py)\n    ENV(1, py)\n    ENV(2, pz)\n}\n";
        assert!(out.iter().any(|c| c.ends_with(want)), "{out:#?}");
        assert!(out.iter().any(|c| c.contains("ENV(0, pz)\n    ENV(1, py)\n    ENV(2, py)")));
    }

    #[test]
    fn passes_the_member_through_expansions_in_other_macros() {
        let src = "typedef struct { char pad[0x48]; int px, py, pz; } Model;\n\
#define ENV(I) vec[0] -= obj->px; vec[1] -= obj->py; vec[2] = obj->pz;\n\
#define TWO(I) ENV(I) ENV(I)\n\
void f(Model *obj, int *vec) {\n    ENV(0)\n    ENV(1)\n    TWO(2)\n}\n";
        let a = asm(&["0x48", "0x4C", "0x50", "0x48", "0x50", "0x50", "0x48", "0x4C", "0x50", "0x48", "0x4C", "0x50"]);
        let out = children(src, &a);
        assert_eq!(out.len(), 2, "{out:?}");
        assert!(out[0].contains("#define TWO(I) ENV(I, py) ENV(I, py)"), "{}", out[0]);
        assert!(out[0].contains("ENV(0, pz)\n    ENV(1, py)"), "{}", out[0]);
    }

    #[test]
    fn needs_a_surplus_in_the_target() {
        // the target loads py fewer times (merged loads), but nothing more often: no evidence of a slip
        let a = asm(&["0x50", "0x48", "0x4C", "0x50", "0x48", "0x50", "0x48"]);
        assert!(children(SRC, &a).is_empty());
        // the same counts as the source
        let a = asm(&["0x50", "0x48", "0x4C", "0x50", "0x48", "0x4C", "0x50", "0x48", "0x4C"]);
        assert!(children(SRC, &a).is_empty());
        assert!(children(SRC, "").is_empty());
    }

    #[test]
    fn reads_splat_lines_and_skips_the_stack() {
        let a = "    /* 446C8 800496C8 8DE30050 */  lw         $v1, 0x50($t7)\n    lw $v1, 0x4C($sp)\n";
        assert_eq!(target_loads(&cs(a)), vec![(0x50, 1)]);
    }
}
