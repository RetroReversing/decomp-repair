//! ido_switch_reply.py: recover the addressed reply record and the join after an IDO switch.
//! The outer `None` of `rewrite` (`ni`): Python would raise (an integer beyond `i128`).
use super::ido_mapped_poll::{decimal, fullmatch, indent, search, words, Named};
use super::integer_repair_support::{integer, view, IDENT, NUMBER};
use super::mips_returns::instructions;
use super::pattern_repairs::{close, contains, re, slice};
use super::{cs, escape};

type Text = Vec<char>;

const SLOT: &str = r"sp[0-9A-Fa-f]+";

fn member() -> String {
    format!(r"{IDENT}(?:->{IDENT}|\.{IDENT})+")
}

fn target_pattern() -> String {
    [
        r"addiu \$a2, \$sp, (?P<base>\d+)\n",
        r"lbu \$a0, \d+\(\$\w+\)\njal (?P<read>@I)\n",
        r"lw \$a1, \d+\(\$\w+\)\nbeqz \$v0, \S+\nnop\nb \S+\naddiu \$v0, \$zero, (?P<failure>-\d+)\n",
        r"lw (?P<req>\$\w+), \d+\(\$sp\)\naddiu \$a0, \$sp, (?P=base)\n",
        r"addiu \$a1, \$zero, (?P<size>\d+)\n",
        r"lbu (?P<code_reg>\$\w+), \d+\((?P=req)\)\nsh \$zero, (?P<error>\d+)\(\$sp\)\n",
        r"addiu \$a2, \$zero, (?P<first>\d+)\njal (?P<send>@I)\n",
        r"sb (?P=code_reg), (?P<code>\d+)\(\$sp\)\n",
        r"lw (?P<flags_reg>\$\w+), (?P<flags>\d+)\(\$sp\)\n",
        r"addiu \$at, \$zero, (?P<test>\d+)\nbne (?P=flags_reg), \$at, \S+\nnop\n",
        r"addiu (?P<notify>\$\w+), \$zero, (?P<change>\d+)\nsb (?P=notify), (?P=code)\(\$sp\)\n",
        r"addiu \$a0, \$sp, (?P=base)\naddiu \$a1, \$zero, (?P=size)\n",
        r"jal (?P=send)\naddiu \$a2, \$zero, (?P<second>\d+)\n",
    ]
    .concat()
    .replace("@I", IDENT)
}

fn source_pattern() -> String {
    [
        r"(?P<decl>@I \*(?P<saved>@I);) s16 (?P<error>@S); ",
        r"u8 (?P<code>@S); M2C_UNK (?P<base>@S); u32 (?P<pc>@S); ",
        r"u32 (?P<tmp>@I); u8 (?P<selector>@I); ",
        r"(?P=saved) = (?P<param>@I); (?P=selector) = (?P<method>@M); ",
        r"switch \((?P=selector)\) \{ case 0: (?P<stop>@I\((?P=saved)->@I\);) ",
        r"(?P<join>block_\d+): if \((?P<read>@I)\(\(s32\) (?P=method), (?P<object>(?P=saved)->@I), ",
        r"(?&)(?P=base)\) != 0\) \{ return (?P<failure>-\d+); \} ",
        r"(?P=error) = 0; (?P=code) = (?P<request>(?P=saved)->@I(?:\.@I)*); ",
        r"(?P<send>@I)\(&(?P=base), (?P<size>@N), (?P<first>@N)\); ",
        r"if \((?P<flags>@S) == (?P<test>@N)\) \{ ",
        r"(?P=code) = (?P<change>@N); (?P=send)\(&(?P=base), (?P=size), (?P<second>@N)\); \} return 0; ",
        r"case 1: if \((?P<ready>@I\(\)) != 0\) \{ (?P<prepare>@I\(\);) ",
        r"(?P=pc) = (?P<pc_read>@I\(@N\)); if \((?P=pc) != 0\) \{ ",
        r"(?P=tmp) = (?P=pc) - (?P<step>@N); (?P=pc) = (?P=tmp); ",
        r"if \(!\((?P<check>@I\(@N, @N, )(?P=tmp)(?P<mask> \+ @N\) & @N)\)\) ",
        r"\{ (?P<action>@I\(\);) \} \} \} goto (?P=join); default: return (?P<default>-\d+); \}",
    ]
    .concat()
    .replace("@I", IDENT)
    .replace("@S", SLOT)
    .replace("@M", &member())
    .replace("@N", NUMBER)
}

fn target_of(text: &[char]) -> Option<Named<'_>> {
    let frame = search(r"addiu \$sp, \$sp, -(\d+)\n", 0, text, 0);
    let frame = frame.filter(|f| f.whole().0 == 0)?;
    let m = search(&target_pattern(), 0, text, 0)?;
    let size: i128 = m.s("size").parse().ok()?;
    let base: i128 = m.s("base").parse().ok()?;
    let fr: i128 = {
        let k = 1;
        let (a, b) = (frame.m[2 * k]?, frame.m[2 * k + 1]?);
        text[a..b].iter().collect::<String>().parse().ok()?
    };
    (16 <= base && base + size <= fr).then_some(m)
}

/// `_target(asm)`'s text: `None` when it does not apply by the cheap tests (the inner `None`).
fn text_of(asm: &[char]) -> Option<Text> {
    if asm.is_empty() || !contains(asm, "jal") || !contains(asm, "sh") {
        return None;
    }
    let rows = instructions(asm);
    if rows.is_empty() || rows.len() > 256 {
        return None;
    }
    let mut joined = vec![];
    for r in &rows {
        joined.extend(words(r));
        joined.push('\n');
    }
    Some(decimal(&joined))
}

/// `applies(asm)`.
pub fn applies(asm: &[char]) -> bool {
    text_of(asm).is_some_and(|t| target_of(&t).is_some())
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `rewrite(source, name, asm, header='')`. Outer `None`: Python raises.
pub fn rewrite(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Option<Text>> {
    if source.is_empty() || !contains(source, "M2C_UNK sp") || !contains(source, "goto block_") {
        return Some(None);
    }
    let Some(text) = text_of(asm) else { return Some(None) };
    let target = target_of(&text);
    let part = view(source, name);
    let (Some(target), Some(part)) = (target, part) else { return Some(None) };
    let Some(close_index) = close(&part.clean, part.opening, '{', '}').filter(|&c| c != 0) else { return Some(None) };
    let body = words(slice(&part.clean, part.opening + 1, close_index - 1));
    let Some(draft) = fullmatch(&source_pattern(), 0, &body) else { return Some(None) };
    if contains(source, "_m2c_reply_") || contains(header, "_m2c_reply_") || st(draft.g("method")).split("->").next().unwrap() != draft.s("param") {
        return Some(None);
    }
    let signature = format!(r"\b{}\({IDENT}\s*\*\s*{}\)\s*$", st(&escape(name)), draft.s("param"));
    if re(&signature).search(&part.clean[..part.opening], 0).is_none() {
        return Some(None);
    }
    let int = |t: &str| t.parse::<i128>().ok();
    for key in ["base", "code", "error", "flags"] {
        let d = i128::from_str_radix(&draft.s(key)[2..], 16).ok()?;
        if d != int(&target.s(key))? {
            return Some(None);
        }
    }
    for key in ["size", "first", "second", "change", "test", "failure"] {
        if integer(draft.g(key))? != int(&target.s(key))? {
            return Some(None);
        }
    }
    if ["read", "send"].iter().any(|k| draft.g(k) != target.g(k)) {
        return Some(None);
    }
    if re(&format!(r"\b{}\b", st(&escape(draft.g("flags"))))).search(header, 0).is_some() {
        return Some(None);
    }
    let (base, size) = (int(&target.s("base"))?, int(&target.s("size"))?);
    let mut fields = vec![];
    for (key, width) in [("code", 1i128), ("error", 2), ("flags", 4)] {
        fields.push((int(&target.s(key))? - base, width, key));
    }
    if base % 4 != 0 || size % 4 != 0 || !(4..=256).contains(&size) {
        return Some(None);
    }
    let mut declarations: Vec<String> = vec![];
    let mut end = 0i128;
    for (offset, width, field) in fields {
        if !(end <= offset && offset <= size - width) || offset % width != 0 {
            return Some(None);
        }
        if offset > end {
            declarations.push(format!("u8 _m2c_reply_pad_{end}[{}];", offset - end));
        }
        let ty = if width == 1 { "u8".to_string() } else { format!("s{}", 8 * width) };
        declarations.push(format!("{ty} _m2c_reply_{field};"));
        end = offset + width;
    }
    if end < size {
        declarations.push(format!("u8 _m2c_reply_pad_{end}[{}];", size - end));
    }
    let d = |k: &str| draft.s(k);
    let lines = [
        d("decl"),
        format!("struct {{ {} }} _m2c_reply_record;", declarations.join(" ")),
        format!("u32 {};", d("pc")),
        String::new(),
        format!("{} = {};", d("saved"), d("param")),
        format!("switch ({}) {{", d("method")),
        "case 0:".into(),
        format!("    {}", d("stop")),
        "    break;".into(),
        "case 1:".into(),
        format!("    if ({} != 0) {{", d("ready")),
        format!("        {}", d("prepare")),
        format!("        {} = {};", d("pc"), d("pc_read")),
        format!("        if ({} == 0) break;", d("pc")),
        format!("        {} -= {};", d("pc"), d("step")),
        format!("        if (!({}{}{})) {{", d("check"), d("pc"), d("mask")),
        format!("            {}", d("action")),
        "        }".into(),
        "    }".into(),
        "    break;".into(),
        "default:".into(),
        format!("    return {};", d("default")),
        "}".into(),
        format!("if ({}((s32) {}, {}, (void *)&_m2c_reply_record) != 0) {{", d("read"), d("method"), d("object")),
        format!("    return {};", d("failure")),
        "}".into(),
        format!("_m2c_reply_record._m2c_reply_code = {};", d("request")),
        "_m2c_reply_record._m2c_reply_error = 0;".into(),
        format!("{}((void *)&_m2c_reply_record, {}, {});", d("send"), d("size"), d("first")),
        format!("if (_m2c_reply_record._m2c_reply_flags == {}) {{", d("test")),
        format!("    _m2c_reply_record._m2c_reply_code = {};", d("change")),
        format!("    {}((void *)&_m2c_reply_record, {}, {});", d("send"), d("size"), d("second")),
        "}".into(),
        "return 0;".into(),
    ];
    let mut out = source[..part.opening + 1].to_vec();
    out.push('\n');
    out.extend(indent(&cs(&lines.join("\n")), "    "));
    out.push('\n');
    out.extend_from_slice(&source[close_index - 1..]);
    Some(Some(out))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_switch_reply.applies" => Some(if a[0] == "none" { "ni".into() } else { b(applies(&text(a[0]))) }),
        "ido_switch_reply.rewrite" => {
            if a[..4].iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            Some(rewrite(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])).map_or("ni".into(), |x| opt(x, |t| s(&t))))
        }
        _ => None,
    }
}
