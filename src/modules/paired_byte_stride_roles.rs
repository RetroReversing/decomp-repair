//! Keep two byte loads and their four signed stride roles, without a redundant alias or a load fence.
use super::call_lifetime_repairs::block_path;
use super::integer_repair_support::{address_taken, edit, integer, view, IDENT, NUMBER};
use super::pattern_repairs::{close, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "paired_byte_stride_roles";
pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "asm"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn target_supports(asm: &[char], first: &str, second: &str, stride: i128) -> bool {
    let assembly: String = asm.iter().collect();
    let lines = assembly
        .lines()
        .map(|line| {
            let line = line.trim();
            if line.starts_with("/*") {
                line.split_once("*/").map_or(line, |(_, body)| body.trim())
            } else {
                line
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    let lines = cs(&lines);
    let loads = re_m(&format!(
        concat!(
            r"^lui[ \t]+\$at,\s*%hi\({first}\)\n",
            r"addu[ \t]+\$at,\s*\$at,\s*(\$\w+)\n",
            r"lbu[ \t]+(\$\w+),\s*%lo\({first}\)\(\$at\)\n",
            r"lui[ \t]+\$at,\s*%hi\({second}\)\n",
            r"addu[ \t]+\$at,\s*\$at,\s*\1\n",
            r"lbu[ \t]+(\$\w+),\s*%lo\({second}\)\(\$at\)$",
        ),
        first = first,
        second = second,
    ));
    let Some(loads) = loads.search(&lines, 0) else {
        return false;
    };
    let reg = |i| {
        group(&lines, &loads, i)
            .iter()
            .collect::<String>()
            .replace('$', r"\$")
    };
    let (first_reg, second_reg) = (reg(2), reg(3));
    if first_reg == second_reg {
        return false;
    }
    let rest = &lines[span(&loads, 0).1..];
    let original_store = re_m(&format!(
        r"^sb[ \t]+{first_reg},\s*%lo\({second}\)\(\$at\)$"
    ));
    if original_store.search(rest, 0).is_none() {
        return false;
    }
    let scale_count = |reg: &str| {
        let scale = re_m(&format!(
            concat!(
                r"^addu[ \t]+(\$\w+),\s*{reg},\s*\$zero\n",
                r"sll[ \t]+(\$\w+),\s*\1,\s*({n})\n",
                r"addu[ \t]+\2,\s*\2,\s*\1\n",
                r"sll[ \t]+\2,\s*\2,\s*({n})\n",
                r"subu[ \t]+\2,\s*\2,\s*\1\n",
                r"sll[ \t]+\$\w+,\s*\2,\s*({n})$",
            ),
            reg = reg,
            n = NUMBER,
        ));
        scale
            .find_all(rest)
            .iter()
            .filter(|hit| {
                let power = |i| {
                    let bits = integer(group(rest, hit, i))?;
                    (1..=10).contains(&bits).then(|| 1_i128 << bits)
                };
                match (power(3), power(4), power(5)) {
                    (Some(a), Some(b), Some(c)) => ((a + 1) * b - 1) * c == stride,
                    _ => false,
                }
            })
            .count()
    };
    // The second byte also reaches its second scale via a branch-delay
    // copy, so the two windows need not be contiguous.
    scale_count(&first_reg) == 2 && scale_count(&second_reg) >= 1
}

fn word(name: &str) -> crate::pyre::Regex {
    re(&format!(r"\b{name}\b"))
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    if re(r"\blbu\s+\$").search(asm, 0).is_none() {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body = part.body();
    let at = part.opening + 1;
    let loads = re_m(&format!(
        concat!(
            r"^[ \t]+(?P<first>{id})\s*=\s*\*\((?P<one>{id})\s*\+\s*(?P<index>{id})\);[ \t]*\n",
            r"[ \t]+(?P<fence>do\s*\{{\s*(?P<load>(?P<second>{id})\s*=\s*\*\((?P<two>{id})\s*\+\s*(?P=index)\);)\s*\}}\s*while\s*\(0\);)[ \t]*\n",
        ),
        id = IDENT,
    ));
    let sites = loads.find_all(body);
    let [site] = sites.as_slice() else {
        return vec![];
    };
    let field = |key| group(body, site, loads.names[key]);
    let string = |key| field(key).iter().collect::<String>();
    let (first, second, one, two, index) = (
        string("first"),
        string("second"),
        string("one"),
        string("two"),
        string("index"),
    );
    if first == second
        || one == two
        || address_taken(body, field("first"))
        || address_taken(body, field("second"))
        || re(r"\b(?:goto|case|volatile)\b").search(body, 0).is_some()
    {
        return vec![];
    }
    let arrays = &part.clean[..part.opening];
    if [&one, &two].iter().any(|name| {
        re(&format!(
            r"\bextern\s+(?:u8|char|unsigned\s+char)\s+{name}\s*\[\s*\]\s*;"
        ))
        .search(arrays, 0)
        .is_none()
    }) {
        return vec![];
    }
    let (start, loads_end) = span(site, 0);
    let scope = block_path(&part, at + start);
    let Some(&opening) = scope.last() else {
        return vec![];
    };
    let Some(relative) = opening.checked_sub(at) else {
        return vec![];
    };
    let Some(end) = close(body, relative, '{', '}') else {
        return vec![];
    };
    let block = &body[loads_end..end];

    let alias = re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*{first};[ \t]*\n"));
    let aliases = alias.find_all(block);
    let [assignment] = aliases.as_slice() else {
        return vec![];
    };
    let old: String = group(block, assignment, 1).iter().collect();
    if [first.as_str(), second.as_str(), index.as_str()].contains(&old.as_str())
        || address_taken(body, group(block, assignment, 1))
        || word(&old).find_all(body).len() != 4
        || word(&old).find_all(block).len() != 3
        || re(&format!(
            r"\b(?:{first}|{second})\s*(?:=(?!=)|[+\-*/&|^]=|\+\+|--)"
        ))
        .search(block, 0)
        .is_some()
    {
        return vec![];
    }

    let (alias_start, alias_end) = span(assignment, 0);
    let alias_scope = block_path(&part, at + loads_end + alias_start);
    if word(&old).find_all(block).iter().any(|reference| {
        let pos = span(reference, 0).0;
        !(alias_start..alias_end).contains(&pos)
            && (pos < alias_end
                || !block_path(&part, at + loads_end + pos).starts_with(&alias_scope))
    }) || re(&format!(r"\*\({two}\s*\+\s*{index}\)\s*=\s*{old};"))
        .search(block, alias_end)
        .is_none()
    {
        return vec![];
    }

    let declaration = |local: &str, aliases: &str| -> Option<(usize, usize)> {
        let pattern = re_m(&format!(r"^[ \t]*({aliases})\s+{local}\s*;[ \t]*\n"));
        let decls = pattern.find_all(&body[..start]);
        let [decl] = decls.as_slice() else {
            return None;
        };
        scope
            .starts_with(&block_path(&part, at + span(decl, 0).0))
            .then(|| span(decl, 1))
    };
    if declaration(&first, "s32").is_none() || declaration(&old, "s32").is_none() {
        return vec![];
    }
    let Some(second_type) = declaration(&second, "s32|u8") else {
        return vec![];
    };
    let old_decl = re_m(&format!(r"^[ \t]*s32\s+{old}\s*;[ \t]*\n"));
    let Some(old_decl) = old_decl.search(&body[..start], 0) else {
        return vec![];
    };
    let old_decl = span(&old_decl, 0);

    let carrier = format!(r"(?:{first}|{second}|{old})");
    let plain = re_m(&format!(
        r"^(?P<indent>[ \t]+)(?P<dest>{IDENT})\s*=\s*(?P<value>{carrier})\s*\*\s*(?P<stride>{NUMBER});"
    ));
    let staged = re_m(&format!(
        r"^[ \t]*\{{\s*s16\s+(?P<copy>{IDENT});\s*(?P=copy)\s*=\s*(?P<value>{carrier});\s*(?P<dest>{IDENT})\s*=\s*(?P=copy)\s*\*\s*(?P<stride>{NUMBER});\s*\}}"
    ));
    let staged_hits = staged.find_all(block);
    let (scale, hits, stage) = if staged_hits.is_empty() {
        (&plain, plain.find_all(block), true)
    } else {
        (&staged, staged_hits, false)
    };
    if hits.len() != 4 {
        return vec![];
    }
    let role = |hit: &[Option<usize>], key| group(block, hit, scale.names[key]);
    let expected = [&first, &second, &second, &old];
    let Some(stride) = integer(role(&hits[0], "stride")) else {
        return vec![];
    };
    if !hits.iter().zip(expected).all(|(hit, expected)| {
        role(hit, "value") == cs(expected) && integer(role(hit, "stride")) == Some(stride)
    }) || !target_supports(asm, &one, &two, stride)
    {
        return vec![];
    }
    let mut changes: Vec<Edit> = vec![(at + old_decl.0, at + old_decl.1, vec![])];
    let widening = body[second_type.0..second_type.1] == cs("u8");
    if widening {
        changes.push((at + second_type.0, at + second_type.1, cs("s32")));
    }
    let (fence_start, fence_end) = span(site, loads.names["fence"]);
    let mut load = field("load").to_vec();
    if widening {
        // Retain the original unsigned byte conversion even when plain char is signed.
        let mark = load.iter().position(|&c| c == '=').unwrap() + 1;
        load.splice(mark..mark, cs(" (u8)"));
    }
    changes.push((at + fence_start, at + fence_end, load));
    changes.push((
        at + loads_end + alias_start,
        at + loads_end + alias_end,
        cs("\n"),
    ));
    let mut staged_old = None;
    if stage {
        let mut occupied = part.clean.clone();
        for (i, hit) in hits.iter().enumerate() {
            let start = span(hit, 0).0;
            let end = span(hit, 0).1;
            let copy = (i..)
                .map(|n| format!("copy_{n}"))
                .find(|n| word(n).search(&occupied, 0).is_none())
                .unwrap();
            occupied.push(' ');
            occupied.extend(cs(&copy));
            let text = |key| role(hit, key).iter().collect::<String>();
            let value = if i == 3 { first.clone() } else { text("value") };
            let new = format!(
                "{}{{ s16 {copy}; {copy}={value}; {} = {copy} * {}; }}",
                text("indent"),
                text("dest"),
                text("stride")
            );
            changes.push((at + loads_end + start, at + loads_end + end, cs(&new)));
            if i == 3 {
                staged_old = Some((start, end));
            }
        }
    }
    let old_word = word(&old);
    for reference in old_word.find_all(block) {
        let (first_pos, last_pos) = span(&reference, 0);
        if (alias_start..alias_end).contains(&first_pos)
            || staged_old.is_some_and(|(a, b)| (a..b).contains(&first_pos))
        {
            continue;
        }
        changes.push((
            at + loads_end + first_pos,
            at + loads_end + last_pos,
            cs(&first),
        ));
    }
    changes.sort_by_key(|change| change.0);
    vec![(cs(FAMILY), edit(source, &changes))]
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, asm] = args else {
        return None;
    };
    if name != "paired_byte_stride_roles.variants" {
        return None;
    }
    Some(list(
        &variants(&text(source), &text(function), &text(asm)),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "extern char left[];
extern char right[];
void order(unsigned index) {
    s32 first;
    u8 second;
    s32 alias;
    s32 a;
    s32 b;
    s32 c;
    do {
        first = *(left + index);
        do { second = *(right + index); } while (0);
        a = first * 624;
        if (choose(a)) {
            alias = first;
            b = second * 624;
            if (prefer(a, b)) {
                *(right + index) = alias;
            } else {
                c = second * 624;
                b = alias * 624;
                compare(b, c);
            }
        }
    } while (advance());
}";

    fn target() -> String {
        let scale = |carrier| {
            format!("addu $v0, {carrier}, $zero\nsll $v1, $v0, 2\naddu $v1, $v1, $v0\nsll $v1, $v1, 3\nsubu $v1, $v1, $v0\nsll $a2, $v1, 4")
        };
        format!("lui $at, %hi(left)\naddu $at, $at, $a1\nlbu $a3, %lo(left)($at)\nlui $at, %hi(right)\naddu $at, $at, $a1\nlbu $t0, %lo(right)($at)\n{}\n{}\nsb $a3, %lo(right)($at)\n{}",scale("$a3"),scale("$t0"),scale("$a3"))
    }

    #[test]
    fn stages_each_stride_and_preserves_the_original_unsigned_conversion() {
        let candidates = variants(&cs(SOURCE), &cs("order"), &cs(&target()));
        assert_eq!(candidates.len(), 1);
        let output: String = candidates[0].1.iter().collect();
        assert!(output.contains("s32 second;"));
        assert!(output.contains("second = (u8) *(right + index);"));
        assert_eq!(output.matches("{ s16 copy_").count(), 4);
        assert!(output.contains("*(right + index) = first;"));
        assert!(!output.contains("alias"));
    }

    #[test]
    fn preserves_existing_stride_copies_and_needs_the_original_target_store() {
        let source = SOURCE
            .replace("u8 second", "s32 second")
            .replace(
                "a = first * 624;",
                "{ s16 role0; role0=first; a=role0*624; }",
            )
            .replace(
                "b = second * 624;",
                "{ s16 role1; role1=second; b=role1*624; }",
            )
            .replace(
                "c = second * 624;",
                "{ s16 role2; role2=second; c=role2*624; }",
            )
            .replace(
                "b = alias * 624;",
                "{ s16 role3; role3=alias; b=role3*624; }",
            );
        let result = variants(&cs(&source), &cs("order"), &cs(&target()));
        assert_eq!(result.len(), 1);
        let output: String = result[0].1.iter().collect();
        assert!(output.contains("role3=first;"));
        assert!(!output.contains("(u8)"));
        let different = target().replace("sb $a3", "sb $a0");
        assert!(variants(&cs(&source), &cs("order"), &cs(&different)).is_empty());
    }
}
