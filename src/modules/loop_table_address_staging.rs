//! Stage a read-only wrapping loop's limit before its table base, and inline
//! a single-use scaled index when the target adds the scaled value first.

use super::csource::blank;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{group, re, re_m, span};
use super::target_call_arity_repairs::instructions;
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

type Text = Vec<char>;
type Candidate = (Text, Text);

const CACHE: &str = "wrapping_loop_limit_snapshot";
const INLINE: &str = "scaled_table_offset_inline";
const BOTH: &str = "wrapping_loop_table_address";
const SIGNED_WORD: &str = r"(?:s32|int|signed\s+int)";
const SCALE: &str = r"(?:2|4|8|0[xX][248])";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "loop_table_address_staging",
    families: &[CACHE, INLINE, BOTH],
    needs: &["source", "name", "asm", "header"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn string(s: &[char]) -> String {
    s.iter().collect()
}

fn declared_as(text: &[char], name: &str, ty: &str) -> bool {
    re_m(&format!(r"^[ \t]*{ty}[ \t]*{name}[ \t]*;"))
        .search(text, 0)
        .is_some()
}

fn read_only(body: &[char], parameters: &[char], declarations: &[char]) -> bool {
    let stripped = super::wave3_m_util::sub(
        &re(r"\(\s*(?:s32|s8|char|void)\s*\*?\s*\)\s*(?=\()"),
        &[],
        body,
        0,
    );
    if re(r"\b(?:volatile|asm|__asm|__asm__|goto|static)\b|(?<!&)&(?!&)|\+\+|--|\)\s*\(")
        .search(&stripped, 0)
        .is_some()
    {
        return false;
    }
    let calls = re(&format!(r"\b({IDENT})\s*\("));
    if calls.find_all(body).iter().any(|m| {
        !matches!(
            string(group(body, m, 1)).as_str(),
            "for" | "if" | "return" | "M2C_FIELD"
        )
    }) {
        return false;
    }
    let decl = re(&format!(
        r"\b(?:{SIGNED_WORD}|void\s*\*|char\s*\*)\s*({IDENT})\s*(?:;|,|$)"
    ));
    let locals: BTreeSet<_> = [parameters, declarations]
        .iter()
        .flat_map(|text| {
            decl.find_all(text)
                .into_iter()
                .map(|m| string(group(text, &m, 1)))
        })
        .collect();
    let assignment = re(r"(?<![=!<>])(?:<<|>>|[-+*/%&|^])?=(?!=)");
    let local_store = re(&format!(
        r"(?:^|\n)[ \t]*({IDENT})[ \t]*(?:<<|>>|[-+*/%&|^])?$"
    ));
    assignment.find_all(body).iter().all(|m| {
        let prefix = &body[..span(m, 0).0];
        let line = &prefix[prefix.iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1)..];
        local_store
            .search(line, 0)
            .is_some_and(|store| locals.contains(&string(group(line, &store, 1))))
    })
}

fn standard_field_macro(context: &[char]) -> bool {
    let definitions = re_m(r"^[ \t]*#[ \t]*define[ \t]+M2C_FIELD\b[^\n]*");
    let definitions = definitions.find_all(context);
    !definitions.is_empty()
        && definitions.iter().all(|m| {
            let (a, b) = span(m, 0);
            context[a..b]
                .iter()
                .copied()
                .filter(|c| !c.is_whitespace())
                .eq(
                    "#defineM2C_FIELD(expr,type_ptr,offset)(*(type_ptr)((s8*)(expr)+(offset)))"
                        .chars(),
                )
        })
}

fn unknown_macro_in_body(context: &[char], body: &[char]) -> bool {
    let macros = re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+({IDENT})"));
    let tokens = re(IDENT).find_all(body);
    macros.find_all(context).iter().any(|m| {
        let name = group(context, m, 1);
        name != cs("M2C_FIELD") && tokens.iter().any(|t| group(body, t, 0) == name)
    })
}

fn snapshot(part: &View, name: &[char], rows: &[(String, Text)], context: &[char]) -> Option<Text> {
    let clean = &part.clean;
    let head = re(&format!(
        r"\b{}\s*\(([^(){{}};]*)\)\s*$",
        string(&super::escape(name))
    ));
    let parameters = group(clean, &head.search(&clean[..part.opening], 0)?, 1);
    let body = part.body();
    let entry = re_m(&format!(
        r"^([ \t]*)({IDENT})[ \t]*=[ \t]*({IDENT});\s+({IDENT})\s*\+=\s*1;\s+for\s*\(\s*;\s*;\s*\)\s*\{{\s*if\s*\(\s*\4\s*>=\s*({IDENT})\s*\)\s*\{{\s*\4\s*=\s*0;\s*\}}"
    ));
    let m = entry.search(body, 0)?;
    let base_local = string(group(body, &m, 2));
    let base = string(group(body, &m, 3));
    let index = string(group(body, &m, 4));
    let limit = string(group(body, &m, 5));
    let (start, _) = span(&m, 0);
    let prelude = &body[..start];
    if !matches!(
        prelude.iter().rfind(|c| !c.is_whitespace()),
        Some(';' | '}' | '{')
    ) {
        return None;
    }
    let decls = re(&format!(
        r"^(?:\s*(?:{SIGNED_WORD}\s+|(?:char|void)\s*\*\s*){IDENT}\s*;)+"
    ));
    let (_, declaration_end) = span(&decls.match_at(prelude, 0)?, 0);
    let local = format!("{limit}_bound");
    let global = re_m(&format!(
        r"^[ \t]*extern[ \t]+{SIGNED_WORD}[ \t]+{limit}[ \t]*;"
    ));
    let base_decl = re_m(&format!(
        r"^[ \t]*extern[ \t]+char[ \t]+{base}[ \t]*\[[ \t]*\][ \t]*;"
    ));
    if !declared_as(&prelude[..declaration_end], &base_local, r"char\s*\*")
        || !re(&format!(r"\b{SIGNED_WORD}\s+{index}\b"))
            .search(parameters, 0)
            .is_some()
        || !global.search(context, 0).is_some()
        || !base_decl.search(context, 0).is_some()
        || re(&format!(r"\b{local}\b")).search(context, 0).is_some()
        || re(&format!(r"\b{limit}\b")).find_all(body).len() != 1
        || !read_only(body, parameters, &prelude[..declaration_end])
        || !preheader_witness(rows, &base, &limit)
    {
        return None;
    }
    let indent = string(group(body, &m, 1));
    let pos = part.opening + 1;
    let (lo, hi) = span(&m, 5);
    Some(edit(
        &part.source,
        &[
            (
                pos + declaration_end,
                pos + declaration_end,
                cs(&format!("\n{indent}s32 {local};")),
            ),
            (
                pos + start,
                pos + start,
                cs(&format!("{indent}{local} = {limit};\n")),
            ),
            (pos + lo, pos + hi, cs(&local)),
        ],
    ))
}

fn preheader_witness(rows: &[(String, Text)], base: &str, limit: &str) -> bool {
    let reg = r"(\$\w+)";
    let limit_hi = re(&format!(r"^{reg},\s*%hi\({limit}\)$"));
    let limit_lo = re(&format!(r"^{reg},\s*%lo\({limit}\)\({reg}\)$"));
    let base_hi = re(&format!(r"^{reg},\s*%hi\({base}\)$"));
    let base_lo = re(&format!(r"^{reg},\s*{reg},\s*%lo\({base}\)$"));
    let increment = re(&format!(r"^{reg},\s*{reg},\s*(?:1|0x1)$"));
    let comparison = re(&format!(r"^{reg},\s*{reg},\s*{reg}$"));
    rows.iter()
        .take(16)
        .collect::<Vec<_>>()
        .windows(6)
        .any(|w| {
            if !w
                .iter()
                .map(|(op, _)| op.as_str())
                .eq(["lui", "lw", "lui", "addiu", "addiu", "slt"])
            {
                return false;
            }
            let [a, b, c, d, e, f] = std::array::from_fn(|i| w[i].1.as_slice());
            let (Some(hi), Some(lo), Some(table_hi), Some(table_lo), Some(step), Some(test)) = (
                limit_hi.match_at(a, 0),
                limit_lo.match_at(b, 0),
                base_hi.match_at(c, 0),
                base_lo.match_at(d, 0),
                increment.match_at(e, 0),
                comparison.match_at(f, 0),
            ) else {
                return false;
            };
            group(a, &hi, 1) == group(b, &lo, 2)
                && group(c, &table_hi, 1) == group(d, &table_lo, 2)
                && group(e, &step, 1) == group(e, &step, 2)
                && group(e, &step, 1) == group(f, &test, 2)
                && group(b, &lo, 1) == group(f, &test, 3)
        })
}

fn inline_offset(part: &View, rows: &[(String, Text)]) -> Option<Text> {
    let body = part.body();
    let pattern = re_m(&format!(
        r"^[ \t]*({IDENT})\s*=\s*({IDENT})[ \t]*\*[ \t]*({SCALE});[ \t]*\n[ \t]*{IDENT}\s*=\s*M2C_FIELD\(\s*\*\s*\(s32\s*\*\)\s*\(\s*(\1)\s*\+\s*({IDENT})\s*\)"
    ));
    for m in pattern.find_all(body) {
        let offset = string(group(body, &m, 1));
        let index = string(group(body, &m, 2));
        let scale = string(group(body, &m, 3));
        let base = string(group(body, &m, 5));
        let decl = re_m(&format!(r"^[ \t]*{SIGNED_WORD}[ \t]+{offset};[ \t]*\n"));
        let Some(d) = decl.search(body, 0) else {
            continue;
        };
        let (start, _) = span(&m, 0);
        let (d0, d1) = span(&d, 0);
        let before_declaration = &body[..d0];
        let init = re_m(&format!(r"^[ \t]*{base}\s*=\s*({IDENT});"));
        let Some(base_init) = init.search(body, 0) else {
            continue;
        };
        let symbol = string(group(body, &base_init, 1));
        let header = &part.clean[..part.opening];
        let index_decl = re(&format!(r"\b{SIGNED_WORD}\s+{index}\s*[,)]"));
        if before_declaration.contains(&'{')
            || !matches!(
                body[..start].iter().rfind(|c| !c.is_whitespace()),
                Some(';' | '}' | '{')
            )
            || d1 >= start
            || re(&format!(r"\b{offset}\b")).find_all(body).len() != 3
            || !index_decl.search(header, 0).is_some()
            || !declared_as(&body[..start], &base, r"char\s*\*")
            || !offset_witness(rows, &symbol, &scale)
        {
            continue;
        }
        let (lo, hi) = span(&m, 4);
        let stop = body[start..].iter().position(|&c| c == '\n')? + start + 1;
        let pos = part.opening + 1;
        return Some(edit(
            &part.source,
            &[
                (pos + d0, pos + d1, vec![]),
                (pos + start, pos + stop, vec![]),
                (pos + lo, pos + hi, cs(&format!("{index} * {scale}"))),
            ],
        ));
    }
    None
}

fn offset_witness(rows: &[(String, Text)], symbol: &str, scale: &str) -> bool {
    let Some(shift) = scale.chars().last().and_then(|c| match c {
        '2' => Some('1'),
        '4' => Some('2'),
        '8' => Some('3'),
        _ => None,
    }) else {
        return false;
    };
    let base = re(&format!(r"^(\$\w+),\s*\$\w+,\s*%lo\({symbol}\)$"));
    let scale = re(&format!(r"^(\$\w+),\s*\$\w+,\s*(?:{shift}|0x{shift})$"));
    let add = re(r"^(\$\w+),\s*(\$\w+),\s*(\$\w+)$");
    let load = re(r"^\$\w+,\s*(?:0|0x0)?\((\$\w+)\)$");
    let Some(table) = rows.iter().take(16).find_map(|(op, args)| {
        (op == "addiu")
            .then(|| base.match_at(args, 0))
            .flatten()
            .map(|m| group(args, &m, 1))
    }) else {
        return false;
    };
    rows.windows(3).any(|w| {
        if !w
            .iter()
            .map(|(op, _)| op.as_str())
            .eq(["sll", "addu", "lw"])
        {
            return false;
        }
        let [a, b, c] = std::array::from_fn(|i| w[i].1.as_slice());
        let (Some(s), Some(sum), Some(read)) = (
            scale.match_at(a, 0),
            add.match_at(b, 0),
            load.match_at(c, 0),
        ) else {
            return false;
        };
        group(a, &s, 1) == group(b, &sum, 2)
            && table == group(b, &sum, 3)
            && group(b, &sum, 1) == group(c, &read, 1)
    })
}

pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Vec<Candidate> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let rows = instructions(asm);
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(&part.clean);
    if !standard_field_macro(&context) || unknown_macro_in_body(&context, part.body()) {
        return vec![];
    }
    let mut result = vec![];
    if let Some(cached) = snapshot(&part, name, &rows, &context) {
        if let Some(both) = view(&cached, name).and_then(|child| inline_offset(&child, &rows)) {
            result.push((cs(BOTH), both));
        }
        result.push((cs(CACHE), cached));
    }
    if let Some(inlined) = inline_offset(&part, &rows) {
        result.push((cs(INLINE), inlined));
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_table_address_staging.variants" if a.len() == 4 => Some(list(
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
#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
extern s32 limit;
extern char table[];

s32 f(void *obj, s32 index) {
    s32 offset;
    char *base;
    void *entry;

    base = table;
    index += 1;
    for (;;) {
        if (index >= limit) {
            index = 0;
        }
        if (index == M2C_FIELD(obj, s32 *, 4)) {
            return 1;
        }
        offset = index * 4;
        entry = M2C_FIELD(*(s32 *)(offset + base), void **, 16);
        if (M2C_FIELD(entry, s32 *, 8) == 0) {
            return 0;
        }
        index += 1;
    }
}
"#;

    const ASM: &str = r#"
    lui $v0, %hi(limit)
    lw $t1, %lo(limit)($v0)
    lui $v0, %hi(table)
    addiu $t2, $v0, %lo(table)
    addiu $a1, $a1, 1
    slt $v0, $a1, $t1
    sll $v0, $a1, 2
    addu $v0, $v0, $t2
    lw $v0, ($v0)
"#;

    fn by_family(source: &str, asm: &str) -> Vec<(String, String)> {
        variants(&cs(source), &cs("f"), &cs(asm), &[])
            .into_iter()
            .map(|(f, s)| (string(&f), string(&s)))
            .collect()
    }

    #[test]
    fn offers_each_stage_and_the_combined_child() {
        let options = by_family(SOURCE, ASM);
        assert_eq!(
            options.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(),
            [BOTH, CACHE, INLINE]
        );
        let complete = &options[0].1;
        assert!(complete.contains("limit_bound = limit;\n    base = table;"));
        assert!(complete.contains("if (index >= limit_bound)"));
        assert!(complete.contains("*(s32 *)(index * 4 + base)"));
        assert!(!complete.contains("    s32 offset;"));
        assert!(options[1].1.contains("offset = index * 4;"));
        assert!(options[2].1.contains("if (index >= limit)"));
    }

    #[test]
    fn decisions_are_independently_gated_by_the_target() {
        let reversed = ASM.replace("$v0, $v0, $t2", "$v0, $t2, $v0");
        let mismatched = ASM.replace("$a1, $t1", "$a1, $t3");
        assert_eq!(by_family(SOURCE, &reversed)[0].0, CACHE);
        assert_eq!(by_family(SOURCE, &mismatched)[0].0, INLINE);
        assert!(by_family(SOURCE, "").is_empty());
    }

    #[test]
    fn snapshot_rejects_writable_aliases_calls_and_volatile_limits() {
        for source in [
            SOURCE.replace(
                "index += 1;\n    }",
                "M2C_FIELD(obj, s32 *, 12) = 1;\n        index += 1;\n    }",
            ),
            SOURCE.replace(
                "index += 1;\n    }",
                "worker(obj);\n        index += 1;\n    }",
            ),
            SOURCE.replace(
                "index += 1;\n    }",
                "limit = 2;\n        index += 1;\n    }",
            ),
            SOURCE.replace("extern s32 limit;", "extern volatile s32 limit;"),
        ] {
            assert!(by_family(&source, ASM).iter().all(|(f, _)| f == INLINE));
        }
        let nonstandard = SOURCE.replace("(*(type_ptr)", "(side_effect() + *(type_ptr)");
        assert!(by_family(&nonstandard, ASM).is_empty());
        let with_object_macro = format!(
            "#define SIDE_EFFECT limit++\n{}",
            SOURCE.replace(
                "index += 1;\n    }",
                "SIDE_EFFECT;\n        index += 1;\n    }"
            ),
        );
        assert!(by_family(&with_object_macro, ASM).is_empty());
        let conditional = SOURCE.replace("base = table;", "if (index)\n    base = table;");
        assert!(by_family(&conditional, ASM)
            .iter()
            .all(|(f, _)| f == INLINE));
    }

    #[test]
    fn inline_rejects_extra_uses_and_unbraced_conditionals() {
        let extra_use = SOURCE.replace("return 0;", "return offset;");
        let conditional = SOURCE.replace(
            "offset = index * 4;",
            "if (index != 0)\n        offset = index * 4;",
        );
        for source in [extra_use, conditional] {
            assert!(by_family(&source, ASM).iter().all(|(f, _)| f == CACHE));
        }
    }
}
