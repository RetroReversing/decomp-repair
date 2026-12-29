//! hoisted_loads_one_temp: field loads m2c gathered at the top of a function, each in its own local, moved down to their
//! first use and held in one local (`t = p[0]; t_2 = p[3]; a(t); b(t_2);` -> `t = p[0]; a(t); t = p[3]; b(t);`).
//!
//! A target that reuses one temporary loads it several times into the same register, one after another; m2c names each
//! load apart and writes it where the scheduler left it. Neither half helps alone (two KMC 2.7.2 matrix rotations scored
//! 540 as drafted, 655 with the loads only moved, and merging first is impossible while the ranges overlap), so both are
//! one child.
//!
//! What keeps the meaning: a load is `M2C_FIELD(base, T *, K)` into a local assigned once, `base` a parameter or local
//! whose address is never taken and that is not written afterwards. It only moves past single statements that write a
//! plain local, or a field of the same `base` at bytes that do not overlap the ones read. It moves past a call only when
//! the target's assembly loads that width at that offset after the delay slot of the matching `jal`, every time it loads
//! it. The locals share one name only when their ranges, after the move, do not overlap.
use super::arm_block_support::statements;
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::pattern_repairs::{re, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "hoisted_loads_one_temp",
    families: &["hoisted_loads_one_temp"],
    needs: &["source", "name", "asm"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

const FAMILY: &str = "hoisted_loads_one_temp";
const SCALAR: &[(&str, &str, i64)] = &[
    ("f32", "lwc1", 4), ("s32", "lw", 4), ("u32", "lw", 4), ("s16", "lh", 2), ("u16", "lhu", 2), ("s8", "lb", 1), ("u8", "lbu", 1),
];
const KEYWORDS: &str = r"\b(?:if|else|for|while|do|switch|case|default|return|goto|break|continue|asm|__asm__|volatile)\b";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &str) -> String {
    escape(&cs(t)).iter().collect()
}

fn hit(pattern: &str, text: &str) -> bool {
    re(pattern).search(&cs(text), 0).is_some()
}

fn word(name: &str) -> String {
    format!(r"(?<![\w.>]){}\b", esc(name))
}

fn number(t: &str) -> Option<i64> {
    let t = t.trim();
    let (sign, t) = match t.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, t),
    };
    let value = match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(h) => i64::from_str_radix(h, 16).ok()?,
        None => t.parse().ok()?,
    };
    Some(sign * value)
}

fn size_of(kind: &str) -> Option<i64> {
    let kind = kind.trim();
    if kind.ends_with('*') {
        return Some(4);
    }
    SCALAR.iter().find(|s| s.0 == kind).map(|s| s.2).or(match kind {
        "s64" | "u64" | "f64" => Some(8),
        "M2C_UNK" => Some(4),
        _ => None,
    })
}

/// `M2C_FIELD(base, T *, K)` alone: (base, T, K).
fn field(expr: &str) -> Option<(String, String, i64)> {
    let pattern = format!(r"^M2C_FIELD\(\s*({IDENT})\s*,\s*({IDENT}(?:\s*\*)*?)\s*\*\s*,\s*(-?(?:0[xX][0-9a-fA-F]+|\d+))\s*\)$");
    let text = cs(expr.trim());
    let m = re(&pattern).search(&text, 0)?;
    let get = |g: usize| {
        let (s, e) = super::pattern_repairs::span(&m, g);
        st(&text[s..e])
    };
    Some((get(1), get(2), number(&get(3))?))
}

/// The target's instructions, one `(mnemonic, operands)` each.
fn instructions(asm: &[char]) -> Vec<(String, String)> {
    let comment = re(r"/\*.*?\*/");
    st(asm)
        .lines()
        .filter_map(|line| {
            let mut line = cs(line);
            while let Some(m) = comment.search(&line, 0) {
                line.drain(m[0].unwrap()..m[1].unwrap());
            }
            let line = st(&line);
            let line = line.split('#').next().unwrap_or("").trim();
            let (op, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
            if op.is_empty() || op.ends_with(':') || op.starts_with('.') || matches!(op, "glabel" | "endlabel" | "dlabel" | "jlabel" | "alabel" | "nonmatching") {
                return None;
            }
            Some((op.to_string(), rest.trim().to_string()))
        })
        .collect()
}

/// Every target load of `mnemonic` at `offset` from a register other than `$sp` comes after the delay slot of jal `calls`.
fn loads_after(code: &[(String, String)], mnemonic: &str, offset: i64, calls: usize) -> bool {
    let jals: Vec<usize> = code.iter().enumerate().filter(|(_, i)| i.0 == "jal").map(|(n, _)| n).collect();
    if calls == 0 || calls > jals.len() {
        return false;
    }
    let loads: Vec<usize> = code
        .iter()
        .enumerate()
        .filter(|(_, (op, rest))| {
            op == mnemonic
                && rest.rsplit(',').next().is_some_and(|at| {
                    let at = at.trim();
                    at.split_once('(').is_some_and(|(k, reg)| !reg.starts_with("$sp") && number(k) == Some(offset))
                })
        })
        .map(|(n, _)| n)
        .collect();
    !loads.is_empty() && loads.iter().all(|&n| n > jals[calls - 1] + 1)
}

struct Load {
    local: String,
    base: String,
    kind: String,
    offset: i64,
    rhs: String,
    at: usize,
    first: usize,
    last: usize,
}

/// The names a statement calls, in order (`M2C_FIELD` is not a call).
fn calls(text: &str) -> Vec<String> {
    let text = cs(text);
    let call = re(&format!(r"(?<![\w.>])({IDENT})\s*\("));
    super::pattern_repairs::finditer(&call, &text, 0, text.len())
        .iter()
        .map(|m| st(super::pattern_repairs::group(&text, m, 1)))
        .filter(|n| n != "M2C_FIELD" && n != "sizeof")
        .collect()
}

/// The statement is one line of straight code.
fn simple(text: &str) -> bool {
    let t = text.trim();
    t.ends_with(';') && !t.contains('{') && !t.contains('}') && !hit(KEYWORDS, t) && !hit(r"^[A-Za-z_]\w*\s*:(?!:)", t)
}

/// A statement the load of `load` may move past (calls are judged apart).
fn passes(text: &str, load: &Load, locals: &[(String, String)], body: &[char]) -> bool {
    if !simple(text) || hit(r"\+\+|--|(?:[-+*/%&|^]|<<|>>)=(?!=)", text) {
        return false;
    }
    let assigns = re(r"(?<![=<>!])=(?!=)");
    let chars = cs(text);
    let found = super::pattern_repairs::finditer(&assigns, &chars, 0, chars.len());
    let Some(first) = found.first() else {
        // a bare call
        return !calls(text).is_empty();
    };
    if found.len() > 1 {
        return false;
    }
    let target = st(&chars[..first[0].unwrap()]);
    let target = target.trim();
    if target == load.base || target == load.local {
        return false;
    }
    if locals.iter().any(|l| l.0 == target) {
        return !address_taken(body, &cs(target));
    }
    match field(target) {
        Some((base, kind, offset)) if base == load.base => match (size_of(&kind), size_of(&load.kind)) {
            (Some(w), Some(r)) => offset + w <= load.offset || load.offset + r <= offset,
            _ => false,
        },
        _ => false,
    }
}

/// `variants(source, name, asm)`: one child per local type whose loads can share a local, then all of them together.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let Some(spans) = statements(clean, part.opening as isize + 1, part.end as isize - 1) else { return vec![] };
    let body = part.body();
    let texts: Vec<String> = spans.iter().map(|&(a, b)| st(&clean[a..b])).collect();
    let declaration = re(&format!(r"^(?:register\s+)?({IDENT}(?:\s+{IDENT})*?(?:\s*\*)*?)[\s*]+({IDENT})\s*;$"));
    let mut locals: Vec<(String, String)> = vec![];
    let mut declared_at = vec![];
    let mut opening_statements = 0;
    for text in &texts {
        let chars = cs(text);
        let Some(m) = declaration.search(&chars, 0) else { break };
        let (s, e) = super::pattern_repairs::span(&m, 2);
        let local = st(&chars[s..e]);
        let kind = st(&chars[..s]).trim().trim_start_matches("register").trim().to_string();
        if kind.starts_with("return") || kind.starts_with("goto") {
            break;
        }
        locals.push((local, kind));
        declared_at.push(opening_statements);
        opening_statements += 1;
    }
    let header = st(&clean[..part.opening]);
    let head = header.rsplit(|c| c == ';' || c == '}').next().unwrap_or("");
    let code = instructions(asm);

    let line_of = |at: usize| clean[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let alone = |n: usize| {
        let (a, b) = spans[n];
        let start = line_of(a);
        clean[start..a].iter().all(|c| c.is_whitespace()) && clean[b..].iter().take_while(|c| **c != '\n').all(|c| c.is_whitespace())
    };

    let mut loads: Vec<Load> = vec![];
    for (nth, (local, kind)) in locals.iter().enumerate() {
        if !SCALAR.iter().any(|s| s.0 == kind) && !kind.ends_with('*') {
            continue;
        }
        let used: Vec<usize> = (0..texts.len()).filter(|&n| n != declared_at[nth] && hit(&word(local), &texts[n])).collect();
        let Some((&at, rest)) = used.split_first() else { continue };
        let Some(rhs) = texts[at].strip_prefix(&format!("{local} = ")).and_then(|r| r.strip_suffix(';')) else { continue };
        let Some((base, cast, offset)) = field(rhs) else { continue };
        if rest.is_empty()
            || cast.replace(' ', "") != kind.replace(' ', "")
            || base == *local
            || address_taken(body, &cs(local))
            || address_taken(body, &cs(&base))
            || !alone(at)
        {
            continue;
        }
        let parameter = hit(&format!(r"[(,]\s*[^(),]*?[\s*]{}\s*(?=[,)])", esc(&base)), head);
        if !parameter && !locals.iter().any(|l| l.0 == base) {
            continue;
        }
        // Each use reads it, and the base is not written from the load on.
        if rest.iter().any(|&n| !simple(&texts[n]) || hit(&format!(r"{}\s*(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)?=(?!=))", word(local)), &texts[n])) {
            continue;
        }
        let written = format!(r"(?<![\w.>]){b}\s*(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)?=(?!=))|(?:\+\+|--)\s*{b}\b", b = esc(&base));
        if texts[at..].iter().any(|t| hit(&written, t)) {
            continue;
        }
        let (first, last) = (rest[0], rest[rest.len() - 1]);
        loads.push(Load { local: local.clone(), base, kind: kind.clone(), offset, rhs: rhs.to_string(), at, first, last });
    }

    // Which of them can move to their first use.
    let jals = code.iter().filter(|i| i.0 == "jal").count();
    let all_calls: Vec<String> = texts.iter().flat_map(|t| calls(t)).collect();
    let targets: Vec<&str> = code.iter().filter(|i| i.0 == "jal").map(|i| i.1.as_str()).collect();
    let calls_agree = jals == all_calls.len() && targets.iter().zip(&all_calls).all(|(a, b)| a == b) && !code.iter().any(|i| i.0 == "jalr");
    loads.retain(|load| {
        if !(load.at + 1..load.first).all(|n| passes(&texts[n], load, &locals, body)) || !alone(load.first) {
            return false;
        }
        if (load.at + 1..load.first).all(|n| calls(&texts[n]).is_empty()) {
            return true;
        }
        let before = &texts[opening_statements..load.first];
        let crossed = before.iter().flat_map(|t| calls(t)).count();
        calls_agree
            && before.iter().all(|t| simple(t))
            && SCALAR.iter().find(|s| s.0 == load.kind).map(|s| s.1).or(load.kind.ends_with('*').then_some("lw")).is_some_and(|m| loads_after(&code, m, load.offset, crossed))
    });

    // Locals of one type whose ranges no longer overlap share the first one's name.
    let mut kinds: Vec<&str> = loads.iter().map(|l| l.kind.as_str()).collect();
    kinds.sort();
    kinds.dedup();
    let mut groups: Vec<Vec<&Load>> = vec![];
    for kind in kinds {
        let mut same: Vec<&Load> = loads.iter().filter(|l| l.kind == kind).collect();
        same.sort_by_key(|l| (l.first, l.at));
        let mut chosen: Vec<&Load> = vec![];
        for load in same {
            if chosen.last().is_none_or(|p| p.last < load.first) {
                chosen.push(load);
            }
        }
        // Worth a child only when a load really moves.
        if chosen.len() > 1 && chosen.iter().any(|l| l.at + 1 < l.first) {
            groups.push(chosen);
        }
    }
    let child = |groups: &[Vec<&Load>]| -> Text {
        let mut edits: Vec<Edit> = vec![];
        let mut inserts: Vec<(usize, String)> = vec![];
        let mut renames: Vec<(String, String)> = vec![];
        let remove = |n: usize, edits: &mut Vec<Edit>| {
            let (a, b) = spans[n];
            let end = clean[b..].iter().position(|&c| c == '\n').map_or(clean.len(), |p| b + p + 1);
            edits.push((line_of(a), end, vec![]));
        };
        for group in groups {
            let keep = locals.iter().map(|l| l.0.as_str()).find(|n| group.iter().any(|g| g.local == *n)).unwrap();
            for load in group {
                if load.local != keep {
                    remove(declared_at[locals.iter().position(|l| l.0 == load.local).unwrap()], &mut edits);
                    renames.push((load.local.clone(), keep.to_string()));
                }
                remove(load.at, &mut edits);
                let at = line_of(spans[load.first].0);
                let indent = st(&source[at..spans[load.first].0]);
                inserts.push((at, format!("{indent}{keep} = {};\n", load.rhs)));
            }
        }
        for (old, new) in &renames {
            let used = re(&word(old));
            for (n, &(a, b)) in spans.iter().enumerate() {
                if n < opening_statements || loads.iter().any(|l| l.local == *old && l.at == n) {
                    continue;
                }
                for m in super::pattern_repairs::finditer(&used, clean, a, b) {
                    edits.push((m[0].unwrap(), m[1].unwrap(), cs(new)));
                }
            }
        }
        for (at, text) in inserts {
            edits.push((at, at, cs(&text)));
        }
        edit(source, &edits)
    };
    let mut out: Vec<(Text, Text)> = vec![];
    if groups.len() > 1 {
        out.push((cs(FAMILY), child(&groups)));
    }
    for group in &groups {
        out.push((cs(FAMILY), child(std::slice::from_ref(group))));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "hoisted_loads_one_temp.variants" => {
            let asm = if a.len() > 2 { text(a[2]) } else { vec![] };
            Some(list(&variants(&text(a[0]), &text(a[1]), &asm), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(void *p, s32 n) {\n    f32 a;\n    f32 b;\n    f32 b_2;\n    f32 k;\n\n    k = turn(n);\n    b_2 = M2C_FIELD(p, f32 *, 0x8);\n    a = turn(n);\n    b = M2C_FIELD(p, f32 *, 0);\n    M2C_FIELD(p, f32 *, 0) = k * b;\n    M2C_FIELD(p, f32 *, 4) = a * b;\n    M2C_FIELD(p, f32 *, 8) = k * b_2;\n    M2C_FIELD(p, f32 *, 0xC) = a * b_2;\n}\n";
    const ASM: &str = "jal turn\nnop\njal turn\nnop\nlwc1 $f20, 0x0($s1)\nlwc1 $f20, 0x8($s1)\njr $ra\nnop\n";

    fn kids(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(asm)).into_iter().map(|(_, t)| st(&t)).collect()
    }

    #[test]
    fn loads_move_to_their_uses_and_share_a_local() {
        let k = kids(SRC, ASM);
        assert_eq!(k.len(), 1, "{k:?}");
        assert_eq!(k[0], "void f(void *p, s32 n) {\n    f32 a;\n    f32 b;\n    f32 k;\n\n    k = turn(n);\n    a = turn(n);\n    b = M2C_FIELD(p, f32 *, 0);\n    M2C_FIELD(p, f32 *, 0) = k * b;\n    M2C_FIELD(p, f32 *, 4) = a * b;\n    b = M2C_FIELD(p, f32 *, 0x8);\n    M2C_FIELD(p, f32 *, 8) = k * b;\n    M2C_FIELD(p, f32 *, 0xC) = a * b;\n}\n");
    }

    #[test]
    fn without_the_evidence() {
        // the target reads 0x8 before the second call, or there is no listing
        let early = "jal turn\nnop\nlwc1 $f20, 0x8($s1)\njal turn\nnop\nlwc1 $f20, 0x0($s1)\n";
        assert!(kids(SRC, early).is_empty());
        assert!(kids(SRC, "").is_empty());
        // a store over the bytes read, one through another pointer, a written base, an address taken
        assert!(kids(&SRC.replace("*, 4) = a * b;", "*, 0xA) = a * b;").replace("f32 *, 0xA", "s16 *, 0xA"), ASM).is_empty());
        assert!(kids(&SRC.replace("M2C_FIELD(p, f32 *, 4) = a * b;", "M2C_FIELD(q, f32 *, 4) = a * b;"), ASM).is_empty());
        assert!(kids(&SRC.replace("M2C_FIELD(p, f32 *, 4) = a * b;", "p = 0;"), ASM).is_empty());
        assert!(kids(&SRC.replace("turn(n);\n    b = ", "turn(&p);\n    b = "), ASM).is_empty());
    }
}
