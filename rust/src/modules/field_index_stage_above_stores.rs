//! Rust-only repair: a field used as an array index, read into an `s32` local above the stores in front of the
//! indexed store.
//!
//! ```text
//!     M2C_FIELD(arg0, u8 *, 0x76) = 1U;                 staged_index0 = M2C_FIELD(arg0, u8 *, 0x6E);
//!     gEarthHitCount = 0;                       ->      M2C_FIELD(arg0, u8 *, 0x76) = 1U;
//!     table[M2C_FIELD(arg0, u8 *, 0x6E)] = 0;           gEarthHitCount = 0;
//!                                                       table[staged_index0] = 0;
//! ```
//!
//! GCC cannot read the index field past a store that may alias it, so a target that loads it first (`lbu $a0,
//! 0x6e($s4)` ahead of the `sb`/`sh` stores, scaled after them) read it into a local. An `s32` local also drops the
//! `andi 0xff` a byte local keeps. A 2011-instruction N64 player update (SN GCC 2.8.1) went 4805 -> 4170 with the
//! child; a `u8` local gave 4345. The index is `M2C_FIELD(p, T *, off)` or `p->field`; the stores passed over are plain
//! assignments without calls (through pointers too), and the index's base is not assigned among them. One child per
//! indexed store, and one that stages all of them. Proposals; the byte judge decides.
use super::csource::find;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "field_index_stage_above_stores",
    families: &["field_index_stage_above_stores"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "field_index_stage_above_stores";
const LIMIT: usize = 12;

fn ident_char(c: char) -> bool {
    c == '_' || c.is_ascii_alphanumeric()
}

fn is_ident(s: &str) -> bool {
    let mut it = s.chars();
    matches!(it.next(), Some(c) if c == '_' || c.is_ascii_alphabetic()) && it.all(ident_char)
}

/// The field expression inside `[...]` and its base name: `M2C_FIELD(base, T *, off)` or `base->field`.
fn field_index(inner: &str) -> Option<String> {
    let inner = inner.trim();
    if let Some(args) = inner.strip_prefix("M2C_FIELD(").and_then(|r| r.strip_suffix(')')) {
        if args.contains(['(', ')', '[', ']', '=']) {
            return None;
        }
        let parts: Vec<&str> = args.split(',').map(str::trim).collect();
        return (parts.len() == 3 && is_ident(parts[0]) && parts[1].ends_with('*')).then(|| parts[0].to_string());
    }
    let (base, field) = inner.split_once("->")?;
    (is_ident(base.trim()) && is_ident(field.trim())).then(|| base.trim().to_string())
}

/// A plain store statement line `LHS = value;` (also compound), with no call in it. Returns its assigned text.
fn store_lhs(line: &str) -> Option<String> {
    let t = line.trim();
    let body = t.strip_suffix(';')?;
    if t.starts_with(['#', '}', '{']) || body.contains(';') || body.contains('{') {
        return None;
    }
    let bytes: Vec<char> = body.chars().collect();
    let mut at = None;
    for i in 0..bytes.len() {
        if bytes[i] == '=' && bytes.get(i + 1) != Some(&'=') && (i == 0 || !matches!(bytes[i - 1], '=' | '!' | '<' | '>')) {
            at = Some(i);
            break;
        }
    }
    let at = at?;
    let lhs: String = bytes[..at].iter().collect();
    let lhs = lhs.trim_end_matches(['+', '-', '*', '/', '%', '&', '|', '^', '<', '>']).trim().to_string();
    let rhs: String = bytes[at + 1..].iter().collect();
    // no calls on the right; on the left only M2C_FIELD(...)
    let calls = |s: &str| {
        let c: Vec<char> = s.chars().collect();
        (0..c.len()).any(|i| {
            c[i] == '(' && {
                let mut j = i;
                while j > 0 && c[j - 1] == ' ' {
                    j -= 1;
                }
                let mut k = j;
                while k > 0 && ident_char(c[k - 1]) {
                    k -= 1;
                }
                let word: String = c[k..j].iter().collect();
                !word.is_empty() && word != "M2C_FIELD" && !word.chars().next().unwrap().is_ascii_digit()
                    && !matches!(word.as_str(), "s8" | "u8" | "s16" | "u16" | "s32" | "u32" | "f32" | "f64" | "void" | "int" | "char" | "short")
            }
        })
    };
    if lhs.is_empty() || calls(&lhs) || calls(&rhs) {
        return None;
    }
    Some(lhs)
}

fn mentions(text: &str, word: &str) -> bool {
    let c: Vec<char> = text.chars().collect();
    let w: Vec<char> = word.chars().collect();
    (0..c.len()).any(|i| {
        c[i..].starts_with(&w)
            && (i == 0 || !ident_char(c[i - 1]))
            && c.get(i + w.len()).map_or(true, |&x| !ident_char(x))
    })
}

struct Site {
    line: usize,
    run_start: usize,
    field: String,
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Vec<char>)> {
    let Some((start, end)) = find(source, name) else { return vec![] };
    let text: String = source.iter().collect();
    let byte = |i: usize| source[..i].iter().map(|c| c.len_utf8()).sum::<usize>();
    let (bs, be) = (byte(start), byte(end));
    let body = &text[bs..be];
    if body.contains("staged_index") {
        return vec![];
    }
    let Some(open) = body.find('{') else { return vec![] };
    let lines: Vec<&str> = body[open + 1..].split_inclusive('\n').collect();
    let mut sites = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let Some(lhs) = store_lhs(line) else { continue };
        if !lhs.ends_with(']') {
            continue;
        }
        let Some(lb) = lhs.find('[') else { continue };
        let inner = &lhs[lb + 1..lhs.len() - 1];
        let Some(base) = field_index(inner) else { continue };
        let mut run_start = i;
        while run_start > 0 {
            let prev = lines[run_start - 1];
            match store_lhs(prev) {
                Some(l) if !mentions(&l, &base) || l.contains("M2C_FIELD") || l.contains("->") => {
                    if l.trim() == base {
                        break;
                    }
                    run_start -= 1;
                }
                _ => break,
            }
        }
        if run_start == i {
            continue;
        }
        sites.push(Site { line: i, run_start, field: inner.trim().to_string() });
        if sites.len() >= LIMIT {
            break;
        }
    }
    let build = |chosen: &[&Site]| -> Vec<char> {
        let mut out_lines: Vec<String> = lines.iter().map(|s| s.to_string()).collect();
        let mut order: Vec<(usize, &&Site)> = chosen.iter().enumerate().collect();
        order.sort_by(|a, b| b.1.run_start.cmp(&a.1.run_start));
        for (n, site) in &order {
            let local = format!("staged_index{n}");
            let target = out_lines[site.line].replacen(&format!("[{}]", site.field), &format!("[{local}]"), 1);
            out_lines[site.line] = target;
            let first = &out_lines[site.run_start];
            let indent: String = first.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
            out_lines.insert(site.run_start, format!("{indent}{local} = {};\n", site.field));
        }
        let mut decls = String::new();
        for n in 0..chosen.len() {
            decls.push_str(&format!("\n    s32 staged_index{n};"));
        }
        let mut out = String::with_capacity(text.len() + 128);
        out.push_str(&text[..bs + open + 1]);
        out.push_str(&decls);
        out.push_str(&out_lines.concat());
        out.push_str(&text[be..]);
        cs(&out)
    };
    let mut found = Vec::new();
    if sites.len() > 1 {
        let all: Vec<&Site> = sites.iter().collect();
        found.push((FAMILY.to_string(), build(&all)));
    }
    for site in &sites {
        found.push((FAMILY.to_string(), build(&[site])));
    }
    found.truncate(LIMIT);
    found
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "field_index_stage_above_stores.variants" || a.len() < 2 {
        return None;
    }
    let v = variants(&text(a[0]), &text(a[1]));
    Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "extern u16 gCount;\nextern s32 table[];\nvoid func(void *arg0) {\n    if (gCount >= 0x15U) {\n        M2C_FIELD(arg0, u8 *, 0x76) = 1U;\n        gCount = 0;\n        ((s32 *)(void *)table)[M2C_FIELD(arg0, u8 *, 0x6E)] = 0;\n    }\n}\n";

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("func")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn stages_the_index_above_the_run() {
        let k = kids(SRC);
        assert_eq!(k.len(), 1);
        assert!(k[0].contains("void func(void *arg0) {\n    s32 staged_index0;\n"));
        assert!(k[0].contains("        staged_index0 = M2C_FIELD(arg0, u8 *, 0x6E);\n        M2C_FIELD(arg0, u8 *, 0x76) = 1U;\n        gCount = 0;\n        ((s32 *)(void *)table)[staged_index0] = 0;\n"));
    }

    #[test]
    fn arrow_fields_and_two_sites_get_a_joint_child() {
        let src = SRC.replace("M2C_FIELD(arg0, u8 *, 0x6E)", "p->slot").replace("void func(void *arg0) {\n", "void func(Obj *p) {\n")
            + "void other(void) {}\n";
        assert_eq!(kids(&src).len(), 1);
        let two = SRC.replace("        gCount = 0;\n        ((s32", "        gCount = 0;\n        ((s32").replace("    }\n}\n", "        gCount = 2;\n        table[M2C_FIELD(arg0, u8 *, 0x6F)] = 1;\n    }\n}\n");
        let k = kids(&two);
        assert_eq!(k.len(), 3);
        assert!(k[0].contains("staged_index0") && k[0].contains("staged_index1"));
    }

    #[test]
    fn not_without_a_store_before_or_past_a_call() {
        let alone = SRC.replace("        M2C_FIELD(arg0, u8 *, 0x76) = 1U;\n        gCount = 0;\n", "");
        assert!(kids(&alone).is_empty());
        let call = SRC.replace("        M2C_FIELD(arg0, u8 *, 0x76) = 1U;\n        gCount = 0;\n", "        gCount = next();\n");
        assert!(kids(&call).is_empty());
        let base = SRC.replace("        gCount = 0;\n", "        arg0 = 0;\n").replace("        M2C_FIELD(arg0, u8 *, 0x76) = 1U;\n", "");
        assert!(kids(&base).is_empty());
    }
}
