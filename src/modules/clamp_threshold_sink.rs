//! Share a comparison between the arms of a signed halfword clamp.
//! The only added read is on the nonnegative path, where no code writes
//! the nonvolatile pointee between the original load and the comparison.

use super::csource::blank;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, re, re_m, span, Edit};
use super::target_call_arity_repairs::instructions;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

const FAMILY: &str = "clamp_threshold_sink";
const SIGNED_SHORT: &str = r"(?:s16|(?:signed\s+)?short(?:\s+int)?)";
const LITERAL: &str = r"(?:0[xX][0-9a-fA-F]+|[1-9][0-9]*|0)";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "asm", "header"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn string(text: &[char]) -> String {
    text.iter().collect()
}

fn number(text: &[char]) -> Option<i16> {
    let text = string(text);
    text.strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))
        .map_or_else(
            || text.parse().ok(),
            |hex| i16::from_str_radix(hex, 16).ok(),
        )
}

fn evidence(asm: &[char]) -> Vec<(i16, i16)> {
    let rows = instructions(asm);
    let access = re(&format!(r"^(\$\w+),\s*({LITERAL})?\((\$\w+)\)$"));
    let branch = re(r"^(\$\w+),\s*\S+$");
    let comparison = re(&format!(r"^(\$\w+),\s*(\$\w+),\s*({LITERAL})$"));
    let materialize = re(&format!(r"^(\$\w+),\s*\$zero,\s*({LITERAL})$"));

    let mut pairs = vec![];
    for (index, site) in rows.windows(7).enumerate() {
        if site[0].0 != "lh"
            || !matches!(site[1].0.as_str(), "bgez" | "bgezl")
            || !site[2..6]
                .iter()
                .map(|(op, _)| op.as_str())
                .eq(["slti", "addiu", "sh", "lh"])
        {
            continue;
        }
        let Some(last) = (if site[6].0 == "j" {
            rows.get(index + 7)
        } else {
            Some(&site[6])
        }) else {
            continue;
        };
        if last.0 != "slti" {
            continue;
        }
        let [load, test, cmp, set, store, reload, _] =
            std::array::from_fn(|i| site[i].1.as_slice());
        let tail = &last.1;
        let (Some(l), Some(t), Some(c), Some(s), Some(w), Some(r), Some(end)) = (
            access.match_at(load, 0),
            branch.match_at(test, 0),
            comparison.match_at(cmp, 0),
            materialize.match_at(set, 0),
            access.match_at(store, 0),
            access.match_at(reload, 0),
            comparison.match_at(tail, 0),
        ) else {
            continue;
        };
        let offset = |text: &[char], m: &[Option<usize>]| {
            if m[4].is_none() {
                Some(0)
            } else {
                number(group(text, m, 2))
            }
        };
        if offset(load, &l) != Some(0)
            || offset(store, &w) != Some(0)
            || offset(reload, &r) != Some(0)
            || group(load, &l, 3) != group(store, &w, 3)
            || group(load, &l, 3) != group(reload, &r, 3)
            || group(load, &l, 1) != group(test, &t, 1)
            || group(load, &l, 1) != group(cmp, &c, 2)
            || group(cmp, &c, 1) != group(tail, &end, 1)
            || group(set, &s, 1) != group(store, &w, 1)
            || group(reload, &r, 1) != group(tail, &end, 2)
        {
            continue;
        }
        if let (Some(value), Some(limit)) = (number(group(set, &s, 2)), number(group(cmp, &c, 3))) {
            if number(group(tail, &end, 3)) == Some(limit) {
                pairs.push((value, limit));
            }
        }
    }
    pairs
}

fn branch_pattern(negative: bool) -> crate::pyre::Regex {
    let snapshot_test =
        format!(r"(?P<result>{IDENT})\s*=\s*(?P=saved)\s*<\s*(?P<limit>{LITERAL})\s*;");
    let updated_test = r"(?P=result)\s*=\s*\*\s*(?P=ptr)\s*<\s*(?P=limit)\s*;";
    let store = format!(r"\*\s*(?P=ptr)\s*=\s*(?P<value>{LITERAL})\s*;");
    let branches = if negative {
        let test =
            format!(r"(?P<result>{IDENT})\s*=\s*\*\s*(?P=ptr)\s*<\s*(?P<limit>{LITERAL})\s*;");
        format!(
            r"<\s*0\s*\)(?P<gap>\s*)\{{\s*{store}\s*{test}\s*\}}\s*else\s*\{{\s*(?P=result)\s*=\s*(?P=saved)\s*<\s*(?P=limit)\s*;\s*\}}"
        )
    } else {
        format!(
            r">=\s*0\s*\)(?P<gap>\s*)\{{\s*{snapshot_test}\s*\}}\s*else\s*\{{\s*{store}\s*{updated_test}\s*\}}"
        )
    };
    re_m(&format!(
        r"^(?P<pad>[ \t]*)(?P<saved>{IDENT})\s*=\s*\*\s*(?P<ptr>{IDENT})\s*;\s*if\s*\(\s*(?P=saved)\s*{branches}"
    ))
}

fn macros_touch(context: &[char], names: &str) -> bool {
    let directives = re_m(r"^[ \t]*#[^\n]*");
    let forbidden = re(&format!(r"\b(?:{names}|s16|short)\b|##|\\[ \t]*$"));
    directives
        .find_all(context)
        .iter()
        .any(|d| forbidden.search(group(context, d, 0), 0).is_some())
}

pub fn variants(
    source: &[char],
    name: &[char],
    asm: &[char],
    header: &[char],
) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body = part.body();
    if re(r"\b(?:volatile|_Atomic|asm|__asm|__asm__|typedef)\b")
        .search(body, 0)
        .is_some()
    {
        return vec![];
    }
    let witnesses = evidence(asm);
    if witnesses.is_empty() {
        return vec![];
    }

    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(&part.clean);
    let typed_alias = re(r"\btypedef\b[^;]+\bs16\s*;");
    let signed_alias = re(r"^typedef\s+(?:signed\s+)?short(?:\s+int)?\s+s16\s*;$");
    let aliases = typed_alias.find_all(&context);
    let s16_is_signed_short = !aliases.is_empty()
        && aliases
            .iter()
            .all(|m| signed_alias.match_at(group(&context, m, 0), 0).is_some());
    let prefix = &part.clean[..part.opening];
    let definition = re(&format!(
        r"\b{}\s*\(([^();{{}}]*)\)\s*\Z",
        string(&super::escape(name))
    ));
    let Some(head) = definition.search(prefix, 0) else {
        return vec![];
    };
    let parameters = group(prefix, &head, 1);
    let mut sites = vec![];
    for negative in [false, true] {
        let pattern = branch_pattern(negative);
        for m in pattern.find_all(body) {
            let get = |key| group(body, &m, pattern.names[key]);
            let (start, end) = span(&m, 0);
            let (Some(value), Some(limit)) = (number(get("value")), number(get("limit"))) else {
                continue;
            };
            let previous = body[..start].iter().rfind(|c| !c.is_whitespace());
            if !matches!(previous, None | Some(';' | '}' | '{'))
                || !witnesses.contains(&(value, limit))
            {
                continue;
            }
            let (saved, ptr, result) = (
                string(get("saved")),
                string(get("ptr")),
                string(get("result")),
            );
            if saved == ptr || saved == result || ptr == result {
                continue;
            }
            let parameter = re(&format!(r"^\s*({SIGNED_SHORT})\s*\*\s*{ptr}\s*$"));
            let kind = parameters
                .split(|&c| c == ',')
                .find_map(|p| parameter.match_at(p, 0).map(|hit| group(p, &hit, 1)));
            let Some(kind) = kind else { continue };
            let declaration = re_m(&format!(r"^[ \t]*({SIGNED_SHORT})\s+{saved}\s*;"));
            let Some(decl) = declaration.search(&body[..start], 0) else {
                continue;
            };
            let (decl_at, _) = span(&decl, 0);
            let local_type = group(body, &decl, 1);
            let pointer_shadow = re(&format!(
                r"\b({IDENT})\s*(?:\(\s*)*\*+(?:\s*(?:const|restrict))*\s*{ptr}\b"
            ));
            let mentions = re(&format!(r"\b{saved}\b"));
            let offset = part.opening + 1;
            if body[..decl_at].contains(&'{')
                || [kind, local_type]
                    .iter()
                    .any(|ty| **ty == cs("s16") && !s16_is_signed_short)
                || pointer_shadow.find_all(body).iter().any(|m| {
                    !matches!(
                        string(group(body, m, 1)).as_str(),
                        "if" | "while" | "for" | "switch" | "return" | "sizeof"
                    )
                })
                || macros_touch(&context, &format!("{saved}|{ptr}|{result}"))
                || mentions.find_all(body).len() != 4
                || re(r"/[*/]")
                    .search(&source[offset + start..offset + end], 0)
                    .is_some()
            {
                continue;
            }
            let (pad, gap) = (string(get("pad")), string(get("gap")));
            let (value, limit) = (string(get("value")), string(get("limit")));
            let replacement = format!(
                "{pad}if (*{ptr} < 0){gap}{{\n{pad}    *{ptr} = {value};\n{pad}}}\n{pad}{result} = *{ptr} < {limit};"
            );
            sites.push((offset + start, offset + end, cs(&replacement)));
        }
    }
    sites.sort_by_key(|site| site.0);
    sites.truncate(4);
    let candidate = |edits: &[Edit]| (cs(FAMILY), edit(source, edits));
    let mut out = vec![];
    if sites.len() > 1 {
        out.push(candidate(&sites));
    }
    out.extend(
        sites
            .iter()
            .map(|site| candidate(std::slice::from_ref(site))),
    );
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "clamp_threshold_sink.variants" if a.len() == 4 => Some(list(
            &variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])),
            |(family, child)| tuple(&[s(family), s(child)]),
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = r#"
void f(s16 *p, int mode) {
    int keep;
    s16 first;
    s16 second;
    if (mode) {
        first = *p;
        if (first >= 0) {
            keep = first < 2;
        } else {
            *p = 1;
            keep = *p < 2;
        }
    } else {
        second = *p;
        if (second < 0) {
            *p = 3;
            keep = *p < 4;
        } else {
            keep = second < 4;
        }
    }
    if (!keep) {
        *p = 0;
    }
}
"#;

    const ASM: &str = r#"
    lh $t0, ($a0)
    bgezl $t0, .Ljoin
    slti $v0, $t0, 0x2
    addiu $t1, $zero, 1
    sh $t1, 0($a0)
    lh $t0, 0x0($a0)
    j .Ljoin
    slti $v0, $t0, 2
    lh $t0, 0($a0)
    bgez $t0, .Ljoin
    slti $v0, $t0, 4
    addiu $t1, $zero, 0x3
    sh $t1, ($a0)
    lh $t0, ($a0)
    slti $v0, $t0, 0x4
"#;

    const HEADER: &str = "typedef signed short s16;\n";

    fn options(source: &str, assembly: &str, header: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &cs(assembly), &cs(header))
            .into_iter()
            .map(|(_, text)| string(&text))
            .collect()
    }

    #[test]
    fn shares_both_thresholds_without_moving_the_final_update() {
        let out = options(SOURCE, ASM, HEADER);
        assert_eq!(out.len(), 3);
        assert!(out[0]
            .contains("if (*p < 0) {\n            *p = 1;\n        }\n        keep = *p < 2;"));
        assert!(out[0]
            .contains("if (*p < 0) {\n            *p = 3;\n        }\n        keep = *p < 4;"));
        assert!(out[0].contains("if (!keep) {\n        *p = 0;"));
        assert!(out[1].contains("if (second < 0)"));
        assert!(out[2].contains("if (first >= 0)"));
    }

    #[test]
    fn rejects_volatile_or_shadowed_storage_and_nonlocal_snapshot_uses() {
        for source in [
            SOURCE.replace("s16 *p", "volatile s16 *p"),
            SOURCE.replace("    int keep;", "    volatile int keep;"),
            SOURCE
                .replace(
                    "        first = *p;",
                    "        long *const p = other;\n        first = *p;",
                )
                .replace(
                    "        second = *p;",
                    "        long *const p = other;\n        second = *p;",
                ),
            SOURCE.replace(
                "    if (mode)",
                "    remember(&first, &second);\n    if (mode)",
            ),
        ] {
            assert!(options(&source, ASM, HEADER).is_empty());
        }
        assert!(options(SOURCE, ASM, "typedef volatile signed short s16;\n").is_empty());
        assert!(options(SOURCE, ASM, "typedef unsigned short s16;\n").is_empty());
        assert!(options(
            SOURCE,
            ASM,
            "#define p address\ntypedef signed short s16;\n"
        )
        .is_empty());
    }

    #[test]
    fn needs_same_cell_same_threshold_and_a_matching_target() {
        let wrong_reload = ASM.replace("lh $t0, 0x0($a0)", "lh $t0, 4($a0)");
        let wrong_threshold = SOURCE.replace("keep = *p < 4;", "keep = *p < 5;");
        let wrong_cell = SOURCE.replace("*p = 1;", "*other = 1;");
        assert_eq!(options(SOURCE, &wrong_reload, HEADER).len(), 1);
        assert_eq!(options(&wrong_threshold, ASM, HEADER).len(), 1);
        assert_eq!(options(&wrong_cell, ASM, HEADER).len(), 1);
        assert!(options(SOURCE, "", HEADER).is_empty());
    }
}
