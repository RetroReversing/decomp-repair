//! kmc_cartridge_io.py: give KMC cartridge status polls and their following accesses volatile types.
//! `resolve` is a closure (the dispatch takes a `{symbol: address}` table and a flag saying a callable was given; the Python
//! stand-in is `table.get`, see tests/modgen/kmc_cartridge_io.py). The outer `None` (`ni`): Python would raise.
use super::csource::blank;
use super::ido_mapped_poll::{fullmatch, normal_text, search, words, Named};
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::pattern_repairs::{close, contains, re, slice};
use super::{cs, escape};

type Text = Vec<char>;
type Resolve<'a> = &'a dyn Fn(&[char]) -> Option<i128>;

const IO: i128 = 0xA4600000;

const FIRST: &str = r"lui \$v0, \((?P<status>\d+) >> 16\)\nori \$v0, \$v0, \((?P=status) & 65535\)\n";
const LOOP: &str = r"andi \$v0, \$v0, (?P<busy>\d+)\nbeqz \$v0, (?P<ready>@L)\n";
const REREAD: &str = r"ori \$v1, \$v1, \((?P=status) & 65535\)\n(?P<poll>@L):\nlw \$v0, 0\(\$v1\)\nandi \$v0, \$v0, (?P=busy)\nbnez \$v0, (?P=poll)\nnop\n(?P=ready):\n";
const UPPER: &str = r"lui \$v1, \((?P=status) >> 16\)\n";

fn finish(p: String) -> String {
    p.replace("@L", r"\.L\w+").replace("@I", IDENT)
}

fn read_pattern() -> String {
    finish(
        [
            r"addiu \$sp, \$sp, -32\nsw \$s1, 20\(\$sp\)\naddu \$s1, \$a0, \$zero\n",
            r"sw \$s0, 16\(\$sp\)\naddu \$s0, \$a1, \$zero\n",
            r"bnez \$s0, (?P<checked>@L)\nsw \$ra, 24\(\$sp\)\n",
            r"lui \$a0, %hi\((?P<file>@I)\)\naddiu \$a0, \$a0, %lo\((?P=file)\)\n",
            r"lui \$a1, %hi\((?P<message>@I)\)\naddiu \$a1, \$a1, %lo\((?P=message)\)\n",
            r"jal (?P<call>@I)\naddiu \$a2, \$zero, (?P<line>\d+)\n(?P=checked):\n",
            FIRST,
            r"lw \$v0, 0\(\$v0\)\n",
            LOOP,
            UPPER,
            REREAD,
            r"lui \$v0, %hi\((?P<base>@I)\)\nlw \$v0, %lo\((?P=base)\)\(\$v0\)\n",
            r"lui \$v1, %hi\((?P<segment>@I)\)\nor \$v0, \$v0, \$s1\nor \$v0, \$v0, \$v1\n",
            r"lw \$v0, %lo\((?P=segment)\)\(\$v0\)\nsw \$v0, 0\(\$s0\)\naddu \$v0, \$zero, \$zero\n",
            r"lw \$ra, 24\(\$sp\)\nlw \$s1, 20\(\$sp\)\nlw \$s0, 16\(\$sp\)\njr \$ra\naddiu \$sp, \$sp, 32",
        ]
        .concat(),
    )
}

fn dma_pattern() -> String {
    finish(
        [
            r"addiu \$sp, \$sp, -32\nsw \$s0, 16\(\$sp\)\naddu \$s0, \$a0, \$zero\n",
            r"sw \$s1, 20\(\$sp\)\naddu \$s1, \$a1, \$zero\n",
            FIRST,
            r"sw \$ra, 28\(\$sp\)\nsw \$s2, 24\(\$sp\)\nlw \$v0, 0\(\$v0\)\naddu \$a0, \$a2, \$zero\n",
            LOOP,
            r"addu \$s2, \$a3, \$zero\n",
            UPPER,
            REREAD,
            r"jal (?P<call>@I)\nnop\n",
            r"lui \$a2, \((?P<offset>\d+) >> 16\)\nori \$a2, \$a2, \((?P=offset) & 65535\)\n",
            r"lui \$a1, \((?P<mask>\d+) >> 16\)\n",
            r"lui \$v1, %hi\((?P<base>@I)\)\nlw \$v1, %lo\((?P=base)\)\(\$v1\)\n",
            r"ori \$a1, \$a1, \((?P=mask) & 65535\)\n",
            r"lui \$a0, %hi\((?P<dest>@I)\)\nsw \$v0, %lo\((?P=dest)\)\(\$a0\)\n",
            r"or \$v1, \$v1, \$s1\nand \$v1, \$v1, \$a1\nsw \$v1, 0\(\$a2\)\n",
            r"beqz \$s0, (?P<write_case>@L)\naddiu \$v0, \$zero, 1\n",
            r"beq \$s0, \$v0, (?P<read_case>@L)\nlui \$v1, \((?P<read>\d+) >> 16\)\n",
            r"j (?P<exit>@L)\naddiu \$v0, \$zero, -1\n(?P=write_case):\n",
            r"lui \$v1, \((?P<write>\d+) >> 16\)\nj (?P<commit>@L)\nori \$v1, \$v1, \((?P=write) & 65535\)\n",
            r"(?P=read_case):\nori \$v1, \$v1, \((?P=read) & 65535\)\n(?P=commit):\n",
            r"addiu \$v0, \$s2, -1\nsw \$v0, 0\(\$v1\)\naddu \$v0, \$zero, \$zero\n",
            r"(?P=exit):\nlw \$ra, 28\(\$sp\)\nlw \$s2, 24\(\$sp\)\nlw \$s1, 20\(\$sp\)\n",
            r"lw \$s0, 16\(\$sp\)\njr \$ra\naddiu \$sp, \$sp, 32",
        ]
        .concat(),
    )
}

fn poll_source() -> String {
    format!(r"if \(\*\(s32 \*\)(?P<status>{NUMBER}) & (?P<busy>{NUMBER})\) \{{ do \{{\s*\}} while \(\*\(void \*\)(?P=status) & (?P=busy)\); \}} ")
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `_target(asm)` as (is the read pattern, normalised text); outer `None`: Python raises.
fn text_of(asm: &[char]) -> Option<Option<Text>> {
    let upper: Text = asm.iter().flat_map(|c| c.to_uppercase()).collect();
    if asm.is_empty() || !contains(asm, "andi") || !contains(asm, "jal") || !contains(&upper, "0XA460") {
        return Some(None);
    }
    Some(Some(normal_text(asm)?))
}

fn find(text: &[char]) -> Option<(bool, Named<'_>)> {
    for (is_read, pattern) in [(true, read_pattern()), (false, dma_pattern())] {
        if let Some(m) = fullmatch(&pattern, 0, text) {
            let status: i128 = m.s("status").parse().ok()?;
            let busy: Option<i128> = m.s("busy").parse().ok();
            if status == IO + 16 && busy.is_some_and(|b| (1..65536).contains(&b)) {
                let mut names: Vec<(&String, &usize)> = m.names.iter().collect();
                names.sort_by_key(|(_, &i)| i);
                let labels: Vec<&[char]> = names.iter().filter_map(|(n, _)| m.get(n)).filter(|v| v.starts_with(&['.', 'L'])).collect();
                let distinct: std::collections::BTreeSet<&&[char]> = labels.iter().collect();
                if distinct.len() == labels.len() {
                    return Some((is_read, m));
                }
            }
        }
    }
    None
}

/// `applies(asm)`. `None`: Python raises.
pub fn applies(asm: &[char]) -> Option<bool> {
    let Some(text) = text_of(asm)? else { return Some(false) };
    Some(find(&text).is_some())
}

fn poll(t: &Named) -> String {
    format!("while (*(volatile u32 *)0x{:08X}U & {}U) {{}}", t.s("status").parse::<i128>().unwrap(), t.s("busy"))
}

/// `rewrite(source, name, asm, header='', resolve=None)`. Outer `None`: Python raises.
pub fn rewrite(source: &[char], name: &[char], asm: &[char], header: &[char], resolve: Option<Resolve>) -> Option<Option<Text>> {
    let Some(resolve) = resolve else { return Some(None) };
    let mut both = source.to_vec();
    both.extend_from_slice(header);
    if source.is_empty() || !contains(source, "*(void *)") || contains(&both, "_m2c_cart_") {
        return Some(None);
    }
    let Some(text) = text_of(asm)? else { return Some(None) };
    let Some((is_read, witness)) = find(&text) else { return Some(None) };
    let Some(part) = view(source, name) else { return Some(None) };
    let Some(closing) = close(&part.clean, part.opening, '{', '}') else { return Some(None) };
    let head = &part.clean[..part.opening];
    let body = words(slice(&part.clean, part.opening + 1, closing - 1));
    let mut declarations = String::new();
    let replacement;
    if is_read {
        let mut r = read_body(name, head, &body, &witness, resolve)?;
        if r.is_none() {
            let raw = slice(source, part.opening + 1, closing - 1);
            let mut known = header.to_vec();
            known.extend_from_slice(head);
            if let Some((restored_body, decls)) = diagnostic_symbols(raw, &witness, &known, resolve) {
                declarations = decls;
                r = read_body(name, head, &restored_body, &witness, resolve)?;
            }
        }
        replacement = r;
    } else {
        replacement = dma_body(name, head, &body, &witness, resolve)?;
    }
    let Some(replacement) = replacement else { return Some(None) };
    let mut changes = vec![(part.opening + 1, closing - 1, cs(&replacement))];
    if !declarations.is_empty() {
        let sig = search(&format!(r"\bs32\s+{}\s*\([^()]*\)\s*$", st(&escape(name))), 0, head, 0)?;
        let at = sig.whole().0;
        changes.push((at, at, cs(&format!("{declarations}\n"))));
    }
    Some(Some(edit(source, &changes)))
}

/// `_diagnostic_symbols(body, target, known, resolve)`: the body with the strings replaced, and extern declarations.
fn diagnostic_symbols(body: &[char], target: &Named, known: &[char], resolve: Resolve) -> Option<(Text, String)> {
    let (file, message) = (target.s("file"), target.s("message"));
    if [&file, &message].iter().any(|s| resolve(&cs(s)).is_none()) {
        return None;
    }
    let literal = r#""(?:[^"\\\n]|\\.)*""#;
    let call = st(target.g("call"));
    let hit = search(&format!(r"\b{}\(\s*{literal}\s*,\s*{literal}\s*,", st(&escape(&cs(&call)))), 0, body, 0)?;
    let (a, b) = hit.whole();
    let mut patched = body[..a].to_vec();
    patched.extend(cs(&format!("{call}(&{file}, &{message},")));
    patched.extend_from_slice(&body[b..]);
    let mut decls = String::new();
    let mut seen: Vec<&String> = vec![];
    for symbol in [&file, &message] {
        if seen.contains(&symbol) {
            continue;
        }
        seen.push(symbol);
        if re(&format!(r"\b{}\b", st(&escape(&cs(symbol))))).search(known, 0).is_none() {
            decls.push_str(&format!("extern s32 {symbol};\n"));
        }
    }
    Some((words(&blank(&patched)), decls))
}

fn read_body(name: &[char], head: &[char], body: &[char], target: &Named, resolve: Resolve) -> Option<Option<String>> {
    let sig = search(&format!(r"\bs32\s+{}\(s32 (?P<addr>{IDENT}), s32 \*(?P<out>{IDENT})\)\s*$", st(&escape(name))), 0, head, 0);
    let Some(sig) = sig else { return Some(None) };
    if resolve(target.g("segment")) != Some(0xA0000000) {
        return Some(None);
    }
    let (addr, out) = (sig.s("addr"), sig.s("out"));
    let (call, file, message, base, seg) = (target.s("call"), target.s("file"), target.s("message"), target.s("base"), target.s("segment"));
    let pattern = format!(
        r"if \({out} == NULL\) \{{ {call}\(&{file}, &{message}, (?P<line>{NUMBER})\); \}} {}\*{out} = \*\({base} \| {addr} \| \(s32\) &{seg}\); return 0;",
        poll_source()
    );
    let Some(draft) = fullmatch(&pattern, 0, body) else { return Some(None) };
    for key in ["status", "busy", "line"] {
        let want: i128 = target.s(key).parse().ok()?;
        if integer(draft.g(key))? != want {
            return Some(None);
        }
    }
    let line = draft.s("line");
    let p = poll(target);
    Some(Some(format!(
        "\n    s32 *_m2c_cart_dest;\n    s32 _m2c_cart_offset;\n\n    _m2c_cart_offset = {addr};\n    _m2c_cart_dest = {out};\n    if (_m2c_cart_dest == NULL) {{\n        {call}(&{file}, &{message}, {line});\n    }}\n    {p}\n    *_m2c_cart_dest = *(s32 *)(({base} | _m2c_cart_offset) | 0xA0000000U);\n    do {{ }} while (0);\n    return 0;\n"
    )))
}

fn dma_body(name: &[char], head: &[char], body: &[char], target: &Named, resolve: Resolve) -> Option<Option<String>> {
    let sig = search(
        &format!(
            r"\bs32\s+{}\(s32 (?P<dir>{IDENT}), s32 (?P<offset>{IDENT}), (?:M2C_UNK|void \*)\s*(?P<addr>{IDENT}), s32 (?P<length>{IDENT})\)\s*$",
            st(&escape(name))
        ),
        0,
        head,
        0,
    );
    let Some(sig) = sig else { return Some(None) };
    let num = |k: &str| target.s(k).parse::<i128>().ok();
    if resolve(target.g("dest")) != Some(IO) || (num("offset")?, num("read")?, num("write")?) != (IO + 4, IO + 8, IO + 12) {
        return Some(None);
    }
    let (call, base) = (target.s("call"), target.s("base"));
    let dest = target.s("dest");
    let (direction, offset, addr, length) = (sig.s("dir"), sig.s("offset"), sig.s("addr"), sig.s("length"));
    let pattern = format!(
        r"s32 \*(?P<reg>{IDENT}); {}{dest} = {call}\({addr}\); \*\(s32 \*\)(?P<offset>{NUMBER}) = \({base} \| {offset}\) & (?P<mask>{NUMBER}); switch \({direction}\) \{{ case 0: (?P=reg) = \(s32 \*\)(?P<write>{NUMBER}); (?P<join>{IDENT}): \*(?P=reg) = {length} - 1; return 0; case 1: (?P=reg) = \(s32 \*\)(?P<read>{NUMBER}); goto (?P=join); default: return -1; \}}",
        poll_source()
    );
    let Some(draft) = fullmatch(&pattern, 0, body) else { return Some(None) };
    for key in ["status", "busy", "offset", "mask", "read", "write"] {
        let want: i128 = target.s(key).parse().ok()?;
        if integer(draft.g(key))? != want {
            return Some(None);
        }
    }
    let p = poll(target);
    let (doff, mask, write, read) = (draft.s("offset"), draft.s("mask"), draft.s("write"), draft.s("read"));
    Some(Some(format!(
        "\n    volatile u32 *_m2c_cart_length;\n\n    {p}\n    *(volatile u32 *)0x{IO:08X}U = {call}({addr});\n    *(volatile u32 *){doff} = ({base} | {offset}) & {mask};\n    switch ({direction}) {{\n    case 0:\n        _m2c_cart_length = (volatile u32 *){write};\n        break;\n    case 1:\n        _m2c_cart_length = (volatile u32 *){read};\n        break;\n    default:\n        return -1;\n    }}\n    *_m2c_cart_length = {length} - 1;\n    return 0;\n"
    )))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "kmc_cartridge_io.applies" => Some(if a[0] == "none" { "ni".into() } else { applies(&text(a[0])).map_or("ni".into(), b) }),
        "kmc_cartridge_io.rewrite" => {
            if a[..4].iter().any(|x| *x == "none") || !a[4].starts_with('[') {
                return Some("ni".into());
            }
            let table: Vec<(Text, i128)> = items(a[4]).iter().map(|p| { let it = items(p); (text(it[0]), it[1].parse().unwrap()) }).collect();
            let f = move |n: &[char]| table.iter().find(|(k, _)| k == n).map(|(_, v)| *v);
            let (src, nm, asm, hd) = (text(a[0]), text(a[1]), text(a[2]), text(a[3]));
            let r = if a[5] == "1" { rewrite(&src, &nm, &asm, &hd, Some(&f)) } else { rewrite(&src, &nm, &asm, &hd, None) };
            Some(r.map_or("ni".into(), |x| opt(x, |t| s(&t))))
        }
        _ => None,
    }
}
