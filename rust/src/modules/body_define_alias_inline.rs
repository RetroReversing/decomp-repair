//! Rust-only repair: `#define A B` aliases between two locals inside a function body, written out.
//!
//! ```text
//! void *var_s1_2;                          (declaration dropped)
//! #define var_s1_2 temp_v0_7       ->      (line dropped)
//! var_s1_2 = f();                          temp_v0_7 = f();
//! ```
//!
//! Search scaffolding sometimes merges m2c's locals with in-body `#define` lines. They change nothing the compiler
//! sees, but a `#` inside the body hides the function from every family that reads it through `view` (most of the
//! library), so a saved best carrying them gets no children at all. The child is the same program with the aliases
//! substituted: a 2011-instruction N64 function (SN GCC 2.8.1) with twelve such aliases scored the same, and the
//! families it then reached took it 12505 -> 8490 in four steps. Only `#define IDENT IDENT` lines are taken; a name
//! used before its `#define` other than in its own plain declaration keeps the line.
use super::csource::find;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "body_define_alias_inline",
    families: &["body_define_alias_inline"],
    needs: &["source", "name"],
    order: 5,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "body_define_alias_inline";

fn is_ident(word: &str) -> bool {
    let mut chars = word.chars();
    matches!(chars.next(), Some(c) if c == '_' || c.is_ascii_alphabetic())
        && chars.all(|c| c == '_' || c.is_ascii_alphanumeric())
}

fn alias(line: &str) -> Option<(String, String)> {
    let rest = line.trim().strip_prefix('#')?.trim_start().strip_prefix("define")?;
    if !rest.starts_with([' ', '\t']) {
        return None;
    }
    let words: Vec<&str> = rest.split_whitespace().collect();
    (words.len() == 2 && is_ident(words[0]) && is_ident(words[1]) && words[0] != words[1])
        .then(|| (words[0].to_string(), words[1].to_string()))
}

fn word_positions(line: &str, word: &str) -> Vec<usize> {
    let bytes = line.as_bytes();
    let ident = |b: u8| b == b'_' || b.is_ascii_alphanumeric();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = line[from..].find(word) {
        let start = from + at;
        let end = start + word.len();
        if (start == 0 || !ident(bytes[start - 1])) && (end == bytes.len() || !ident(bytes[end])) {
            out.push(start);
        }
        from = end;
    }
    out
}

fn replace_word(line: &str, word: &str, with: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut last = 0;
    for at in word_positions(line, word) {
        out.push_str(&line[last..at]);
        out.push_str(with);
        last = at + word.len();
    }
    out.push_str(&line[last..]);
    out
}

/// A line that only declares `name` (`T name;`, `T *name;`), with no initialiser.
fn declares(line: &str, name: &str) -> bool {
    let t = line.trim();
    let Some(head) = t.strip_suffix(';') else { return false };
    let head = head.trim_end();
    if head.contains(['=', '(', ',', '[', '{', '}']) || !head.ends_with(name) {
        return false;
    }
    let before = head[..head.len() - name.len()].trim_end_matches([' ', '\t', '*']);
    !before.is_empty() && word_positions(head, name).len() == 1 && before.split_whitespace().all(is_ident)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Vec<char>)> {
    let Some((start, end)) = find(source, name) else { return vec![] };
    let text: String = source.iter().collect();
    let byte = |i: usize| source[..i].iter().map(|c| c.len_utf8()).sum::<usize>();
    let (bs, be) = (byte(start), byte(end));
    let body = &text[bs..be];
    let mut lines: Vec<String> = body.split_inclusive('\n').map(str::to_string).collect();
    let mut changed = false;
    let mut index = 0;
    while index < lines.len() {
        let Some((from, to)) = alias(&lines[index]) else {
            index += 1;
            continue;
        };
        let earlier_uses = lines[..index]
            .iter()
            .filter(|l| !word_positions(l, &from).is_empty())
            .collect::<Vec<_>>();
        if earlier_uses.iter().any(|l| !declares(l, &from)) {
            index += 1;
            continue;
        }
        let mut kept = Vec::with_capacity(lines.len());
        let mut removed_before = 0;
        for (i, line) in lines.iter().enumerate() {
            if i == index || (i < index && declares(line, &from)) {
                if i < index {
                    removed_before += 1;
                }
                continue;
            }
            kept.push(if i > index { replace_word(line, &from, &to) } else { line.clone() });
        }
        lines = kept;
        index -= removed_before;
        changed = true;
    }
    if !changed {
        return vec![];
    }
    let mut out = String::with_capacity(text.len());
    out.push_str(&text[..bs]);
    out.push_str(&lines.concat());
    out.push_str(&text[be..]);
    vec![(FAMILY.to_string(), cs(&out))]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "body_define_alias_inline.variants" || a.len() < 2 {
        return None;
    }
    let v = variants(&text(a[0]), &text(a[1]));
    Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn child(src: &str) -> Option<String> {
        variants(&cs(src), &cs("func")).into_iter().next().map(|(_, t)| t.into_iter().collect())
    }

    #[test]
    fn writes_out_aliases_and_drops_their_declarations() {
        let src = "s32 f(void);\nvoid func(void) {\n    void *temp_v0_7;\n    void *var_s1_2;\n    s32 var_s1;\n    s32 var_s3;\n\n#define var_s1_2 temp_v0_7\n#define var_s1 var_s3\n    var_s1_2 = (void *) f();\n    var_s1 = var_s1 + 1;\n    temp_v0_7 = 0;\n}\n";
        let out = child(src).unwrap();
        assert_eq!(out, "s32 f(void);\nvoid func(void) {\n    void *temp_v0_7;\n    s32 var_s3;\n\n    temp_v0_7 = (void *) f();\n    var_s3 = var_s3 + 1;\n    temp_v0_7 = 0;\n}\n");
    }

    #[test]
    fn keeps_an_alias_used_before_its_define_and_other_macros() {
        let used = "void func(void) {\n    s32 a;\n    s32 b;\n    a = 1;\n#define a b\n    a = 2;\n}\n";
        assert!(child(used).is_none());
        let expression = "void func(void) {\n    s32 b;\n#define a (b + 1)\n    b = a;\n}\n";
        assert!(child(expression).is_none());
    }

    #[test]
    fn whole_words_only() {
        let src = "void func(void) {\n    s32 t;\n    s32 t2;\n    s32 u;\n#define t u\n    t2 = t;\n}\n";
        assert!(child(src).unwrap().contains("    t2 = u;\n"));
    }
}
