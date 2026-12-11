//! A point read into three float locals and multiplied by a 3x3 matrix into another point, written as the small
//! `static inline` transform the game called:
//!
//! ```c
//! x = spA0[j].x; y = spA0[j].y; z = spA0[j].z;
//! spE0[j].x = x * m[0] + y * m[1] + z * m[2];
//! spE0[j].y = x * m[3] + y * m[4] + z * m[5];
//! spE0[j].z = x * m[6] + y * m[7] + z * m[8];
//! ```
//!
//! is `transform_point(&spA0[j], &spE0[j], m);` with the helper defined above the function. The inlined call is not the
//! same code as the statements: GCC 2.8 expands an inline function's pointer arguments with `EXPAND_SUM`
//! (integrate.c), so `&spA0[j]` stays the sum `j * 12 + frame + 0x70` instead of `&spA0 + j * 12`; the frame base
//! becomes its own loop invariant (one register, spilled, shared by both arrays) and each pointer is rebuilt from the
//! loop's offset register (`addu $v0, $s1, $t2; addiu $v0, $v0, 0x70`). No spelling of the statements gives that:
//! in a 1003-instruction SN GCC 2.8.1 ring effect `(spA0 + j)->x`, `p = &spA0[j]`, `q = &spE0[j]` and their mixes all
//! hoisted `sp+0xa0` or folded the offsets, and the helper took the loop to the target's code (1936 -> 1090, 117 -> 101
//! differing rows). The camera update in docs/learnings (inline-transform-out-pointer-stores) found the same helper.
//!
//! The three locals must be read nowhere else (they become the helper's), the matrix is one array indexed by
//! constants, and both points have one declared record type.
use super::csource::find;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{re, Edit};
use super::{cs, escape, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "point_transform_helper",
    families: &["point_transform_helper"],
    needs: &["source", "name"],
    order: 160,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "point_transform_helper";
/// A point: `A[idx]` (an array element) or `P->` / `(*P).` (through a pointer).
const POINT: &str = r"(?:[A-Za-z_]\w*\s*\[[^\[\];=]+\]\s*\.|[A-Za-z_]\w*\s*->|\(\s*\*\s*[A-Za-z_]\w*\s*\)\s*\.)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    st(&escape(t))
}

fn squash(t: &[char]) -> String {
    t.iter().filter(|c| !c.is_whitespace()).collect()
}

/// `(base, is_pointer)` of a point prefix: `spA0[j].` -> (`spA0`, false), `p->` / `(*p).` -> (`p`, true).
fn base_of(prefix: &[char]) -> (String, bool) {
    let s = squash(prefix);
    if let Some(stripped) = s.strip_suffix("->") {
        (stripped.to_string(), true)
    } else if s.starts_with("(*") {
        (s.trim_start_matches("(*").trim_end_matches(").").to_string(), true)
    } else {
        (s[..s.find('[').unwrap()].to_string(), false)
    }
}

/// The record type a point's base is declared with (`Vec3f spA0[5];`, `Vec3f *p;`).
fn record_type(text: &[char], base: &str, pointer: bool) -> Option<String> {
    let b = esc(&cs(base));
    let pattern = if pointer {
        format!(r"(?:^|[;{{}}(,])\s*(?:const\s+)?({IDENT})\s*\*\s*{b}\s*[;,)=]")
    } else {
        format!(r"(?:^|[;{{}}])\s*({IDENT})\s+{b}\s*\[")
    };
    let m = re(&pattern).search(text, 0)?;
    let t = st(&text[m[2].unwrap()..m[3].unwrap()]);
    if ["return", "goto", "case", "else"].contains(&t.as_str()) {
        return None;
    }
    Some(t)
}

/// The argument passed for a point: `&spA0[j]` for an element, `p` for a pointer.
fn argument(prefix: &[char]) -> String {
    let (base, pointer) = base_of(prefix);
    if pointer {
        base
    } else {
        let s: String = prefix.iter().collect();
        let s = s.trim_end();
        format!("&{}", s.strip_suffix('.').unwrap_or(s).trim_end())
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let Some(span_) = find(source, name) else { return vec![] };
    let clean = &part.clean;
    let (from, to) = (part.opening + 1, part.end.saturating_sub(1).min(clean.len()));
    let body = &clean[from..to];
    let read = format!(r"({IDENT})\s*=\s*({POINT})\s*({IDENT})\s*;\s*");
    let write = format!(r"({POINT})\s*({IDENT})\s*=(?!=)\s*([^;{{}}]+);\s*");
    let run = re(&format!(r"(?:^|(?<=[;{{}}]))(\s*){read}{read}{read}{write}{write}{write}"));
    let mut out: Vec<(Text, Text)> = vec![];
    for m in run.find_all(body) {
        let g = |k: usize| body[m[2 * k].unwrap()..m[2 * k + 1].unwrap()].to_vec();
        let locals = [g(2), g(5), g(8)];
        let ins = [g(3), g(6), g(9)];
        let in_fields = [g(4), g(7), g(10)];
        let outs = [g(11), g(14), g(17)];
        let out_fields = [g(12), g(15), g(18)];
        let exprs = [g(13), g(16), g(19)];
        let same = |v: &[Text; 3]| v.iter().all(|x| squash(x) == squash(&v[0]));
        if !same(&ins) || !same(&outs) || squash(&ins[0]) == squash(&outs[0]) {
            continue;
        }
        if locals[0] == locals[1] || locals[1] == locals[2] || locals[0] == locals[2] {
            continue;
        }
        // the locals are float locals read nowhere else in the function
        let float_local = |l: &Text| {
            re(&format!(r"(?:^|[;{{}}])\s*(?:f32|float)\s+{}\s*;", esc(l))).search(body, 0).is_some()
                && re(&format!(r"(?<![\w.>])\b{}\b", esc(l))).find_all(body).len()
                    == 1 + 1 + exprs.iter().map(|e| re(&format!(r"\b{}\b", esc(l))).find_all(e).len()).sum::<usize>()
        };
        if !locals.iter().all(float_local) {
            continue;
        }
        // the expressions use only the locals, one matrix indexed by constants, literals and arithmetic
        let mut matrix: Option<String> = None;
        let mut ok = true;
        for e in &exprs {
            for t in re(r"[A-Za-z_]\w*(?:\s*\[\s*[^\]]*\])?").find_all(e) {
                let tok = squash(&e[t[0].unwrap()..t[1].unwrap()]);
                if locals.iter().any(|l| st(l) == tok) || re(r"^[0-9]").match_at(&cs(&tok), 0).is_some() {
                    continue;
                }
                match re(&format!(r"^({IDENT})\[(?:0[xX][0-9a-fA-F]+|[0-9]+)\]$")).match_at(&cs(&tok), 0) {
                    Some(mm) => {
                        let arr: String = cs(&tok)[mm[2].unwrap()..mm[3].unwrap()].iter().collect();
                        if matrix.get_or_insert_with(|| arr.clone()) != &arr {
                            ok = false;
                        }
                    }
                    None if tok.ends_with('f') && re(r"^[0-9.]").match_at(&cs(&tok), 0).is_some() => {}
                    None => ok = false,
                }
            }
            if re(r"[^\w\s.\[\]()+\-*/]").search(e, 0).is_some() {
                ok = false;
            }
        }
        let Some(matrix) = matrix.filter(|_| ok) else { continue };
        let (in_base, in_ptr) = base_of(&ins[0]);
        let (out_base, out_ptr) = base_of(&outs[0]);
        let (Some(in_type), Some(out_type)) = (record_type(clean, &in_base, in_ptr), record_type(clean, &out_base, out_ptr))
        else {
            continue;
        };
        if in_type != out_type {
            continue;
        }
        let m_esc = esc(&cs(&matrix));
        let matrix_type = re(&format!(r"(?:^|[;{{}}(,])\s*({IDENT})\s*(?:\*\s*{m_esc}\b|{m_esc}\s*\[)"))
            .search(clean, 0)
            .map(|x| st(&clean[x[2].unwrap()..x[3].unwrap()]))
            .unwrap_or_else(|| "f32".into());
        let mut helper_name = "transform_point".to_string();
        let mut k = 2;
        while re(&format!(r"\b{helper_name}\b")).search(source, 0).is_some() {
            helper_name = format!("transform_point_{k}");
            k += 1;
        }
        let mut helper = format!("static inline void {helper_name}({in_type} *in, {in_type} *out, {matrix_type} *m)\n{{\n");
        for (l, f) in locals.iter().zip(in_fields.iter()) {
            helper += &format!("    f32 {} = in->{};\n", st(l), st(f));
        }
        let renamed = |e: &Text| -> String {
            let s = st(e);
            re(&format!(r"\b{m_esc}\s*\["))
                .find_all(&cs(&s))
                .iter()
                .rev()
                .fold(s.clone(), |acc, hit| {
                    let (a, b) = (hit[0].unwrap(), hit[1].unwrap());
                    let chars: Vec<char> = acc.chars().collect();
                    let mut v: String = chars[..a].iter().collect();
                    v.push_str("m[");
                    v.extend(chars[b..].iter());
                    v
                })
        };
        for (f, e) in out_fields.iter().zip(exprs.iter()) {
            helper += &format!("    out->{} = {};\n", st(f), renamed(e).trim());
        }
        helper += "}\n\n";
        let indent: String = g(1).iter().rev().take_while(|&&c| c == ' ' || c == '\t').collect();
        let call = format!("{indent}{helper_name}({}, {}, {matrix});\n", argument(&ins[0]), argument(&outs[0]));
        let lead = g(1);
        let newline = lead.iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let start = from + m[2].unwrap() + newline;
        let mut stop = from + m[1].unwrap();
        while stop > start && clean[stop - 1].is_whitespace() {
            stop -= 1;
        }
        let call = call.trim_end_matches('\n').to_string();
        // `p = &spA0[j];` just above, and `p` overwritten (or unused) after: the address goes straight into the call,
        // which keeps the `EXPAND_SUM` form (the ring effect: 1936 -> 1090 passing `&spA0[j]`, 1501 passing `p`).
        let mut children: Vec<Vec<Edit>> = vec![];
        if in_ptr {
            let pn = esc(&cs(&in_base));
            let before = &body[..start - from];
            let assign = re(&format!(r"(?:^|(?<=[;{{}}]))(\s*){pn}\s*=\s*(&[^;=]+?)\s*;\s*$")).search(before, 0);
            let after = &body[stop - from..];
            let next = re(&format!(r"(?<![\w.>])\b{pn}\b")).search(after, 0);
            let dead = next.is_none_or(|n| re(r"\s*=(?!=)").match_at(after, n[1].unwrap()).is_some());
            if let (Some(a), true) = (assign, dead) {
                let address = st(&before[a[4].unwrap()..a[5].unwrap()]);
                let lead_a = &before[a[2].unwrap()..a[3].unwrap()];
                let cut = from + a[2].unwrap() + lead_a.iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
                let direct = format!("{indent}{helper_name}({address}, {}, {matrix});", argument(&outs[0]));
                children.push(vec![(span_.0, span_.0, cs(&helper)), (cut, stop, cs(&direct))]);
            }
        }
        children.push(vec![(span_.0, span_.0, cs(&helper)), (start, stop, cs(&call))]);
        for edits in children {
            let text = edit(source, &edits);
            if text != source && !out.iter().any(|(_, t)| *t == text) {
                out.push((cs(FAMILY), text));
            }
        }
        if out.len() >= 2 {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "point_transform_helper.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RING: &str = "typedef struct { f32 x, y, z; } Vec3f;\n\nvoid f(Vec3f *base)\n{\n  Vec3f spA0[5];\n  Vec3f spE0[5];\n  f32 sp130[12];\n  u32 j;\n  f32 x;\n  f32 y;\n  f32 z;\n  for (j = 0; j < 5; j++)\n  {\n    x = spA0[j].x;\n    y = spA0[j].y;\n    z = spA0[j].z;\n    spE0[j].x = x * sp130[0] + y * sp130[1] + z * sp130[2];\n    spE0[j].y = x * sp130[3] + y * sp130[4] + z * sp130[5];\n    spE0[j].z = x * sp130[6] + y * sp130[7] + z * sp130[8];\n    g(&spE0[j]);\n  }\n}\n";

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn writes_the_transform_as_an_inline_helper() {
        let out = run(RING);
        assert_eq!(out.len(), 1, "{out:?}");
        let t = &out[0];
        assert!(t.contains("static inline void transform_point(Vec3f *in, Vec3f *out, f32 *m)\n{\n    f32 x = in->x;\n    f32 y = in->y;\n    f32 z = in->z;\n    out->x = x * m[0] + y * m[1] + z * m[2];\n    out->y = x * m[3] + y * m[4] + z * m[5];\n    out->z = x * m[6] + y * m[7] + z * m[8];\n}\n\nvoid f(Vec3f *base)"), "{t}");
        assert!(t.contains("  {\n    transform_point(&spA0[j], &spE0[j], sp130);\n    g(&spE0[j]);"), "{t}");
    }

    #[test]
    fn pointer_point_passed_as_is() {
        let src = RING.replace("  f32 z;\n", "  f32 z;\n  Vec3f *p;\n").replace("    x = spA0[j].x;\n    y = spA0[j].y;\n    z = spA0[j].z;\n", "    p = &spA0[j];\n    x = p->x;\n    y = p->y;\n    z = p->z;\n");
        let out = run(&src);
        assert_eq!(out.len(), 2, "{out:?}");
        assert!(out[0].contains("  {\n    transform_point(&spA0[j], &spE0[j], sp130);\n    g(&spE0[j]);"), "{}", out[0]);
        assert!(out[1].contains("    p = &spA0[j];\n    transform_point(p, &spE0[j], sp130);"), "{}", out[1]);
        let live = src.replace("    g(&spE0[j]);\n", "    g(&spE0[j]);\n    g(p);\n");
        let out = run(&live);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("transform_point(p, &spE0[j], sp130);"));
    }

    #[test]
    fn locals_used_later_block_it() {
        let src = RING.replace("    g(&spE0[j]);\n", "    g(&spE0[j]);\n    h(x);\n");
        assert!(run(&src).is_empty());
        let two_matrices = RING.replace("z * sp130[8]", "z * other[8]");
        assert!(run(&two_matrices).is_empty());
    }
}
