//! Rust-only repair: m2c's `var_a1`, read before anything assigns it, is the value that came in `$a1`: the parameter
//! `arg1` itself.
//!
//! ```text
//! s16 var_a1;                                   (gone)
//! temp = arg1 * 0x38;                           temp = arg1 * 0x38;
//! while (1) {                              ->   while (1) {
//!     var_a1 = next(var_a1);                        arg1 = (s16) next((s16) arg1);
//!     if (var_a1 != -1) ...                         if (arg1 != -1) ...
//! ```
//!
//! m2c names a register it cannot trace `var_aN`; when the first thing the function does with it is read it, the only
//! value it can hold is the argument's (a 59-instruction N64 record walker, KMC GCC 2.7.2: 125 -> 0). Two children:
//! with a narrower local, its writes and the reads of the incoming value cast to its type; and the plain rename.
//!
//! Offered when the first mention of `var_aN` after its declaration reads it, no label comes before that mention, the
//! address of neither name is taken, and `argN` is not mentioned from there on (nor in a loop that holds the mention),
//! so the parameter's own value is never wanted again.
use super::csource::splitlines;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, span, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "uninitialised_argument_register",
    families: &["uninitialised_argument_register"],
    needs: &["source", "name"],
    order: 62,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "uninitialised_argument_register";

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &str) -> String {
    escape(&cs(t)).iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end);
    let Some(end) = clean[..part.opening].iter().rposition(|&c| c == ')') else { return vec![] };
    let mut depth = 0usize;
    let Some(start) = (0..=end).rev().find(|&i| {
        depth += (clean[i] == ')') as usize;
        depth -= (clean[i] == '(') as usize;
        depth == 0
    }) else {
        return vec![];
    };
    let parameters = s(&clean[start + 1..end]);
    let decl = re_m(&format!(r"^[ \t]*((?:(?:unsigned|signed)\s+)?{IDENT})(\s*\**)\s*(var_a([0-3]))\s*;[ \t]*\n"));
    let mut out: Vec<(Text, Text)> = vec![];
    let mut all: (Vec<Edit>, Vec<Edit>) = (vec![], vec![]);
    let mut found = 0;
    for m in finditer(&decl, clean, lo, hi) {
        let (d_start, d_end) = span(&m, 0);
        let local = s(group(clean, &m, 3));
        let argument = format!("arg{}", s(group(clean, &m, 4)));
        let kind = format!("{}{}", s(group(clean, &m, 1)), s(group(clean, &m, 2))).split_whitespace().collect::<String>();
        let typed = re(&format!(r"(?:^|,)\s*([^,]*?)\b{argument}\s*(?:,|$)"));
        let Some(parameter) = typed.search(&cs(&parameters), 0) else { continue };
        let given = s(group(&cs(&parameters), &parameter, 1)).split_whitespace().collect::<String>();
        let mention = |v: &str| re(&format!(r"(?<![\w.>]){}(?!\w)", esc(v)));
        let uses: Vec<usize> = finditer(&mention(&local), clean, d_end, hi).iter().map(|m| m[0].unwrap()).collect();
        let Some(&first) = uses.first() else { continue };
        if re(&format!(r"(?&)\s*(?:{local}|{argument})(?!\w)")).search(&clean[lo..hi], 0).is_some() {
            continue;
        }
        // a label before the first mention could be reached after a later assignment
        let before = &clean[lo..first];
        if splitlines(before).iter().any(|l| re(r"^\s*(?!case\b|default\b)[A-Za-z_]\w*\s*:(?!:)").search(l, 0).is_some()) {
            continue;
        }
        // the first mention reads: not `v =`, or `v = ...v...`
        let plain = re(&format!(r"{local}\s*=(?!=)\s*"));
        let statement_end = |from: usize| (from..hi).find(|&i| clean[i] == ';').unwrap_or(hi);
        let writes: Vec<(usize, usize, usize)> = uses
            .iter()
            .filter_map(|&at| {
                let hit = plain.match_at(clean, at)?;
                let lead = clean[lo..at].iter().rposition(|&c| !c.is_whitespace()).map(|p| clean[lo + p]);
                matches!(lead, None | Some(';' | '{' | '}' | ')')).then(|| (at, hit[1].unwrap(), statement_end(at)))
            })
            .collect();
        let first_reads = match writes.first() {
            Some(&(at, rhs, stop)) if at == first => !finditer(&mention(&local), clean, rhs, stop).is_empty(),
            _ => true,
        };
        if !first_reads {
            continue;
        }
        // the parameter's own value is not wanted once the local's life starts
        if !finditer(&mention(&argument), clean, first, hi).is_empty() {
            continue;
        }
        let looped = finditer(&re(r"\b(?:for|while|do)\b"), clean, lo, first).iter().any(|l| {
            let word_end = l[1].unwrap();
            let Some(open) = (word_end..hi).find(|&i| clean[i] == '{') else { return false };
            let Some(stop) = close(clean, open, '{', '}') else { return false };
            open < first && first < stop && !finditer(&mention(&argument), clean, l[0].unwrap(), stop).is_empty()
        });
        if looped {
            continue;
        }
        let renames: Vec<Edit> = uses.iter().map(|&at| (at, at + local.len(), cs(&argument))).collect();
        let mut plain_edits = vec![(d_start, d_end, vec![])];
        plain_edits.extend(renames.iter().cloned());
        let narrow = matches!(kind.as_str(), "s8" | "u8" | "s16" | "u16" | "char" | "short") && kind != given;
        if narrow {
            let mut cast = vec![(d_start, d_end, vec![])];
            // the value that came in lasts to the end of the first statement that writes it
            let incoming_until = writes.first().map_or(hi, |w| w.2);
            for &at in &uses {
                if let Some(&(_, rhs, _)) = writes.iter().find(|w| w.0 == at) {
                    cast.push((at, at + local.len(), cs(&argument)));
                    cast.push((rhs, rhs, cs(&format!("({kind}) "))));
                } else if at < incoming_until {
                    // still the parameter's width
                    cast.push((at, at + local.len(), cs(&format!("({kind}) {argument}"))));
                } else {
                    cast.push((at, at + local.len(), cs(&argument)));
                }
            }
            all.0.extend(cast.iter().cloned());
            out.push((cs(FAMILY), edit(source, &cast)));
        } else {
            all.0.extend(plain_edits.iter().cloned());
        }
        all.1.extend(plain_edits.iter().cloned());
        out.push((cs(FAMILY), edit(source, &plain_edits)));
        found += 1;
    }
    if found > 1 {
        for edits in [all.0, all.1] {
            let text = edit(source, &edits);
            if !out.iter().any(|(_, t)| *t == text) {
                out.push((cs(FAMILY), text));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "uninitialised_argument_register.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(void *arg0, s32 arg1) {\n    s16 var_a1;\n    s32 t;\n    t = arg1 * 4;\n    while (1) {\n        var_a1 = next(var_a1);\n        if (var_a1 == -1) break;\n        g(var_a1 * t);\n    }\n}\n";

    #[test]
    fn merges_the_register_into_its_parameter() {
        let res = variants(&cs(SRC), &cs("f"));
        assert_eq!(res.len(), 2);
        let cast = s(&res[0].1);
        assert!(cast.contains("arg1 = (s16) next((s16) arg1);") && cast.contains("g(arg1 * t);") && !cast.contains("var_a1"), "{cast}");
        assert!(s(&res[1].1).contains("arg1 = next(arg1);"));
    }

    #[test]
    fn leaves_a_local_that_is_set_first_or_a_parameter_read_later() {
        for src in [
            SRC.replace("    t = arg1 * 4;\n", "    t = arg1 * 4;\n    var_a1 = 0;\n"),
            SRC.replace("g(var_a1 * t);", "g(var_a1 * arg1);"),
            SRC.replace("while (1) {\n", "while (1) {\n        h(arg1);\n"),
            SRC.replace("s32 arg1", "s32 other"),
        ] {
            assert!(variants(&cs(&src), &cs("f")).is_empty(), "{src}");
        }
    }
}
