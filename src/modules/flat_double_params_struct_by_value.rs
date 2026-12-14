//! flat_double_params_struct_by_value: a run of `f64` parameters that the decompiler read one by one, written back as
//! the by-value records they were, with the unused integer word in front of them dropped.
//!
//! ```text
//! typedef struct { f64 x; f64 y; f64 z; } Vec3d;
//!
//! Vec3d *f(Vec3d *out, s32 pad, f64 X, f64 A,     Vec3d *f(Vec3d *out, Vec3d rec0, Vec3d rec1) {
//!          f64 B, f64 C, f64 D, f64 E) {     ->       tmp.x = rec0.y * rec1.z - rec0.z * rec1.y;
//!     tmp.x = A * E - B * D;                          ...
//! ```
//!
//! MIPS O32 aligns a record holding a double to 8 bytes, so a record after one pointer leaves `$a1` unused and starts
//! in `$a2`/`$a3`; m2c names that word `arg1` and the record's doubles one parameter each. Passed as scalars the first
//! double arrives in `$a2`/`$a3` and SN GCC copies it to a frame slot of its own (a frame 8 bytes larger and a
//! `mov.d`); passed as part of a record, its words are stored to the record's home slot in the caller's frame and
//! loaded from there, as the target does. A cross product of two `Vec3d` (a bowling game, SN GCC 2.8.1 `-mfp32`:
//! 614 with scalars, 0 with the records).
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "flat_double_params_struct_by_value",
    families: &["flat_double_params_struct_by_value"],
    needs: &["source", "name"],
    order: 121,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "flat_double_params_struct_by_value";

type Text = Vec<char>;

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Byte-free char positions of whole-word `word` in `text` that are not a member name (`.w`, `->w`).
fn word_hits(text: &[char], word: &[char]) -> Vec<usize> {
    let mut hits = vec![];
    let n = word.len();
    if n == 0 || text.len() < n {
        return hits;
    }
    for i in 0..=text.len() - n {
        if text[i..i + n] != *word {
            continue;
        }
        if i > 0 && is_ident(text[i - 1]) {
            continue;
        }
        if i + n < text.len() && is_ident(text[i + n]) {
            continue;
        }
        let mut j = i;
        while j > 0 && text[j - 1].is_whitespace() {
            j -= 1;
        }
        if j > 0 && (text[j - 1] == '.' || (text[j - 1] == '>' && j > 1 && text[j - 2] == '-')) {
            continue;
        }
        hits.push(i);
    }
    hits
}

/// The records of `text` declared `typedef struct [tag] { f64 a; f64 b; ... } Name;` whose fields are all doubles:
/// (name, fields).
fn double_records(text: &str) -> Vec<(String, Vec<String>)> {
    let mut out = vec![];
    let mut from = 0;
    while let Some(k) = text[from..].find("typedef struct") {
        let at = from + k;
        from = at + 14;
        let Some(open) = text[at..].find('{').map(|o| at + o) else { break };
        if text[at + 14..open].trim().chars().any(|c| !is_ident(c)) {
            continue;
        }
        let Some(close) = text[open..].find('}').map(|c| open + c) else { break };
        let Some(semi) = text[close..].find(';').map(|s| close + s) else { break };
        let name = text[close + 1..semi].trim();
        if name.is_empty() || !name.chars().all(is_ident) {
            continue;
        }
        let mut fields = vec![];
        let mut ok = true;
        for decl in text[open + 1..close].split(';') {
            let decl = decl.trim();
            if decl.is_empty() {
                continue;
            }
            let Some(rest) = decl.strip_prefix("f64").or_else(|| decl.strip_prefix("double")) else {
                ok = false;
                break;
            };
            if !rest.starts_with(char::is_whitespace) {
                ok = false;
                break;
            }
            for f in rest.split(',') {
                let f = f.trim();
                if f.is_empty() || !f.chars().all(is_ident) {
                    ok = false;
                }
                fields.push(f.to_string());
            }
        }
        if ok && fields.len() >= 2 {
            out.push((name.to_string(), fields));
        }
    }
    out
}

/// Split one parameter `T name` into (type, name).
fn param(p: &str) -> Option<(String, String)> {
    let p = p.trim();
    let end = p.len();
    let start = p.char_indices().rev().take_while(|(_, c)| is_ident(*c)).last().map(|(i, _)| i)?;
    let ty = p[..start].trim();
    if ty.is_empty() {
        return None;
    }
    Some((ty.split_whitespace().collect::<Vec<_>>().join(" "), p[start..end].to_string()))
}

fn decl(t: &str, p: &str) -> String {
    if t.ends_with('*') {
        format!("{t}{p}")
    } else {
        format!("{t} {p}")
    }
}

fn is_double(ty: &str) -> bool {
    matches!(ty, "f64" | "double")
}

fn is_word_int(ty: &str) -> bool {
    matches!(ty, "s32" | "u32" | "int" | "unsigned int" | "signed int" | "long" | "unsigned long" | "unsigned")
}

/// One child per double-only record type whose field count divides the run of `f64` parameters.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let src: String = source.iter().collect();
    let fname: String = name.iter().collect();
    // The definition: `name(` ... `)` followed by `{`.
    let mut def = None;
    for at in word_hits(source, name) {
        let mut i = at + name.len();
        while i < source.len() && source[i].is_whitespace() {
            i += 1;
        }
        if i >= source.len() || source[i] != '(' {
            continue;
        }
        let Some(close) = source[i..].iter().position(|&c| c == ')').map(|c| i + c) else { continue };
        let mut j = close + 1;
        while j < source.len() && source[j].is_whitespace() {
            j += 1;
        }
        if j < source.len() && source[j] == '{' {
            def = Some((i, close, j));
            break;
        }
    }
    let Some((open, close, brace)) = def else { return vec![] };
    let Some(end) = matching_brace(source, brace) else { return vec![] };
    let body: Text = source[brace..=end].to_vec();
    let params_text: String = source[open + 1..close].iter().collect();
    let Some(params) = params_text.split(',').map(param).collect::<Option<Vec<_>>>() else { return vec![] };
    // The longest run of doubles.
    let Some(first) = params.iter().position(|(t, _)| is_double(t)) else { return vec![] };
    let mut last = first;
    while last + 1 < params.len() && is_double(&params[last + 1].0) {
        last += 1;
    }
    if params[last + 1..].iter().any(|(t, _)| is_double(t)) {
        return vec![];
    }
    let run = &params[first..=last];
    // A word parameter just before the run that the body never reads is the alignment gap.
    let gap = first > 0 && is_word_int(&params[first - 1].0) && word_hits(&body, &cs(&params[first - 1].1)).is_empty();
    let kept_before = if gap { first - 1 } else { first };
    let context = format!("{}\n{}", header.iter().collect::<String>(), src);
    let mut out = vec![];
    for (record, fields) in double_records(&context) {
        let n = fields.len();
        if run.len() % n != 0 {
            continue;
        }
        let mut names = vec![];
        let mut k = 0;
        while names.len() < run.len() / n {
            let candidate = format!("rec{k}");
            k += 1;
            if word_hits(source, &cs(&candidate)).is_empty() {
                names.push(candidate);
            }
        }
        let mut new_body = body.clone();
        for (idx, (_, pname)) in run.iter().enumerate() {
            let value = cs(&format!("{}.{}", names[idx / n], fields[idx % n]));
            let hits = word_hits(&new_body, &cs(pname));
            for h in hits.into_iter().rev() {
                new_body.splice(h..h + pname.chars().count(), value.iter().copied());
            }
        }
        let mut list: Vec<String> = params[..kept_before].iter().map(|(t, p)| decl(t, p)).collect();
        list.extend(names.iter().map(|r| format!("{record} {r}")));
        list.extend(params[last + 1..].iter().map(|(t, p)| decl(t, p)));
        let mut child: Text = source[..open + 1].to_vec();
        child.extend(cs(&list.join(", ")));
        child.extend(source[close..brace].iter().copied());
        child.extend(new_body);
        child.extend(source[end + 1..].iter().copied());
        // A prototype of the function elsewhere in the source must agree.
        let child_text: String = child.iter().collect();
        let child = cs(&fix_prototypes(&child_text, &fname, &params_text, &list.join(", ")));
        if child != source && !out.iter().any(|(_, t)| *t == child) {
            out.push((cs(FAMILY), child));
        }
    }
    out
}

fn fix_prototypes(text: &str, name: &str, old: &str, new: &str) -> String {
    text.replace(&format!("{name}({old});"), &format!("{name}({new});"))
}

fn matching_brace(text: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (i, &c) in text.iter().enumerate().skip(open) {
        if c == '{' {
            depth += 1;
        } else if c == '}' {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "flat_double_params_struct_by_value.variants" => {
            let h = text(a.get(2).copied().unwrap_or(""));
            let v = variants(&text(a[0]), &text(a[1]), &h);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(src: &str, header: &str) -> Vec<String> {
        variants(&cs(src), &cs("func_80042EE8"), &cs(header)).iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const SRC: &str = "typedef struct { f64 x; f64 y; f64 z; } Vec3d;\n\nVec3d *func_80042EE8(Vec3d *arg0, s32 arg1, f64 X, f64 A, f64 B, f64 C, f64 D, f64 E) {\n    Vec3d tmp;\n\n    tmp.x = A * E - B * D;\n    tmp.y = B * C - X * E;\n    tmp.z = X * D - A * C;\n    *arg0 = tmp;\n    return arg0;\n}\n";

    #[test]
    fn regroups_doubles_into_records_and_drops_gap() {
        let t = texts(SRC, "");
        assert_eq!(t.len(), 1, "{t:?}");
        let c = &t[0];
        assert!(c.contains("Vec3d *func_80042EE8(Vec3d *arg0, Vec3d rec0, Vec3d rec1) {"), "{c}");
        assert!(c.contains("tmp.x = rec0.y * rec1.z - rec0.z * rec1.y;"), "{c}");
        assert!(c.contains("tmp.y = rec0.z * rec1.x - rec0.x * rec1.z;"), "{c}");
        assert!(c.contains("tmp.z = rec0.x * rec1.y - rec0.y * rec1.x;"), "{c}");
        assert!(c.contains("tmp.x =") && !c.contains("arg1"), "{c}");
    }

    #[test]
    fn record_from_header_and_read_gap_kept() {
        let src = SRC.replacen("typedef struct { f64 x; f64 y; f64 z; } Vec3d;\n", "", 1).replace("return arg0;", "return arg0 + arg1;");
        let t = texts(&src, "typedef struct Vec3dTag { f64 x; f64 y; f64 z; } Vec3d;");
        assert_eq!(t.len(), 1, "{t:?}");
        assert!(t[0].contains("(Vec3d *arg0, s32 arg1, Vec3d rec0, Vec3d rec1)"), "{}", t[0]);
    }

    #[test]
    fn no_record_of_that_size_means_no_child() {
            let src = SRC.replacen("typedef struct { f64 x; f64 y; f64 z; } Vec3d;\n", "", 1);
        assert!(texts(&src, "typedef struct { f32 x; f32 y; f32 z; } Vec3f;").is_empty());
        let src = SRC.replace(", f64 E", "");
        assert!(texts(&src, "").is_empty());
    }
}
