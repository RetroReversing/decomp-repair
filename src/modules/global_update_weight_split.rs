//! A global's update `G += x;` (alone or in a `do { } while (0);` fence) split into its load, add and store with the
//! load and the store each inside their own one-shot scopes, several depths deep:
//! `do { { s32 old, add, sum; do { do { old = G; } while (0); } while (0); add = x; sum = old + add; do { G = sum; } while (0); } } while (0);`.
//!
//! GCC 2.x local-alloc ranks a block's pseudos by references weighted by loop depth (flow.c adds the loop depth per
//! reference; a `do { } while (0);` is a loop that emits nothing) over their lifetimes. A `lui`/`lw`/`addu`/`sw`
//! update of one global gives four short pseudos whose order decides `$v0`/`$v1`/`$a0`, and the `%hi` pseudo (three
//! references, the longest life) loses to the others unless its references weigh more. Weighting the whole
//! statement weighs every pseudo alike (`statement_weight_scope`); only the split weighs the `%hi` pseudo's load and
//! store apart from the added value. A 1006-instruction asset loader (SN64 GCC 2.8.1) went 25 -> 0 with the load four
//! deep and the store two deep (`lui $v0; lw $v1; lw $a0; addu $v1; sw $v1`); every whole-statement depth left it at 25.
use super::integer_repair_support::view;
use super::pattern_repairs::{finditer, group, re_m};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "global_update_weight_split";
const MAX_UPDATES: usize = 8;
/// (load depth, store depth): the measured pair first.
const DEPTHS: &[(usize, usize)] = &[(4, 2), (3, 4), (2, 1), (1, 0), (0, 1), (2, 0), (0, 2), (1, 1), (3, 0), (0, 3), (2, 2), (4, 0)];

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 173,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn is_ident(word: &str) -> bool {
    let mut chars = word.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn is_operand(word: &str) -> bool {
    is_ident(word) || (!word.is_empty() && word.chars().all(|c| c.is_ascii_hexdigit() || c == 'x' || c == 'X'))
}

/// `(global, operand, fenced)` of `G += x;` or `do { G += x; } while (0);`.
fn update(line: &str) -> Option<(String, String, bool)> {
    let mut t = line.trim();
    let mut fenced = false;
    if let Some(inner) = t.strip_prefix("do {").and_then(|r| r.strip_suffix("} while (0);")) {
        t = inner.trim();
        fenced = true;
    }
    let text = t.strip_suffix(';')?;
    let (left, right) = text.split_once("+=")?;
    let (left, right) = (left.trim(), right.trim());
    if !is_ident(left) || !is_operand(right) || right.contains(';') {
        return None;
    }
    Some((left.to_string(), right.to_string(), fenced))
}

fn declared(body: &str, name: &str) -> bool {
    body.split(';').any(|statement| {
        let words: Vec<&str> = statement.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).filter(|w| !w.is_empty()).collect();
        matches!(words.first(), Some(w) if matches!(*w, "s8" | "u8" | "s16" | "u16" | "s32" | "u32" | "int" | "f32" | "f64" | "char" | "short" | "long" | "unsigned" | "signed"))
            && words.contains(&name)
    })
}

/// Whether `name` is a float, or a pointer whose step counts more than bytes: `s32 sum = old + add` does not scale.
/// m2c's `void *` and `M2C_UNK *` steps are byte counts, as a `u8 *`'s are.
fn not_a_word_global(source: &[char], name: &str) -> bool {
    let kind = r"((?:(?:extern|static|volatile|unsigned|signed|struct)\s+)*[A-Za-z_]\w*[\s*]+)";
    let declared = re_m(&format!(r"(?:^|[;{{(,])[ \t]*{kind}{name}\s*(?=[\[;,)=])"));
    finditer(&declared, source, 0, source.len()).iter().any(|m| {
        let kind: String = group(source, m, 1).iter().collect();
        let words: Vec<&str> = kind.split(|c: char| c.is_whitespace() || c == '*').filter(|w| !w.is_empty()).collect();
        if words.first().is_some_and(|w| matches!(*w, "return" | "goto" | "else" | "case")) {
            return false;
        }
        let stars = kind.matches('*').count();
        let bytes = stars == 1 && words.last().is_some_and(|w| matches!(*w, "void" | "M2C_UNK" | "u8" | "s8" | "char"));
        stars > 0 && !bytes || words.iter().any(|w| matches!(*w, "f32" | "f64" | "float" | "double"))
    })
}

fn wrap(statement: &str, deep: usize) -> String {
    format!("{}{}{}", "do { ".repeat(deep), statement, " } while (0);".repeat(deep))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body: String = part.body().iter().collect();
    let original: String = source[part.opening + 1..part.end - 1].iter().collect();
    let lines: Vec<&str> = original.split('\n').collect();
    let clean: Vec<&str> = body.split('\n').collect();
    if lines.len() != clean.len() || ["old", "add", "sum"].iter().any(|w| declared(&body, w)) {
        return vec![];
    }
    let mut output = Vec::new();
    let mut found = 0;
    for (k, line) in clean.iter().enumerate() {
        let Some((global, operand, fenced)) = update(line) else { continue };
        // the operand may be a local; only a float or a pointer there changes the sum
        let float = re_m(&format!(r"\b(?:f32|f64|float|double)\s+{operand}\b"));
        if declared(&body, &global) || not_a_word_global(source, &global) || float.search(source, 0).is_some() {
            continue; // a local's update is not a global's lui/lw/sw
        }
        found += 1;
        if found > MAX_UPDATES {
            break;
        }
        let indent: String = lines[k].chars().take_while(|c| c.is_whitespace()).collect();
        for &(load, store) in DEPTHS {
            let inner = format!(
                "{{ s32 old, add, sum; {}add = {operand};sum = old + add;{} }}",
                wrap(&format!("old = {global};"), load),
                wrap(&format!("{global} = sum;"), store)
            );
            let text = if fenced { format!("{indent}do {{ {inner} }} while (0);") } else { format!("{indent}{inner}") };
            let mut all: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
            all[k] = text;
            let mut child: Vec<char> = source[..part.opening + 1].to_vec();
            child.extend(all.join("\n").chars());
            child.extend(source[part.end - 1..].iter());
            output.push((cs(FAMILY), child));
        }
    }
    output
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "global_update_weight_split.variants" if args.len() == 2 => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void f(s32 n) {\n    s32 size;\n    size = g(n);\n    do { D_8006DFFC += size; } while (0);\n    size += 4;\n    h(size);\n}\n";

    #[test]
    fn splits_a_fenced_global_update_load_and_store_weighted_apart() {
        let texts: Vec<String> = variants(&cs(SOURCE), &cs("f")).iter().map(|(_, c)| c.iter().collect()).collect();
        assert_eq!(texts.len(), DEPTHS.len(), "{}", texts.join("\n--\n"));
        assert!(texts[0].contains(
            "    do { { s32 old, add, sum; do { do { do { do { old = D_8006DFFC; } while (0); } while (0); } while (0); } while (0);add = size;sum = old + add;do { do { D_8006DFFC = sum; } while (0); } while (0); } } while (0);\n"
        ), "{}", texts[0]);
        // the local's own update is left alone
        assert!(texts.iter().all(|t| t.contains("    size += 4;\n")));
    }

    #[test]
    fn a_pointer_or_a_float_is_not_summed_as_a_word() {
        for declaration in ["    s32 *D_8006DFFC;\n    s32 size;\n", "    s32 size;\n    void **D_8006DFFC;\n"] {
            let source = SOURCE.replace("    s32 size;\n", declaration);
            assert!(variants(&cs(&source), &cs("f")).is_empty(), "{source}");
        }
        for outside in ["extern f32 D_8006DFFC;\n", "extern s32 *D_8006DFFC;\n"] {
            assert!(variants(&cs(&format!("{outside}{SOURCE}")), &cs("f")).is_empty(), "{outside}");
        }
        for outside in ["extern s32 D_8006DFFC;\n", "extern u8 *D_8006DFFC;\n", "extern void *D_8006DFFC;\n"] {
            assert!(!variants(&cs(&format!("{outside}{SOURCE}")), &cs("f")).is_empty(), "{outside}");
        }
    }

    #[test]
    fn plain_update_keeps_no_fence_and_locals_are_declined() {
        let plain = SOURCE.replace("do { D_8006DFFC += size; } while (0);", "D_8006DFFC += size;");
        let texts: Vec<String> = variants(&cs(&plain), &cs("f")).iter().map(|(_, c)| c.iter().collect()).collect();
        assert!(texts[0].contains("    { s32 old, add, sum; do { do { do { do { old = D_8006DFFC;"), "{}", texts[0]);
        let local = "void f(s32 n) {\n    s32 t;\n    t = n;\n    t += n;\n    h(t);\n}\n";
        assert!(variants(&cs(local), &cs("f")).is_empty());
    }
}
