//! A `u8` local compared against a character, widened to the `s32` the original held it in, with the compare
//! narrowing it and the matched arm storing the constant it just compared:
//! `u8 ch = *p; if ((ch & 0xFF) == '.') { ...; *q = ch; ... }` becomes
//! `s32 ch = *p; if ((u8)ch == '.') { ...; *q = '.'; ... }`.
//!
//! A `u8` local is a QImode pseudo that GCC keeps zero-extended at every use; an `s32` one loaded by `lbu` is already
//! the word the other uses want, and the `(u8)` compare and the constant store leave the `andi` and the copy out of
//! the arm. A name normaliser in an asset loader (SN64 GCC 2.8.1, uppercasing a file name up to its '.') went
//! 800 -> 775 with all three together; the type alone or the compare alone moves nothing. One-line `#define`s in the
//! function are tolerated: a local a macro names is left alone.
use super::integer_repair_support::{defines_mention, view_with_defines};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "byte_local_compare_widen";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 175,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: true,
    sdk: false,
};

fn is_ident(word: &str) -> bool {
    let mut chars = word.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn is_constant(text: &str) -> bool {
    let t = text.trim();
    (t.len() >= 3 && t.starts_with('\'') && t.ends_with('\'') && !t[1..t.len() - 1].contains('\''))
        || (!t.is_empty() && t.chars().all(|c| c.is_ascii_hexdigit() || c == 'x' || c == 'X') && t.starts_with(|c: char| c.is_ascii_digit()))
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// `(local, constant)` of `if ((local & 0xFF) == K) {` or `if (local == K) {`.
fn compare(line: &str) -> Option<(&str, &str)> {
    let inner = line.trim().strip_prefix("if (")?.strip_suffix(") {")?;
    let (left, constant) = inner.split_once(" == ")?;
    let local = left.strip_prefix('(').and_then(|l| l.strip_suffix(" & 0xFF)")).unwrap_or(left);
    (is_ident(local) && is_constant(constant)).then_some((local, constant))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((part, defines)) = view_with_defines(source, name) else { return vec![] };
    let original: String = source[part.opening + 1..part.end - 1].iter().collect();
    let lines: Vec<&str> = original.split('\n').collect();
    let clean_body: String = part.body().iter().collect();
    if clean_body.split('\n').count() != lines.len() {
        return vec![];
    }
    let mut output = Vec::new();
    for k in 0..lines.len().saturating_sub(1) {
        let t = lines[k].trim();
        let Some(rest) = t.strip_prefix("u8 ").or_else(|| t.strip_prefix("unsigned char ")) else { continue };
        let Some((local, _)) = rest.split_once(" = ") else { continue };
        if !is_ident(local) || !rest.ends_with(';') || defines_mention(&defines, local) {
            continue;
        }
        let Some((compared, constant)) = compare(lines[k + 1]) else { continue };
        if compared != local {
            continue;
        }
        let base = indent(lines[k + 1]);
        let Some(close) = (k + 2..lines.len()).find(|&j| indent(lines[j]) <= base && !lines[j].trim().is_empty()) else { continue };
        if !lines[close].trim().starts_with('}') {
            continue;
        }
        let prefix = &lines[k][..indent(lines[k])];
        let widened = format!("{prefix}s32 {}", &t[t.find(local).unwrap_or(0)..]);
        let narrowed = format!("{}if ((u8){local} == {constant}) {{", &lines[k + 1][..base]);
        let store_suffix = format!(" = {local};");
        let stores: Vec<usize> = (k + 2..close).filter(|&j| lines[j].trim_end().ends_with(&store_suffix)).collect();
        let render = |constant_stores: bool| -> Vec<char> {
            let mut all: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
            all[k] = widened.clone();
            all[k + 1] = narrowed.clone();
            if constant_stores {
                for &j in &stores {
                    let line = lines[j].trim_end();
                    all[j] = format!("{} = {constant};", &line[..line.len() - store_suffix.len()]);
                }
            }
            let mut child: Vec<char> = source[..part.opening + 1].to_vec();
            child.extend(all.join("\n").chars());
            child.extend(source[part.end - 1..].iter());
            child
        };
        if !stores.is_empty() {
            output.push((cs(FAMILY), render(true)));
        }
        output.push((cs(FAMILY), render(false)));
    }
    output
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_local_compare_widen.variants" if args.len() == 2 => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void f(u8 *p) {\n    do {\n        u8 ch = *p;\n        if ((ch & 0xFF) == '.') {\n            *p++ = 'A';\n            *p = ch;\n            break;\n        }\n        if ((u32)(ch - 'a') < 26U) *p = ch - 32;\n        ++p;\n    } while (*p != 0);\n}\n";

    fn texts(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).iter().map(|(_, c)| c.iter().collect()).collect()
    }

    #[test]
    fn widens_the_local_and_stores_the_compared_constant() {
        let out = texts(SOURCE);
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("        s32 ch = *p;\n        if ((u8)ch == '.') {\n            *p++ = 'A';\n            *p = '.';\n"), "{}", out[0]);
        assert!(out[0].contains("*p = ch - 32;"));
        assert!(out[1].contains("            *p = ch;\n"));
    }

    #[test]
    fn tolerates_defines_but_not_one_naming_the_local() {
        assert_eq!(texts(&SOURCE.replace("    do {\n", "#define sp10 p\n    do {\n")).len(), 2);
        assert!(texts(&SOURCE.replace("    do {\n", "#define sp10 ch\n    do {\n")).is_empty());
    }

    #[test]
    fn declines_a_compare_of_another_local() {
        assert!(texts(&SOURCE.replace("if ((ch & 0xFF) == '.')", "if ((c2 & 0xFF) == '.')")).is_empty());
    }
}
