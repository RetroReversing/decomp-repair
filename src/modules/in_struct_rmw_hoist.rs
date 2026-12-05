//! Rust-only repair: one read-modify-write of a raw-offset field written through a struct, moved above the scalar
//! global stores before it, with the `temp + K` of a pointer temporary folded into its definition.
//!
//! Why: GCC 2.7.2's schedulers (sched.c `true_dependence`/`anti_dependence`) treat a `MEM_IN_STRUCT_P` access through a
//! varying address as unable to alias a scalar at a fixed address (a global). m2c writes every field as
//! `M2C_FIELD(p, T *, K)`, a plain pointer dereference, which conflicts with every global store, so the field's load
//! stays below them; written as a struct member it is free to move, and the different live ranges give the target's
//! register choice. Only that one access may become a struct member: making every field one (`field_struct_view`)
//! also lets the other stores sink below the globals, which the target did not do.
//!
//! Case: a 23-instruction KMC GCC 2.7.2 -O2 N64 menu push (`p->sel = idx; p->item = base + idx * 0x18 + 0x18;
//! p->prev = cur; idx = 0; cur = p; p->flags &= ~0x17`) went 185 -> 0 only with all three edits at once: the
//! `+ 0x18` folded into the temporary's index (120 alone), the flags `&=` as a struct member (290 alone) and that
//! statement moved above the global stores (200 alone; 225 without the move). Each child here is the combination.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "in_struct_rmw_hoist",
    families: &["in_struct_rmw_hoist", "temp_offset_fold"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const HOIST: &str = "in_struct_rmw_hoist";
const FOLD: &str = "temp_offset_fold";
const NUM: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)";
const ID: &str = r"[A-Za-z_]\w*";
/// How many statements up a read-modify-write may move.
const MAX_HOIST: usize = 6;

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// The lines of the function body as `(start, end)` char spans of `clean` (end excludes the newline).
fn body_lines(clean: &[char], opening: usize, end: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let mut s = opening + 1;
    for i in opening + 1..end.min(clean.len()) {
        if clean[i] == '\n' {
            out.push((s, i));
            s = i + 1;
        }
    }
    out
}

/// A field access `M2C_FIELD(p, T *, K)` or `*(T *)((u8 *)p + K)`: `(pointer, type, offset)`.
fn access(text: &str) -> Option<(String, String, String)> {
    let t = text.trim();
    let field = re(&format!(r"^M2C_FIELD\(\s*({ID})\s*,\s*({ID}(?:\s+{ID})?)\s*\*\s*,\s*({NUM})\s*\)$"));
    let raw = re(&format!(
        r"^\*\s*\(\s*({ID}(?:\s+{ID})?)\s*\*\s*\)\s*\(\s*\(\s*(?:u8|s8|char|unsigned\s+char)\s*\*\s*\)\s*({ID})\s*\+\s*({NUM})\s*\)$"
    ));
    let c: Text = t.chars().collect();
    if let Some(m) = field.match_at(&c, 0) {
        if m[1] == Some(c.len()) {
            return Some((st(group(&c, &m, 1)), st(group(&c, &m, 2)), st(group(&c, &m, 3))));
        }
    }
    if let Some(m) = raw.match_at(&c, 0) {
        if m[1] == Some(c.len()) {
            return Some((st(group(&c, &m, 2)), st(group(&c, &m, 1)), st(group(&c, &m, 3))));
        }
    }
    None
}

fn balanced(t: &str) -> bool {
    let mut d = 0i32;
    for ch in t.chars() {
        match ch {
            '(' => d += 1,
            ')' => {
                d -= 1;
                if d < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    d == 0
}

/// Split `lhs = rhs` at the top-level assignment operator: `(lhs, op, rhs)` with `op` one of `=`, `&=`, `|=`, `^=`,
/// `+=`, `-=`.
fn split_assign(stmt: &str) -> Option<(String, String, String)> {
    let c: Vec<char> = stmt.chars().collect();
    let mut d = 0i32;
    for i in 0..c.len() {
        match c[i] {
            '(' => d += 1,
            ')' => d -= 1,
            '=' if d == 0 => {
                let prev = if i > 0 { c[i - 1] } else { ' ' };
                let next = c.get(i + 1).copied().unwrap_or(' ');
                if next == '=' || matches!(prev, '=' | '!' | '<' | '>') {
                    return None;
                }
                let (lhs_end, op) = if matches!(prev, '&' | '|' | '^' | '+' | '-') {
                    (i - 1, format!("{prev}="))
                } else {
                    (i, "=".to_string())
                };
                let lhs: String = c[..lhs_end].iter().collect();
                let rhs: String = c[i + 1..].iter().collect();
                return Some((lhs.trim().to_string(), op, rhs.trim().to_string()));
            }
            _ => {}
        }
    }
    None
}

/// Strip one pair of parentheses enclosing the whole of `t`.
fn unparen(t: &str) -> &str {
    let t = t.trim();
    if t.starts_with('(') && t.ends_with(')') && balanced(&t[1..t.len() - 1]) {
        t[1..t.len() - 1].trim()
    } else {
        t
    }
}

/// A read-modify-write statement of one field: `(pointer, type, offset, op, operand)` with `op` the binary operator.
fn rmw(line: &str) -> Option<(String, String, String, char, String)> {
    let t = line.trim();
    let t = t.strip_suffix(';')?.trim();
    let (lhs, op, rhs) = split_assign(t)?;
    let (p, ty, k) = access(&lhs)?;
    if op != "=" {
        let o = op.chars().next().unwrap();
        return balanced(&rhs).then(|| (p, ty, k, o, rhs.clone()));
    }
    // `A = (T) (A op E)` or `A = A op E`.
    let mut r = rhs.trim().to_string();
    let cast = format!("({ty})");
    if let Some(rest) = r.replace(' ', "").strip_prefix(&cast.replace(' ', "")) {
        // Drop the cast from the spaced text too: find the closing parenthesis of the cast.
        let close = r.find(')')?;
        let _ = rest;
        r = r[close + 1..].trim().to_string();
    }
    let r = unparen(&r).to_string();
    // The left operand must be the same access, followed by one binary operator.
    let chars: Vec<char> = r.chars().collect();
    let mut d = 0i32;
    for i in 0..chars.len() {
        match chars[i] {
            '(' => d += 1,
            ')' => d -= 1,
            c @ ('&' | '|' | '^' | '+' | '-') if d == 0 && i > 0 => {
                let next = chars.get(i + 1).copied().unwrap_or(' ');
                if next == c || next == '=' {
                    return None;
                }
                let left: String = chars[..i].iter().collect();
                let right: String = chars[i + 1..].iter().collect();
                let a = access(&left)?;
                if a != (p.clone(), ty.clone(), k.clone()) || !balanced(&right) {
                    return None;
                }
                return Some((p, ty, k, c, right.trim().to_string()));
            }
            _ => {}
        }
    }
    None
}

const DECL_WORDS: &[&str] = &[
    "s8", "u8", "s16", "u16", "s32", "u32", "s64", "u64", "f32", "f64", "void", "int", "char", "short", "long",
    "unsigned", "signed", "struct", "union", "enum", "const", "static", "register", "volatile", "float", "double",
    "M2C_UNK", "M2C_UNK8", "M2C_UNK16", "M2C_UNK32",
];

/// A plain expression statement a field update may move above: one line ending in `;`, no block, no control flow,
/// no declaration, no call, not touching the same field and not reassigning the pointer.
fn passable(line: &str, p: &str, k: &str) -> bool {
    let t = line.trim();
    if !t.ends_with(';') || t.contains('{') || t.contains('}') || t.contains(':') {
        return false;
    }
    let first: String = t.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
    if DECL_WORDS.contains(&first.as_str())
        || matches!(first.as_str(), "return" | "if" | "else" | "while" | "for" | "do" | "switch" | "goto" | "break" | "continue")
    {
        return false;
    }
    // `Type *name;` or `Type name;`: a declaration.
    if re(&format!(r"^{ID}\s*\**\s+\**\s*{ID}\s*(?:=|;|\[)")).match_at(&t.chars().collect::<Text>(), 0).is_some() {
        return false;
    }
    // Calls may read the field; casts and M2C_FIELD are not calls.
    let c: Text = t.chars().collect();
    let call = re(&format!(r"\b({ID})\s*\("));
    let mut at = 0;
    while let Some(m) = call.search_from(&c, at, false) {
        let name = st(group(&c, &m, 1));
        if name != "M2C_FIELD" && name != "sizeof" && !DECL_WORDS.contains(&name.as_str()) {
            return false;
        }
        at = m[1].unwrap();
    }
    if let Some((lhs, _, _)) = split_assign(t.strip_suffix(';').unwrap_or(t)) {
        if lhs.trim() == p {
            return false;
        }
        if let Some((q, _, kk)) = access(&lhs) {
            if q == p && kk == k {
                return false;
            }
        }
    }
    // The same field read anywhere in the line.
    let same = |a: Option<(String, String, String)>| matches!(a, Some((q, _, kk)) if q == p && kk == k);
    let field = re(&format!(r"M2C_FIELD\([^;]*?\)"));
    let mut at = 0;
    while let Some(m) = field.search_from(&c, at, false) {
        if same(access(&st(&c[m[0].unwrap()..m[1].unwrap()]))) {
            return false;
        }
        at = m[1].unwrap();
    }
    true
}

fn struct_view(p: &str, ty: &str, k: &str, op: char, e: &str) -> String {
    let off = if let Some(h) = k.strip_prefix("0x").or_else(|| k.strip_prefix("0X")) {
        u64::from_str_radix(h, 16).unwrap_or(0)
    } else {
        k.parse::<u64>().unwrap_or(0)
    };
    let shape = if off == 0 { format!("struct {{ {ty} v; }}") } else { format!("struct {{ char pad[{k}]; {ty} v; }}") };
    format!("(({shape} *){p})->v {op}= {e};")
}

/// `V = B + (OFF);` whose only later use is `(V + C)`: the constant moved into the definition, `V = B + (OFF + C);`,
/// the use left as `V`. `add_base_after_offset_const` drops the temporary instead, which changes when the base loads.
fn fold_edits(clean: &[char], opening: usize, end: usize) -> Vec<Vec<(usize, usize, Text)>> {
    let def = re(&format!(r"({ID})\s*=\s*({ID})\s*\+\s*(\([^;\n]+\)|[^;\n()]+)\s*;"));
    let mut out = vec![];
    let mut at = opening;
    while let Some(dm) = def.search_from(&clean[..end], at, false) {
        at = dm[1].unwrap();
        let var = st(group(clean, &dm, 1));
        let base = st(group(clean, &dm, 2));
        let off_raw = st(group(clean, &dm, 3));
        let off = unparen(&off_raw).to_string();
        let word = re(&format!(r"\b{var}\b"));
        let mut uses = vec![];
        let mut u = dm[1].unwrap();
        while let Some(m) = word.search_from(&clean[..end], u, false) {
            uses.push((m[0].unwrap(), m[1].unwrap()));
            u = m[1].unwrap();
        }
        if uses.len() != 1 {
            continue;
        }
        let plus = re(&format!(r"\(\s*{var}\s*\+\s*({NUM})\s*\)"));
        let Some(pm) = plus.search_from(&clean[..end], dm[1].unwrap(), false) else { continue };
        if pm[0].unwrap() > uses[0].0 || pm[1].unwrap() < uses[0].1 {
            continue;
        }
        let c = st(group(clean, &pm, 1));
        let (vs, ve) = (dm[2 * 3].unwrap(), dm[2 * 3 + 1].unwrap());
        out.push(vec![
            (vs, ve, cs(&format!("({off} + {c})"))),
            (pm[0].unwrap(), pm[1].unwrap(), cs(&var)),
        ]);
        let _ = base;
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let lines = body_lines(clean, part.opening, part.end);
    let folds = fold_edits(clean, part.opening, part.end);
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |family: &str, cand: Text, out: &mut Vec<(Text, Text)>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(family), cand));
        }
    };
    for f in &folds {
        push(FOLD, edit(source, f), &mut out);
    }
    for (i, &(s, e)) in lines.iter().enumerate() {
        let text = st(&clean[s..e]);
        let Some((p, ty, k, op, operand)) = rmw(&text) else { continue };
        let indent: String = text.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let new_stmt = format!("{indent}{}", struct_view(&p, &ty, &k, op, &operand));
        // Moving 0 lines is the struct member alone; the rest move the statement up past plain statements.
        let mut d = 0;
        loop {
            let mut edits = vec![(s, (e + 1).min(source.len()), vec![])];
            if d == 0 {
                edits = vec![(s, e, cs(&new_stmt))];
            } else {
                let (ts, _) = lines[i - d];
                edits.push((ts, ts, cs(&format!("{new_stmt}\n"))));
            }
            push(HOIST, edit(source, &edits), &mut out);
            for f in &folds {
                if f.iter().all(|&(a, b, _)| b <= s || a >= e + 1) && (d == 0 || f.iter().all(|&(a, _, _)| a != lines[i - d].0)) {
                    let mut both = edits.clone();
                    both.extend(f.iter().cloned());
                    push(HOIST, edit(source, &both), &mut out);
                }
            }
            d += 1;
            if d > MAX_HOIST || d > i {
                break;
            }
            let (ps, pe) = lines[i - d];
            let prev = st(&clean[ps..pe]);
            if prev.trim().is_empty() {
                break;
            }
            if !passable(&prev, &p, &k) {
                break;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "in_struct_rmw_hoist.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PUSH: &str = "void func(void *arg0) {
    void *temp_a1;
    void *temp;

    temp = D_80117818 + (D_8011781C * 0x18);
    M2C_FIELD(arg0, s32 *, 0) = (s32) D_8011781C;
    M2C_FIELD(arg0, M2C_UNK **, 0xC) = (void *) (temp + 0x18);
    temp_a1 = D_80117818;
    D_8011781C = 0;
    D_80117818 = arg0;
    M2C_FIELD(arg0, s32 *, 8) = (s32) (M2C_FIELD(arg0, s32 *, 8) & ~0x17);
    M2C_FIELD(arg0, M2C_UNK **, 4) = temp_a1;
}
";

    fn texts(src: &str) -> Vec<(String, String)> {
        variants(&cs(src), &cs("func")).into_iter().map(|(f, t)| (st(&f), st(&t))).collect()
    }

    #[test]
    fn the_matching_combination_is_one_child() {
        // The exact source (judged 0 under KMC GCC 2.7.2 -O2): fold, struct member, moved above `temp_a1 = ...`.
        let want = "void func(void *arg0) {
    void *temp_a1;
    void *temp;

    temp = D_80117818 + (D_8011781C * 0x18 + 0x18);
    M2C_FIELD(arg0, s32 *, 0) = (s32) D_8011781C;
    M2C_FIELD(arg0, M2C_UNK **, 0xC) = (void *) temp;
    ((struct { char pad[8]; s32 v; } *)arg0)->v &= ~0x17;
    temp_a1 = D_80117818;
    D_8011781C = 0;
    D_80117818 = arg0;
    M2C_FIELD(arg0, M2C_UNK **, 4) = temp_a1;
}
";
        let got = texts(PUSH);
        assert!(got.iter().any(|(f, t)| f == HOIST && t == want), "{got:#?}");
    }

    #[test]
    fn offers_the_parts_too() {
        let got = texts(PUSH);
        assert!(got.iter().any(|(f, t)| f == FOLD && t.contains("(D_8011781C * 0x18 + 0x18);") && t.contains("(void *) temp;")));
        assert!(got.iter().any(|(_, t)| t.contains("    ((struct { char pad[8]; s32 v; } *)arg0)->v &= ~0x17;\n    M2C_FIELD(arg0, M2C_UNK **, 4)")));
    }

    #[test]
    fn stops_at_a_call_or_the_same_field() {
        let src = "void func(void *arg0) {
    g = 1;
    f(arg0);
    D_1 = 0;
    *(s32 *)((u8 *)arg0 + 8) &= ~3;
}
";
        let got = texts(src);
        assert!(got.iter().any(|(_, t)| t.contains("    D_1 = 0;\n") && t.find("->v &= ~3").unwrap() < t.find("D_1 = 0").unwrap()));
        assert!(!got.iter().any(|(_, t)| t.find("->v &= ~3").unwrap_or(usize::MAX) < t.find("f(arg0)").unwrap()));
        let same = "void func(void *arg0) {
    M2C_FIELD(arg0, s32 *, 8) = 5;
    M2C_FIELD(arg0, s32 *, 8) |= 2;
}
";
        assert!(texts(same).iter().all(|(_, t)| t.find("->v |= 2").unwrap() > t.find("= 5;").unwrap()));
    }

    #[test]
    fn leaves_other_code_alone() {
        assert!(texts("void func(void) {\n    x = 1;\n}\n").is_empty());
    }
}
