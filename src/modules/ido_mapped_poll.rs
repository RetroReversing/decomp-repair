//! ido_mapped_poll.py: recover a volatile poll followed by a read through a mapped address.
//! `resolve` is a closure (the dispatch takes a `{symbol: address}` table and a flag saying a callable was given; the Python
//! stand-in is `table.get`, see tests/modgen/ido_mapped_poll.py). `None` (`ni`): only where Python raises (`abi_register_names`
//! handing back, a mask beyond `i128`). Also exports [`Named`], a named-group view of a match, for the sibling ports.
use super::csource::sub_with;
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::mips::{abi_register_names, hex_to_decimal};
use super::pattern_repairs::{close, contains, re, re_m, slice};
use super::{cs, escape, rx};
use crate::scan::py_isspace;

type Text = Vec<char>;

/// A match of a pattern with named groups: `text` is what was searched.
pub struct Named<'a> {
    pub text: &'a [char],
    pub m: Vec<Option<usize>>,
    pub names: std::collections::HashMap<String, usize>,
}

impl<'a> Named<'a> {
    /// `match[name]`: the group's text, `None` when it did not take part.
    pub fn get(&self, name: &str) -> Option<&'a [char]> {
        let k = *self.names.get(name)?;
        Some(&self.text[self.m[2 * k]?..self.m[2 * k + 1]?])
    }
    /// `match[name]` for a group that always takes part.
    pub fn g(&self, name: &str) -> &'a [char] {
        self.get(name).unwrap()
    }
    pub fn s(&self, name: &str) -> String {
        self.g(name).iter().collect()
    }
    /// `match.start(name)`, `match.end(name)`.
    pub fn span(&self, name: &str) -> (usize, usize) {
        let k = self.names[name];
        (self.m[2 * k].unwrap(), self.m[2 * k + 1].unwrap())
    }
    /// `match.start()`, `match.end()`.
    pub fn whole(&self) -> (usize, usize) {
        (self.m[0].unwrap(), self.m[1].unwrap())
    }
}

/// `pattern.fullmatch(text)` (`flags`: the `re` flags), with named groups.
pub fn fullmatch<'a>(pattern: &str, flags: u32, text: &'a [char]) -> Option<Named<'a>> {
    let r = rx(&[&cs("(?:"), &cs(pattern), &cs(r")\Z")], flags);
    let m = r.match_at(text, 0)?;
    Some(Named { text, m, names: r.names.clone() })
}

/// `pattern.search(text)` with named groups, from `pos`.
pub fn search<'a>(pattern: &str, flags: u32, text: &'a [char], pos: usize) -> Option<Named<'a>> {
    let r = rx(&[&cs(pattern)], flags);
    let m = r.search(text, pos)?;
    Some(Named { text, m, names: r.names.clone() })
}

/// `' '.join(text.split())`.
pub fn words(t: &[char]) -> Text {
    t.split(|c| py_isspace(*c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(&' ')
}

/// `_decimal(text)`: `0x...` literals in decimal.
pub fn decimal(text: &[char]) -> Text {
    sub_with(&re(r"(?<!\w)0x[0-9a-fA-F]+\b"), text, |t, m| cs(&hex_to_decimal(&t[m[0].unwrap() + 2..m[1].unwrap()])))
}

/// `textwrap.indent(text, prefix)`: the prefix goes on every line that has a non-space character.
pub fn indent(text: &[char], prefix: &str) -> Text {
    let mut out = vec![];
    let mut first = true;
    for line in text.split(|&c| c == '\n') {
        if !first {
            out.push('\n');
        }
        first = false;
        if line.iter().any(|&c| !py_isspace(c)) {
            out.extend(prefix.chars());
        }
        out.extend_from_slice(line);
    }
    out
}

/// The shared first step of the `_target` functions: `_decimal('\n'.join(' '.join(line.split()) for line in _lines(asm)
/// if not line.startswith(('glabel ', 'endlabel '))))`. `None`: `abi_register_names` hands back (Python would raise).
pub fn normal_text(asm: &[char]) -> Option<Text> {
    let named = abi_register_names(asm)?;
    let comments = re(r"/\*.*?\*/|#.*");
    let mut rows: Vec<Text> = vec![];
    for raw in super::csource::splitlines(&named) {
        let l = super::pattern_repairs::lstrip(super::pattern_repairs::rstrip(&super::csource::sub(&comments, raw, &[]))).to_vec();
        if l.is_empty() || l.starts_with(&cs("glabel ")) || l.starts_with(&cs("endlabel ")) {
            continue;
        }
        rows.push(words(&l));
    }
    Some(decimal(&rows.join(&'\n')))
}

fn target(asm: &[char]) -> Option<Option<Text>> {
    if asm.is_empty() || !contains(asm, "andi") || !contains(asm, "%lo") {
        return Some(None);
    }
    Some(Some(normal_text(asm)?))
}

fn target_pattern() -> String {
    [
        r"lui \$t6, %hi\((?P<status>@I)\)\nlw \$a2, %lo\((?P=status)\)\(\$t6\)\n",
        r"addiu \$sp, \$sp, -8\nandi \$t7, \$a2, (?P<mask>\d+)\n",
        r"beqz \$t7, (?P<ready>\.L\w+)\nnop\n(?P<poll>\.L\w+):\n",
        r"lui \$t8, %hi\((?P=status)\)\nlw \$a2, %lo\((?P=status)\)\(\$t8\)\n",
        r"andi \$t9, \$a2, (?P=mask)\nbnez \$t9, (?P=poll)\nnop\n(?P=ready):\n",
        r"lui \$t0, (?:\(0 >> 16\)|0)\nlw \$t0, 0\(\$t0\)\n",
        r"lui \$at, %hi\((?P<segment>@I)\)\nor \$v0, \$zero, \$zero\n",
        r"or \$t1, \$t0, \$a0\nor \$t2, \$t1, \$at\n",
        r"lw \$t3, %lo\((?P=segment)\)\(\$t2\)\naddiu \$sp, \$sp, 8\njr \$ra\nsw \$t3, 0\(\$a1\)",
    ]
    .concat()
    .replace("@I", IDENT)
}

/// `_target(asm)`: the match, or `None`; the outer `None`: Python would raise.
fn matched(text: &[char]) -> Option<Named<'_>> {
    let hit = fullmatch(&target_pattern(), 0, text)?;
    let mask: Option<i128> = hit.s("mask").parse().ok();
    // a mask beyond i128 is far past 0xFFFF: `0 < mask <= 0xFFFF` is false for it
    if hit.get("ready") != hit.get("poll") && mask.is_some_and(|m| 0 < m && m <= 0xFFFF) { Some(hit) } else { None }
}

/// `applies(asm)`. `None`: Python raises.
pub fn applies(asm: &[char]) -> Option<bool> {
    let Some(text) = target(asm)? else { return Some(false) };
    Some(matched(&text).is_some())
}

/// `rewrite(source, name, asm, header='', resolve=None)`. The outer `None`: Python raises.
pub fn rewrite(source: &[char], name: &[char], asm: &[char], header: &[char], resolve: Option<&dyn Fn(&[char]) -> Option<i128>>) -> Option<Option<Text>> {
    if source.is_empty() || resolve.is_none() || !contains(source, "return 0;") {
        return Some(None);
    }
    let resolve = resolve.unwrap();
    let Some(text) = target(asm)? else { return Some(None) };
    let Some(target) = matched(&text) else { return Some(None) };
    let (status, segment) = (resolve(target.g("status")), resolve(target.g("segment")));
    let zero = cs("D_00000000");
    let (Some(status), Some(segment)) = (status, segment) else { return Some(None) };
    if resolve(&zero) != Some(0) || !(0xA0000000..=0xBFFFFFFC).contains(&status) || status % 4 != 0 || ![0x80000000, 0xA0000000].contains(&segment) {
        return Some(None);
    }
    let Some(part) = view(source, name) else { return Some(None) };
    let Some(closing) = close(&part.clean, part.opening, '{', '}') else { return Some(None) };
    let mut both = source.to_vec();
    both.extend_from_slice(header);
    if contains(&both, "_m2c_mapped_") {
        return Some(None);
    }
    let head = &part.clean[..part.opening];
    let sig = search(&format!(r"\bs32\s+{}\s*\(\s*u32\s+(?P<addr>{IDENT}),\s*u32\s*\*\s*(?P<out>{IDENT})\)\s*$", pstr(&escape(name))), 0, head, 0);
    let Some(sig) = sig else { return Some(None) };
    let (flag, upper) = (pstr(&escape(target.g("status"))), pstr(&escape(target.g("segment"))));
    let (arg, dest) = (sig.s("addr"), sig.s("out"));
    let body = words(slice(&part.clean, part.opening + 1, closing - 1));
    let draft = fullmatch(
        &format!(
            r"if \({flag} & (?P<mask>{NUMBER})\) \{{ do \{{ \}} while \({flag} & (?P=mask)\); \}} \*{dest} = \*\(\*(?:NULL|\(\(void\s*\*\)\s*0\)) \| {arg} \| \(s32\) &{upper}\); return 0;"
        ),
        0,
        &body,
    );
    let Some(draft) = draft else { return Some(None) };
    let tmask: i128 = target.s("mask").parse().unwrap();
    if integer(draft.g("mask")) != Some(tmask) {
        return Some(None);
    }
    let sig_start = sig.whole().0;
    let mut declaration = String::new();
    let mut known = header.to_vec();
    known.extend_from_slice(&part.clean[..sig_start]);
    if re(r"\bD_00000000\b").search(&known, 0).is_none() {
        declaration = "extern u32 D_00000000;\n\n".into();
    } else if re(r"\b(?:extern\s+)?(?:u32|unsigned int)\s+D_00000000\s*;").search(&known, 0).is_none() {
        return Some(None);
    }
    let access = format!("*(volatile u32 *)0x{status:08X}U");
    let mask = draft.s("mask");
    let (dest, arg) = (dest.as_str(), arg.as_str());
    let replacement = format!(
        "char _m2c_mapped_pad[4];\nregister u32 _m2c_mapped_status;\n\n_m2c_mapped_status = {access};\nif (_m2c_mapped_status & {mask}) {{\n    do {{\n        _m2c_mapped_status = {access};\n    }} while (_m2c_mapped_status & {mask});\n}}\n*{dest} = *(u32 *)((D_00000000 | {arg}) | 0x{segment:08X}U);\nreturn 0;"
    );
    let mut ins = vec!['\n'];
    ins.extend(indent(&cs(&replacement), "    "));
    ins.push('\n');
    let mut changes = vec![(sig_start, sig_start, cs(&declaration)), (part.opening + 1, closing - 1, ins)];
    let clean_head = &part.clean[..sig_start];
    for symbol in [&flag, &upper] {
        let found = re_m(&format!(r"^extern\s+(?:M2C_UNK|s32)\s+{symbol};[ \t]*\n")).search(clean_head, 0);
        if let Some(mm) = found {
            if re(&format!(r"\b{symbol}\b")).search(slice(&part.clean, closing, part.clean.len()), 0).is_none() {
                changes.push((mm[0].unwrap(), mm[1].unwrap(), vec![]));
            }
        }
    }
    Some(Some(edit(source, &changes)))
}

fn pstr(t: &[char]) -> String {
    t.iter().collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_mapped_poll.applies" => {
            if a[0] == "none" {
                return Some("ni".into());
            }
            Some(applies(&text(a[0])).map_or("ni".into(), b))
        }
        "ido_mapped_poll.rewrite" => {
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
