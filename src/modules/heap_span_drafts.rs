//! heap_span_drafts.py: recover byte pointers and integer distances in a linked-block span walk.
//! The outer `None` of `rewrite` (`ni`): Python raises (`integer` on a negative hex literal, `abi_register_names`).
use super::ido_mapped_poll::{fullmatch, indent, normal_text, search, words, Named};
use super::integer_repair_support::{integer, view, IDENT, NUMBER};
use super::pattern_repairs::{close, contains, re, slice};
use super::{cs, escape};

type Text = Vec<char>;

fn target_pattern() -> String {
    [
        r"addu \$v1, \$a0, \$zero\nlbu \$v0, -(?P<flag>\d+)\(\$v1\)\n",
        r"beqz \$v0, (?P<single>\.L\w+)\naddiu \$a0, \$a0, -(?P<header>\d+)\n",
        r"addiu \$a0, \$a0, (?P=header)\nbeqz \$a0, (?P<exit>\.L\w+)\n",
        r"addu (?P<sum>\$(?:a1|v1)), \$zero, \$zero\n(?P<loop>\.L\w+):\n",
        r"lbu \$v0, (?P<free>\d+)\(\$a0\)\nbnez \$v0, (?P<skip>\.L\w+)\nnop\n",
        r"lw \$v0, 0\(\$a0\)\naddiu \$v0, \$v0, -(?P=header)\n",
        r"(?:subu \$v0, \$v0, \$a0\naddu (?P=sum), (?P=sum), \$v0\n",
        r"|(?P<max>subu \$v1, \$v0, \$a0\nsltu \$v0, (?P=sum), \$v1\n",
        r"bnel \$v0, \$zero, (?P=skip)\naddu (?P=sum), \$v1, \$zero\n))",
        r"(?P=skip):\nlw \$a0, 0\(\$a0\)\nbeqz \$a0, (?P=exit)\nnop\nj (?P=loop)\nnop\n",
        r"(?P=single):\nlw \$v0, -(?P=header)\(\$v1\)\nsubu \$v0, \$v0, \$a0\n",
        r"addiu (?P=sum), \$v0, -(?P<overhead>\d+)\n(?P=exit):\njr \$ra\naddu \$v0, (?P=sum), \$zero",
    ]
    .concat()
}

/// `_target(asm)`. Outer `None`: Python raises.
fn matched(asm: &[char]) -> Option<Option<Text>> {
    if asm.is_empty() || !contains(asm, "subu") || !contains(asm, "lbu") {
        return Some(None);
    }
    Some(Some(normal_text(asm)?))
}

fn target_of(text: &[char]) -> Option<Named<'_>> {
    let m = fullmatch(&target_pattern(), 0, text)?;
    let labels: std::collections::BTreeSet<&[char]> = ["single", "exit", "loop", "skip"].iter().map(|k| m.g(k)).collect();
    (labels.len() == 4).then_some(m)
}

/// `applies(asm)`. `None`: Python raises.
pub fn applies(asm: &[char]) -> Option<bool> {
    let Some(text) = matched(asm)? else { return Some(false) };
    Some(target_of(&text).is_some())
}

const DISTANCE: &str = r"\(M2C_FIELD\((?P=cursor), void \*\*, 0\) - (?P=header)\) - (?P=cursor)";

fn source_pattern(arg: &str, is_max: bool) -> String {
    let update = if is_max {
        format!(r"(?P=span) = (?P<distance>{DISTANCE}); if \((?P=total) < (?P=span)\) \{{ (?P=total) = (?P=span); \}} ")
    } else {
        format!(r"(?P=total) \+= (?P<distance>{DISTANCE}); ")
    };
    [
        if is_max { r"u32 (?P<span>@I); " } else { "" },
        r"[su]32 (?P<total>@I); void \*(?P<base>@I); void \*(?P<cursor>@I); ",
        r"(?P=base) = @A - (?P<header>@N); if \(M2C_FIELD\(@A, u8 \*, (?P<flag>-@N)\) != 0\) \{ ",
        r"(?P=cursor) = (?P=base) \+ (?P=header); (?P=total) = 0; if \((?P=cursor) != NULL\) \{ ",
        r"(?P<loop>loop_\d+): if \(M2C_FIELD\((?P=cursor), u8 \*, (?P<free>@N)\) == 0\) \{ ",
        &update,
        r"\} (?P=cursor) = M2C_FIELD\((?P=cursor), void \*\*, 0\); if \((?P=cursor) != NULL\) \{ goto (?P=loop); \} ",
        r"\} \} else \{ (?P=total) = \(M2C_FIELD\(@A, s32 \*, -(?P=header)\) - (?P=base)\) - ",
        r"(?P<overhead>@N); \} return (?P=total);",
    ]
    .concat()
    .replace("@I", IDENT)
    .replace("@N", NUMBER)
    .replace("@A", arg)
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `rewrite(source, name, asm, header='')`. Outer `None`: Python raises.
pub fn rewrite(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Option<Text>> {
    if source.is_empty() || !contains(source, "void **") {
        return Some(None);
    }
    let Some(text) = matched(asm)? else { return Some(None) };
    let Some(target) = target_of(&text) else { return Some(None) };
    let Some(part) = view(source, name) else { return Some(None) };
    let Some(closing) = close(&part.clean, part.opening, '{', '}') else { return Some(None) };
    let is_max = target.get("max").is_some();
    let ctype = if is_max { "u32" } else { "s32" };
    let head = &part.clean[..part.opening];
    let sig = search(&format!(r"\b{ctype}\s+{}\s*\(\s*(?P<type>void) \*(?P<arg>{IDENT})\)\s*$", st(&escape(name))), 0, head, 0);
    let Some(sig) = sig else { return Some(None) };
    let mut known = header.to_vec();
    known.extend_from_slice(&head[..sig.whole().0]);
    if re(&format!(r"\b{}\s*\(", st(&escape(name)))).search(&known, 0).is_some() {
        return Some(None);
    }
    let arg = sig.s("arg");
    let body = words(slice(&part.clean, part.opening + 1, closing - 1));
    let Some(draft) = fullmatch(&source_pattern(&arg, is_max), 0, &body) else { return Some(None) };
    for key in ["header", "flag", "free", "overhead"] {
        let v = integer(draft.g(key))?; // a raising `integer` (a negative hex literal) raises in Python
        let want: i128 = target.s(key).parse().ok()?;
        if v.abs() != want {
            return Some(None);
        }
    }
    let (total, cursor) = (draft.s("total"), draft.s("cursor"));
    let span = draft.get("span").map(st);
    let mut seen = vec![Some(arg.clone()), Some(total.clone()), Some(cursor.clone()), Some(draft.s("base")), span.clone()];
    seen.sort();
    seen.dedup();
    if seen.len() != 5 {
        return Some(None);
    }
    let (dheader, flag, free, overhead) = (draft.s("header"), draft.s("flag"), draft.s("free"), draft.s("overhead"));
    let distance = format!("M2C_FIELD({arg}, s32 *, 0) - ({dheader} + (s32){arg})");
    let update = match &span {
        Some(sp) => format!("{sp} = {distance};\n        if ({total} < {sp}) {{ {total} = {sp}; }}"),
        None => format!("{total} += {distance};"),
    };
    let mut lines: Vec<String> = vec![];
    if let Some(sp) = &span {
        lines.push(format!("u32 {sp};"));
    }
    lines.push(format!("{ctype} {total};"));
    lines.push(format!("u8 *{cursor};"));
    lines.push(String::new());
    lines.push(format!("{cursor} = {arg};"));
    lines.push(format!("{arg} = {arg} - {dheader};"));
    lines.push(format!("if (M2C_FIELD({cursor}, u8 *, {flag}) != 0) {{"));
    lines.push(format!("    {arg} = {arg} + {dheader};"));
    lines.push(format!("    {total} = 0;"));
    lines.push(format!("    if ({arg} != NULL) {{"));
    lines.push("        do {".into());
    lines.push(format!("            if (M2C_FIELD({arg}, u8 *, {free}) == 0) {{"));
    lines.push(format!("                {update}"));
    lines.push("            }".into());
    lines.push(format!("            {arg} = M2C_FIELD({arg}, u8 **, 0);"));
    lines.push(format!("        }} while ({arg} != NULL);"));
    lines.push("    }".into());
    lines.push("} else {".into());
    lines.push(format!("    {total} = (M2C_FIELD({cursor}, s32 *, -{dheader}) - (s32){arg}) - {overhead};"));
    lines.push("}".into());
    lines.push(format!("return {total};"));
    let body = indent(&cs(&lines.join("\n")), "    ");
    let (ts, te) = sig.span("type");
    let mut out = source[..ts].to_vec();
    out.extend(cs("u8"));
    out.extend_from_slice(&source[te..part.opening + 1]);
    out.push('\n');
    out.extend(body);
    out.push('\n');
    out.extend_from_slice(&source[closing - 1..]);
    Some(Some(out))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "heap_span_drafts.applies" => Some(if a[0] == "none" { "ni".into() } else { applies(&text(a[0])).map_or("ni".into(), b) }),
        "heap_span_drafts.rewrite" => {
            if a[..4].iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            Some(rewrite(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])).map_or("ni".into(), |x| opt(x, |t| s(&t))))
        }
        _ => None,
    }
}
