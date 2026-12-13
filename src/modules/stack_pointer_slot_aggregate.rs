//! Preserve word-sized pointer stack slots at eight-byte intervals by grouping
//! them in a local record, with the gaps represented explicitly.

use super::arm_flow_kit::{matching, units};
use super::csource::find;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, span};
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "stack_pointer_slot_aggregate",
    families: &["stack_pointer_slot_aggregate"],
    needs: &["source", "name", "asm"],
    order: 90,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn text(t: &[char]) -> String {
    t.iter().collect()
}

fn offset(chars: &[char]) -> Option<usize> {
    let s = text(chars);
    s.strip_prefix("0x")
        .map_or_else(|| s.parse().ok(), |hex| usize::from_str_radix(hex, 16).ok())
}

fn evidence(asm: &[char]) -> (BTreeSet<usize>, BTreeSet<usize>) {
    let sw = re(r"^\$\w+,\s*(0x[0-9a-fA-F]+|[0-9]+)\(\$sp\)$");
    let addr = re(r"^\$a[0-3],\s*\$sp,\s*(0x[0-9a-fA-F]+|[0-9]+)$");
    let mut stores = BTreeSet::new();
    let mut addresses = BTreeSet::new();
    for (op, args) in super::target_call_arity_repairs::instructions(asm) {
        if op == "sw" {
            if let Some(x) = sw
                .match_at(&args, 0)
                .and_then(|m| offset(group(&args, &m, 1)))
            {
                stores.insert(x);
            }
        } else if op == "addiu" {
            if let Some(x) = addr
                .match_at(&args, 0)
                .and_then(|m| offset(group(&args, &m, 1)))
            {
                addresses.insert(x);
            }
        }
    }
    (stores, addresses)
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let Some((definition, _)) = find(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let Some(close) = matching(clean, part.opening) else {
        return vec![];
    };
    let Some(statements) = units(clean, part.opening + 1, close) else {
        return vec![];
    };
    let (stores, addresses) = evidence(asm);
    let slots = re(r"^(s32|u32|void|s8|u8|char)\s*\*\s*(sp([0-9a-fA-F]+))\s*;$");
    let declaration = re(r"^[A-Za-z_]\w*(?:\s+[A-Za-z_]\w*)*\s+\**[A-Za-z_]\w*\s*;$");
    let declared: Vec<_> = statements
        .iter()
        .take_while(|&&(a, b)| declaration.match_at(&clean[a..b], 0).is_some())
        .copied()
        .collect();
    let Some(&(_, end)) = declared.last() else {
        return vec![];
    };
    let fields: Vec<_> = declared
        .iter()
        .take_while(|&&(a, b)| slots.match_at(&clean[a..b], 0).is_some())
        .map(|&(a, b)| {
            let stmt = &clean[a..b];
            let m = slots.match_at(stmt, 0).unwrap();
            let slot = usize::from_str_radix(&text(group(stmt, &m, 3)), 16).ok()?;
            Some((
                a,
                b,
                text(group(stmt, &m, 1)),
                text(group(stmt, &m, 2)),
                slot,
            ))
        })
        .collect::<Option<Vec<_>>>()
        .unwrap_or_default();
    if !(3..=12).contains(&fields.len())
        || fields
            .windows(2)
            .any(|w| w[0].4.checked_add(8) != Some(w[1].4))
        || fields.iter().any(|f| !stores.contains(&f.4))
        || re(r"\b(?:stack_locals|frame)\b").search(clean, 0).is_some()
    {
        return vec![];
    }
    let mut addressed = 0;
    let mut layout = Vec::new();
    let mut edits = Vec::new();
    let body = &clean[end..close];
    for (a, b, ty, var, slot) in &fields {
        let uses = re(&format!(r"\b{var}\b"));
        let indirect = re(&format!(r"(?:->|\.)\s*{var}\b"));
        let addr = re(&format!(r"(?&)\s*\(*\s*{var}\b"));
        if indirect.search(body, 0).is_some() || uses.search(&clean[*b..end], 0).is_some() {
            return vec![];
        }
        let escapes = finditer(&addr, body, 0, body.len());
        if !escapes.is_empty() {
            if !addresses.contains(slot) || escapes.len() != 1 {
                return vec![];
            }
            let direct = re(&format!(r"[,\(]\s*&\s*{var}\s*[,\)]"));
            if direct.search(body, 0).is_none() {
                return vec![];
            }
            addressed += 1;
        }
        layout.push(format!("{ty} *{var}; u32 pad{slot:x};"));
        let line = source[..*a]
            .iter()
            .rposition(|&c| c == '\n')
            .map_or(*a, |i| i + 1);
        if source[line..*a].iter().any(|c| !c.is_whitespace()) || source.get(*b) != Some(&'\n') {
            return vec![];
        }
        edits.push((line, *b + 1, vec![]));
        let member = cs(&format!("frame.{var}"));
        for m in finditer(&uses, body, 0, body.len()) {
            let (lo, hi) = span(&m, 0);
            edits.push((end + lo, end + hi, member.clone()));
        }
    }
    if addressed != 1 {
        return vec![];
    }
    edits.push((
        definition,
        definition,
        cs(&format!(
            "typedef struct {{ {} }} stack_locals;\n",
            layout.join(" ")
        )),
    ));
    let indent = text(&super::arm_flow_kit::line_indent(source, declared[0].0));
    edits.push((end, end, cs(&format!("\n{indent}stack_locals frame;"))));
    vec![(cs(REPAIR_META.module), edit(source, &edits))]
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stack_pointer_slot_aggregate.variants" => {
            let v = variants(&text(args[0]), &text(args[1]), &text(args[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SOURCE:&str="void f(void *p)\n{\n  void *sp10;\n  void *sp18;\n  s32 *sp20;\n  void *arg;\n  sp10 = p;\n  sp18 = sp10;\n  sp20 = 0;\n  call(sp18, &sp20);\n}\n";
    const TARGET: &str =
        "sw $a0, 0x10($sp)\nsw $a0, 0x18($sp)\naddiu $a1, $sp, 0x20\nsw $zero, 0x20($sp)\n";

    #[test]
    fn preserves_the_stride_and_one_addressed_field() {
        let out = variants(&cs(SOURCE), &cs("f"), &cs(TARGET));
        assert_eq!(out.len(), 1);
        let s = text(&out[0].1);
        assert!(s.contains("void *sp10; u32 pad10; void *sp18; u32 pad18; s32 *sp20; u32 pad20;"));
        assert!(s.contains("  void *arg;\n  stack_locals frame;"));
        assert!(s.contains("call(frame.sp18, &frame.sp20);"));
    }

    #[test]
    fn requires_word_stores_and_an_addressed_slot() {
        assert!(variants(
            &cs(SOURCE),
            &cs("f"),
            &cs(&TARGET.replace("sw $a0, 0x18", "sh $a0, 0x18"))
        )
        .is_empty());
        assert!(variants(
            &cs(SOURCE),
            &cs("f"),
            &cs(&TARGET.replace("$sp, 0x20", "$sp, 0x18"))
        )
        .is_empty());
    }
}
