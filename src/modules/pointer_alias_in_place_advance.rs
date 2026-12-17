//! pointer_alias_in_place_advance: rewrite an offset pointer alias (`q = p + K; ...; *q = ...;`) into an in-place
//! advance of the base pointer (`p += K; *p = ...;`) right before the alias's first use, when the base pointer is dead
//! after that point in the block.
//!
//! The case (IDO 5.3 `-O2 -mips2`, a 56-instruction N64 random-vector initializer, 60 -> 0): the saved best set
//! `q = p + 2;` before `p[0] = v; p[1] = ...; *q = ...;`, placing `addiu $s2, $s1, 8` before the second `jal` instead
//! of between the second and third `jal`. Sinking `q = p + 2;` down to `*q` (`offset_pointer_sink`) scored 350 because
//! IDO folded `q = p + 2; *q = ...;` into `move $s2, $s1; ... swc1 $f8, 8($s2)`. Replacing the alias with `p += 2; *p =
//! ...;` after `p[1]` emits `addiu $s2, $s1, 8` between the second and third calls and `swc1 $f8, ($s2)` in the loop
//! branch delay slot (score 0).
use super::csource::find;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "pointer_alias_in_place_advance",
    families: &["pointer_alias_in_place_advance"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "pointer_alias_in_place_advance";
const LIMIT: usize = 4;

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_ident(t: &str) -> bool {
    !t.is_empty() && !t.chars().next().unwrap().is_ascii_digit() && t.chars().all(is_ident_char)
}

fn is_number(t: &str) -> bool {
    let t = t.trim();
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        !h.is_empty() && h.chars().all(|c| c.is_ascii_hexdigit())
    } else {
        !t.is_empty() && t.chars().all(|c| c.is_ascii_digit())
    }
}

fn mentions(text: &str, word: &str) -> bool {
    let b = text.as_bytes();
    let mut at = 0;
    while let Some(i) = text[at..].find(word) {
        let s = at + i;
        let e = s + word.len();
        if (s == 0 || !is_ident_char(b[s - 1] as char)) && (e >= b.len() || !is_ident_char(b[e] as char)) {
            return true;
        }
        at = e;
    }
    false
}

fn replace_ident(text: &str, from: &str, to: &str) -> String {
    let b = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(i) = text[at..].find(from) {
        let s = at + i;
        let e = s + from.len();
        if (s == 0 || !is_ident_char(b[s - 1] as char)) && (e >= b.len() || !is_ident_char(b[e] as char)) {
            out.push_str(&text[at..s]);
            out.push_str(to);
        } else {
            out.push_str(&text[at..e]);
        }
        at = e;
    }
    out.push_str(&text[at..]);
    out
}

fn assigns(line: &str, name: &str) -> bool {
    let b = line.as_bytes();
    let mut at = 0;
    while let Some(i) = line[at..].find(name) {
        let s = at + i;
        let e = s + name.len();
        at = e;
        if (s > 0 && is_ident_char(b[s - 1] as char)) || (e < b.len() && is_ident_char(b[e] as char)) {
            continue;
        }
        let rest = line[e..].trim_start();
        let pre = line[..s].trim_end();
        let is_deref = pre.ends_with('*');
        if rest.starts_with("++")
            || rest.starts_with("--")
            || pre.ends_with("++")
            || pre.ends_with("--")
            || (!is_deref
                && ((rest.starts_with('=') && !rest.starts_with("=="))
                    || ["+=", "-=", "*=", "/=", "|=", "&=", "^=", "<<=", ">>="]
                        .iter()
                        .any(|op| rest.starts_with(op))))
        {
            return true;
        }
    }
    false
}

fn balanced(line: &str) -> bool {
    let mut d = 0i32;
    for c in line.chars() {
        match c {
            '{' | '(' => d += 1,
            '}' | ')' => {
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

/// `q = p + K;` / `q = p - K;` -> `(alias, base, op, offset)`.
fn alias_offset_set(t: &str) -> Option<(String, String, char, String)> {
    let t = t.strip_suffix(';')?.trim();
    let eq = t.find(" = ")?;
    let alias = t[..eq].trim();
    if !is_ident(alias) {
        return None;
    }
    let rhs = t[eq + 3..].trim();
    let (op, pos) = if let Some(p) = rhs.find(" + ") {
        ('+', p)
    } else if let Some(p) = rhs.find(" - ") {
        ('-', p)
    } else {
        return None;
    };
    let base = rhs[..pos].trim();
    let offset = rhs[pos + 3..].trim();
    (is_ident(base) && is_number(offset) && base != alias)
        .then(|| (alias.to_string(), base.to_string(), op, offset.to_string()))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((s, e)) = find(source, name) else { return vec![] };
    let src: String = source.iter().collect();
    let pre: String = source[..s].iter().collect();
    let text: String = source[s..e.min(source.len())].iter().collect();
    let post: String = source[e.min(source.len())..].iter().collect();
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];

    for i in 0..lines.len() {
        let line = lines[i];
        let indent = line.len() - line.trim_start().len();
        let Some((alias, base, op, offset)) = alias_offset_set(line.trim()) else { continue };

        // Walk statements at the same depth until the first use of `alias`.
        let mut j = i + 1;
        while j < lines.len() {
            let l = lines[j];
            let t = l.trim();
            let li = l.len() - l.trim_start().len();
            if t.is_empty()
                || li != indent
                || !t.ends_with(';')
                || !balanced(t)
                || t.starts_with("return")
                || t.starts_with("goto")
                || t.starts_with("break")
                || t.starts_with("continue")
                || mentions(t, &alias)
                || assigns(t, &base)
            {
                break;
            }
            j += 1;
        }
        if j >= lines.len() || !mentions(lines[j], &alias) {
            continue;
        }
        let lj = lines[j];
        if lj.len() - lj.trim_start().len() != indent {
            continue;
        }

        // Find the end of the enclosing block (lines at >= indent).
        let mut end = j;
        while end < lines.len() {
            let l = lines[end];
            let t = l.trim();
            let li = l.len() - l.trim_start().len();
            if !t.is_empty() && li < indent {
                break;
            }
            end += 1;
        }

        // `base` must not be read or written from `j` to `end`, and `alias` must not be
        // reassigned in `j..end` or referenced after `end`.
        if (j..end).any(|k| mentions(lines[k], &base) || assigns(lines[k], &alias)) {
            continue;
        }
        if (end..lines.len()).any(|k| mentions(lines[k], &alias)) {
            continue;
        }

        let indent_str = &line[..indent];
        let advance = format!("{indent_str}{base} {op}= {offset};\n");
        let mut child: Vec<String> = lines.iter().map(|s| (*s).to_string()).collect();
        child.remove(i);
        child.insert(j - 1, advance);
        for k in j..end {
            if mentions(&child[k], &alias) {
                child[k] = replace_ident(&child[k], &alias, &base);
            }
        }
        let whole = format!("{pre}{}{post}", child.concat());
        if whole != src {
            out.push((cs(FAMILY), cs(&whole)));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pointer_alias_in_place_advance.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    const SRC: &str = "\
void f(void) {
    s16 i;
    f32 *p;
    f32 *q;
    for (i = 0; i < 20; i++) {
        p = (f32 *)((u8 *)D_80349440 + i * 12);
        q = p + 2;
        p[0] = g();
        p[1] = g();
        *q = g();
    }
}
";

    #[test]
    fn rewrites_early_alias_to_in_place_advance() {
        let k = kids(SRC);
        assert_eq!(k.len(), 1, "{k:?}");
        assert!(
            k[0].contains("        p[1] = g();\n        p += 2;\n        *p = g();\n"),
            "{}",
            k[0]
        );
        assert!(!k[0].contains("q = p + 2;"), "{}", k[0]);
    }

    #[test]
    fn skips_when_base_is_used_after_alias() {
        let src = SRC.replace("        *q = g();\n", "        *q = g();\n        p[0] = 0.0f;\n");
        assert!(kids(&src).is_empty());
    }

    #[test]
    fn skips_when_alias_is_used_after_block() {
        let src = SRC.replace("    }\n}", "    }\n    *q = 0.0f;\n}");
        assert!(kids(&src).is_empty());
    }
}
