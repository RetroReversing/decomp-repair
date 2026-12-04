//! stack_fill_drafts.py: recover one stack buffer behind a byte fill and a call (three profiles: descending fill, ascending copy,
//! word clear). The patterns are the Python module's own (generated from the compiled patterns).
//! The outer `None` (`ni`): Python would raise (`abi_register_names` handing back, a number beyond `i128`).
use super::csource::sub_with;
use super::ido_mapped_poll::{decimal, fullmatch, normal_text, search, words, Named};
use super::integer_repair_support::{edit, view, IDENT};
use super::large_stack_drafts::shape_pattern;
use super::pattern_repairs::{contains, re_m, slice};
use super::{cs, escape};

type Text = Vec<char>;

const TARGET: &str = r##"addiu \$sp, \$sp, -(?P<frame>\d+)\nsw \$s0, (?P<save0>\d+)\(\$sp\)\nmove \$s0, \$a0\nsw \$s1, (?P<save1>\d+)\(\$sp\)\nmove \$s1, \$a1\naddiu \$v1, \$zero, (?P<count>\d+)\naddiu \$v0, \$sp, (?P<end>\d+)\nsw \$ra, (?P<ret>\d+)\(\$sp\)\n(?P<loop>\.L\w+):\nsb \$s1, 0\(\$v0\)\naddiu \$v1, \$v1, -1\nbgez \$v1, (?P=loop)\naddiu \$v0, \$v0, -1\nsw \$zero, 16\(\$sp\)\nlw \$a0, (?P<handle>\d+)\(\$s0\)\nlw \$a1, (?P<channel>\d+)\(\$s0\)\naddiu \$a2, \$zero, (?P<page>\d+)\njal (?P<write>[A-Za-z_]\w*)\naddiu \$a3, \$sp, (?P<buffer>\d+)\nbeql \$v0, \$zero, (?P<exit>\.L\w+)\nsb \$s1, (?P<flag>\d+)\(\$s0\)\n(?P=exit):\nlw \$ra, (?P=ret)\(\$sp\)\nlw \$s1, (?P=save1)\(\$sp\)\nlw \$s0, (?P=save0)\(\$sp\)\njr \$ra\naddiu \$sp, \$sp, (?P=frame)"##;
const ASCENDING: &str = r##"addiu \$sp, \$sp, -(?P<frame>\d+)\nsw \$ra, (?P<save>\d+)\(\$sp\)\nmove \$a1, \$a0\naddiu \$v1, \$sp, (?P<start>\d+)\naddiu \$a0, \$sp, (?P=save)\n(?P<loop>\.L\w+):\nlbu \$v0, (?P<value>\d+)\(\$a1\)\nsb \$v0, (?:0)?\(\$v1\)\naddiu \$v1, \$v1, 1\nslt \$v0, \$v1, \$a0\nbnez \$v0, (?P=loop)\naddiu \$a2, \$zero, (?P<page>\d+)\nsw \$zero, 16\(\$sp\)\nlw \$a0, (?P<handle>\d+)\(\$a1\)\nlw \$a1, (?P<channel>\d+)\(\$a1\)\njal (?P<write>[A-Za-z_]\w*)\naddiu \$a3, \$sp, (?P=start)\nlw \$ra, (?P=save)\(\$sp\)\njr \$ra\naddiu \$sp, \$sp, (?P=frame)"##;
const CLEAR_WORDS: &str = r##"addiu \$sp, \$sp, -(?P<frame>\d+)\nmove \$(?P<ptr>v[01]), \$sp\naddiu \$(?P<count>v[01]), \$zero, (?P<length>\d+)\n(?P<loop>\.L\w+):\nsw \$zero, (?:0)?\(\$(?P=ptr)\)\naddiu \$(?P=count), \$(?P=count), -1\nbnez \$(?P=count), (?P=loop)\naddiu \$(?P=ptr), \$(?P=ptr), 4\naddiu \$(?P=count), \$zero, 1\n(?P<idle>\.L\w+):\nbnez \$(?P=count), (?P=idle)\nnop\njr \$ra\naddiu \$sp, \$sp, (?P=frame)"##;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `re.sub(r'(?m)^addu (\$\w+), (\$\w+), \$zero$', r'move \1, \2', text)`.
fn moves(text: &[char]) -> Text {
    sub_with(&re_m(r"^addu (\$\w+), (\$\w+), \$zero$"), text, |t, m| {
        let mut o = cs("move ");
        o.extend_from_slice(&t[m[2].unwrap()..m[3].unwrap()]);
        o.extend(cs(", "));
        o.extend_from_slice(&t[m[4].unwrap()..m[5].unwrap()]);
        o
    })
}

fn n(m: &Named, k: &str) -> Option<i128> {
    m.s(k).parse().ok()
}

fn replace_all(t: &[char], from: &str, to: &str) -> Text {
    let (from, to) = (cs(from), cs(to));
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if t[i..].starts_with(&from) {
            out.extend_from_slice(&to);
            i += from.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

/// The normalised assembly of `_evidence`: `None` (outer): Python raises.
fn fill_text(asm: &[char]) -> Option<Option<Text>> {
    if !contains(asm, "bgez") || !contains(asm, "sb") || !contains(asm, "jal") {
        return Some(None);
    }
    let lines = moves(&normal_text_raw(asm)?);
    let lines = replace_all(&lines, "sb $s1, ($v0)", "sb $s1, 0($v0)");
    Some(Some(decimal(&lines)))
}

/// `'\n'.join(' '.join(line.split()) for line in _lines(asm) if not line.startswith(('glabel ', 'endlabel ')))`, before `_decimal`.
fn normal_text_raw(asm: &[char]) -> Option<Text> {
    use super::pattern_repairs::{lstrip, rstrip};
    let named = super::mips::abi_register_names(asm)?;
    let comments = super::pattern_repairs::re(r"/\*.*?\*/|#.*");
    let mut rows: Vec<Text> = vec![];
    for raw in super::csource::splitlines(&named) {
        let l = lstrip(rstrip(&super::csource::sub(&comments, raw, &[]))).to_vec();
        if l.is_empty() || l.starts_with(&cs("glabel ")) || l.starts_with(&cs("endlabel ")) {
            continue;
        }
        rows.push(words(&l));
    }
    Some(rows.join(&'\n'))
}

fn fill_target(text: &[char]) -> Option<Named<'_>> {
    let t = fullmatch(TARGET, 0, text)?;
    if t.g("loop") == t.g("exit") {
        return None;
    }
    let (buffer, count, end, save0, save1, ret, frame) = (n(&t, "buffer")?, n(&t, "count")?, n(&t, "end")?, n(&t, "save0")?, n(&t, "save1")?, n(&t, "ret")?, n(&t, "frame")?);
    if buffer < 24 || buffer % 4 != 0 || !(4..=64).contains(&(count + 1)) || (count + 1) % 4 != 0 || end != buffer + count
        || (save0, save1, ret) != (end + 1, end + 5, end + 9) || ret + 4 > frame || frame % 8 != 0
    {
        return None;
    }
    Some(t)
}

/// `applies(asm)`. `None`: Python raises.
pub fn applies(asm: &[char]) -> Option<bool> {
    let Some(text) = fill_text(asm)? else { return Some(false) };
    Some(fill_target(&text).is_some())
}

fn body_of(part: &super::integer_repair_support::View) -> (usize, usize) {
    let start = part.opening + 1;
    let end = part.clean[start..part.end].iter().rposition(|&c| c == '}').map_or(usize::MAX, |p| p + start);
    (start, end)
}

/// `rewrite(source, name, asm, header='')`. Outer `None`: Python raises.
pub fn rewrite(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Option<Text>> {
    let local = "__repair_fill_buffer";
    let mut both = source.to_vec();
    both.extend_from_slice(header);
    if !contains(source, "M2C_FIELD") || contains(&both, local) {
        return Some(None);
    }
    let Some(text) = fill_text(asm)? else { return Some(None) };
    let Some(target) = fill_target(&text) else { return Some(None) };
    let Some(part) = view(source, name) else { return Some(None) };
    let sig = search(&format!(r"\bvoid\s+{}\s*\(\s*void\s*\*\s*(?P<arg>{IDENT}),\s*s8\s+(?P<byte>{IDENT})\s*\)\s*$", st(&escape(name))), 0, &part.clean[..part.opening], 0);
    let Some(sig) = sig else { return Some(None) };
    let (arg, byte) = (sig.s("arg"), sig.s("byte"));
    let g = |k: &str| target.s(k);
    let (handle, channel, page, count, flag, write) = (g("handle"), g("channel"), g("page"), g("count"), g("flag"), g("write"));
    let args = format!("M2C_FIELD({arg}, s32 *, {handle}), M2C_FIELD({arg}, s32 *, {channel}), {page}");
    let check = format!("M2C_FIELD({arg}, s8 *, {flag})");
    let template = format!(
        "M2C_UNK @head; s8 @tail; s32 @count; s8 *@cursor; @count = {count}; @cursor = &@tail; do {{ *@cursor = {byte}; @count -= 1; @cursor -= 1; }} while (@count >= 0); if ({write}({args}, &@head, 0) == 0) {{ {check} = {byte}; }}"
    );
    let (start, end) = body_of(&part);
    if end == usize::MAX {
        return None;
    }
    let body = words(&decimal(&part.clean[start..end]));
    let rx = super::rx(&[&cs("(?:"), &cs(&shape_pattern(&template, &[])), &cs(r")\Z")], 0);
    let Some(m) = rx.match_at(&body, 0) else { return Some(None) };
    let mut groups: Vec<String> = vec![];
    for k in 1..=rx.groups {
        groups.push(st(&body[m[2 * k].unwrap()..m[2 * k + 1].unwrap()]));
    }
    let mut set: Vec<String> = groups.clone();
    set.push(arg.clone());
    set.push(byte.clone());
    set.sort();
    set.dedup();
    if set.len() != groups.len() + 2 {
        return Some(None);
    }
    let k = rx.names["count"];
    let counter = st(&body[m[2 * k].unwrap()..m[2 * k + 1].unwrap()]);
    let countv: i128 = count.parse().ok()?;
    let rep = format!(
        "\n    s32 {local}[{}];\n    s32 {counter};\n\n    {counter} = {count};\n    do {{\n        ((s8 *){local})[{counter}] = {byte};\n        {counter} -= 1;\n    }} while ({counter} >= 0);\n    if ({write}({args}, (M2C_UNK *){local}, 0) == 0) {{\n        {check} = {byte};\n    }}\n",
        (countv + 1) / 4
    );
    Some(Some(edit(source, &[(start, end, cs(&rep))])))
}

fn ascending_text(asm: &[char]) -> Option<Option<Text>> {
    if !contains(asm, "lbu") || !contains(asm, "slt") || !contains(asm, "jal") {
        return Some(None);
    }
    Some(Some(decimal(&moves(&normal_text_raw(asm)?))))
}

fn ascending_target(text: &[char]) -> Option<Named<'_>> {
    let t = fullmatch(ASCENDING, 0, text)?;
    let (start, save, frame) = (n(&t, "start")?, n(&t, "save")?, n(&t, "frame")?);
    (24 <= start && start < save && start % 4 == 0 && (4..=64).contains(&(save - start)) && save + 4 <= frame).then_some(t)
}

/// `ascending_applies(asm)`. `None`: Python raises.
pub fn ascending_applies(asm: &[char]) -> Option<bool> {
    let Some(text) = ascending_text(asm)? else { return Some(false) };
    Some(ascending_target(&text).is_some())
}

/// `rewrite_ascending(source, name, asm, header='')`. Outer `None`: Python raises.
pub fn rewrite_ascending(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Option<Text>> {
    let (local, index) = ("__repair_fill_buffer", "__repair_fill_index");
    let mut both = source.to_vec();
    both.extend_from_slice(header);
    if !contains(source, "M2C_FIELD") || contains(&both, local) || contains(&both, index) {
        return Some(None);
    }
    let Some(text) = ascending_text(asm)? else { return Some(None) };
    let Some(target) = ascending_target(&text) else { return Some(None) };
    let Some(part) = view(source, name) else { return Some(None) };
    let sig = search(&format!(r"\bvoid\s+{}\s*\(\s*void\s*\*\s*(?P<arg>{IDENT})\s*\)\s*$", st(&escape(name))), 0, &part.clean[..part.opening], 0);
    let Some(sig) = sig else { return Some(None) };
    let arg = sig.s("arg");
    let g = |k: &str| target.s(k);
    let (handle, channel, page, value, write) = (g("handle"), g("channel"), g("page"), g("value"), g("write"));
    let args = format!("M2C_FIELD({arg}, s32 *, {handle}), M2C_FIELD({arg}, s32 *, {channel}), {page}");
    let field = format!("M2C_FIELD({arg}, u8 *, {value})");
    let (start_n, save_n, frame_n) = (n(&target, "start")?, n(&target, "save")?, n(&target, "frame")?);
    let first = format!("sp{start_n:X}");
    let last = format!("unksp{save_n:X}");
    let extent = save_n - start_n;
    let (start, end) = body_of(&part);
    if end == usize::MAX {
        return None;
    }
    let body = words(&decimal(&part.clean[start..end]));
    let candidates = [
        (format!("u8 {first};"), format!("&{first}"), format!("&{last}")),
        (
            format!(
                " union {{ unsigned char bytes[{frame_n}]; struct {{ unsigned char pad[{}]; u8 value; }} view_{first}; struct {{ unsigned char pad[{}]; s32 value; }} view_{last}; }} m2c_initial_frame;",
                g("start"),
                g("save")
            ),
            format!("&m2c_initial_frame.view_{first}.value"),
            format!("&m2c_initial_frame.view_{last}.value"),
        ),
    ];
    let mut found = false;
    for (declaration, lower, upper) in &candidates {
        let template = format!(
            "{declaration} u8 *@cursor; @cursor = {lower}; do {{ *@cursor = {field}; @cursor += 1; }} while ((s32) @cursor < (s32) {upper}); {write}({args}, {lower}, 0);"
        );
        let rx = super::rx(&[&cs("(?:"), &cs(&shape_pattern(&template, &[])), &cs(r")\Z")], 0);
        if let Some(m) = rx.match_at(&body, 0) {
            let k = rx.names["cursor"];
            if st(&body[m[2 * k].unwrap()..m[2 * k + 1].unwrap()]) != arg {
                found = true;
                break;
            }
        }
    }
    if !found {
        return Some(None);
    }
    let rep = format!(
        "\n    u8 {local}[{extent}];\n    s32 {index};\n\n    {index} = 0;\n    do {{\n        {local}[{index}] = {field};\n        {index} += 1;\n    }} while ({index} < {extent});\n    {write}({args}, {local}, 0);\n"
    );
    Some(Some(edit(source, &[(start, end, cs(&rep))])))
}

fn word_text(asm: &[char]) -> Option<Option<Text>> {
    if asm.is_empty() || !contains(asm, "bnez") || !contains(asm, "sw") || asm.len() > 1500 {
        return Some(None);
    }
    let text = normal_text_raw(asm)?;
    let text = sub_with(&re_m(r"^addu (\$v[01]), \$sp, \$zero$"), &text, |t, m| {
        let mut o = cs("move ");
        o.extend_from_slice(&t[m[2].unwrap()..m[3].unwrap()]);
        o.extend(cs(", $sp"));
        o
    });
    Some(Some(decimal(&text)))
}

fn word_target(text: &[char]) -> Option<Named<'_>> {
    let m = fullmatch(CLEAR_WORDS, 0, text)?;
    if m.g("ptr") == m.g("count") || m.g("loop") == m.g("idle") {
        return None;
    }
    let (frame, count) = (n(&m, "frame")?, n(&m, "length")?);
    (frame % 8 == 0 && 0 < count && count <= frame.div_euclid(4)).then_some(m)
}

/// `word_clear_applies(asm)`. `None`: Python raises.
pub fn word_clear_applies(asm: &[char]) -> Option<bool> {
    let Some(text) = word_text(asm)? else { return Some(false) };
    Some(word_target(&text).is_some())
}

/// `rewrite_word_clear(source, name, asm, header='')`. Outer `None`: Python raises.
pub fn rewrite_word_clear(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Option<Text>> {
    let local = "__repair_clear_words";
    let mut both = source.to_vec();
    both.extend_from_slice(header);
    if !contains(source, "sp;") || contains(&both, local) {
        return Some(None);
    }
    let Some(text) = word_text(asm)? else { return Some(None) };
    let Some(target) = word_target(&text) else { return Some(None) };
    let Some(part) = view(source, name) else { return Some(None) };
    if super::pattern_repairs::re(&format!(r"\bvoid\s+{}\s*\(void\)\s*$", st(&escape(name)))).search(&part.clean[..part.opening], 0).is_none() {
        return Some(None);
    }
    let length = target.s("length");
    let template = format!("s32 *@ptr; s32 @left; @ptr = sp; @left = {length}; do {{ *@ptr = 0; @left -= 1; @ptr += 4; }} while (@left != 0); do {{ }} while (1 != 0);");
    let (start, end) = body_of(&part);
    if end == usize::MAX {
        return None;
    }
    let body = replace_all(&words(&decimal(&part.clean[start..end])), "do {} while", "do { } while");
    let rx = super::rx(&[&cs("(?:"), &cs(&shape_pattern(&template, &[])), &cs(r")\Z")], 0);
    let Some(m) = rx.match_at(&body, 0) else { return Some(None) };
    let get = |k: &str| {
        let i = rx.names[k];
        st(&body[m[2 * i].unwrap()..m[2 * i + 1].unwrap()])
    };
    let (ptr, left) = (get("ptr"), get("left"));
    if ptr == left {
        return Some(None);
    }
    let frame = n(&target, "frame")?;
    let rep = format!(
        "\n    s32 {local}[{}];\n    s32 *{ptr};\n    s32 {left};\n\n    {ptr} = {local};\n    {left} = {length};\n    do {{\n        *{ptr} = 0;\n        {left} -= 1;\n        {ptr} += 1;\n    }} while ({left} != 0);\n    {left} = 1;\n    do {{ }} while ({left} != 0);\n",
        frame / 4
    );
    Some(Some(edit(source, &[(start, end, cs(&rep))])))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let _ = (slice, normal_text);
    let rw = |f: fn(&[char], &[char], &[char], &[char]) -> Option<Option<Text>>| -> String {
        if a[..4].iter().any(|x| *x == "none") {
            return "ni".into();
        }
        f(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])).map_or("ni".into(), |x| opt(x, |t| s(&t)))
    };
    let ap = |f: fn(&[char]) -> Option<bool>| -> String {
        if a[0] == "none" {
            return "ni".into();
        }
        f(&text(a[0])).map_or("ni".into(), b)
    };
    match name {
        "stack_fill_drafts.applies" => Some(ap(applies)),
        "stack_fill_drafts.ascending_applies" => Some(ap(ascending_applies)),
        "stack_fill_drafts.word_clear_applies" => Some(ap(word_clear_applies)),
        "stack_fill_drafts.rewrite" => Some(rw(rewrite)),
        "stack_fill_drafts.rewrite_ascending" => Some(rw(rewrite_ascending)),
        "stack_fill_drafts.rewrite_word_clear" => Some(rw(rewrite_word_clear)),
        _ => None,
    }
}
