//! relocated_global_update.py: recover a standalone word when m2c turns a relocated update into a field.
//! `resolve` (symbol -> address) is a closure here; the generator's `WRAPPERS` stand-in is `dict(table).get` (see
//! tests/modgen/relocated_global_update.py). Python's `int` refusing a literal (`integer` here is `None`) is `ni`.
use super::csource::{blank, find, strip};
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::measured_stack_drafts::lines_of;
use super::mips::abi_register_names;
use super::mips_addresses::resolved;
use super::mips_returns::instructions as listing_text;
use super::pattern_repairs::{finditer, re, re_m};
use super::scaffold_strip;
use super::sdk_io_repairs::instructions;
use super::target_call_arity_repairs::instructions as asm_instructions;
use super::{cs, escape};
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::sync::OnceLock;

type Text = Vec<char>;
type Hit = Vec<Option<usize>>;
type R<T> = Result<T, ()>;
type Resolve<'a> = Option<&'a dyn Fn(&[char]) -> Option<i128>>;

fn txt(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    txt(&escape(t))
}

fn pat(p: &str) -> String {
    p.replace("@I", IDENT).replace("@N", NUMBER)
}

fn compiled(cell: &'static OnceLock<Regex>, p: &str, multiline: bool) -> &'static Regex {
    cell.get_or_init(|| if multiline { re_m(&pat(p)) } else { re(&pat(p)) })
}

fn full(p: &str) -> Regex {
    re(&format!("(?:{})\\Z", pat(p)))
}

/// Group `k` (a name) of a match.
struct M<'a> {
    r: &'a Regex,
    t: &'a [char],
    m: Hit,
}

impl<'a> M<'a> {
    fn get(&self, k: &str) -> Option<&'a [char]> {
        let i = *self.r.names.get(k).unwrap();
        match (self.m[2 * i], self.m[2 * i + 1]) {
            (Some(a), Some(b)) => Some(&self.t[a..b]),
            _ => None,
        }
    }
    fn must(&self, k: &str) -> &'a [char] {
        self.get(k).unwrap()
    }
    fn span(&self, k: &str) -> (usize, usize) {
        let i = *self.r.names.get(k).unwrap();
        (self.m[2 * i].unwrap(), self.m[2 * i + 1].unwrap())
    }
    fn start(&self) -> usize {
        self.m[0].unwrap()
    }
    fn end(&self) -> usize {
        self.m[1].unwrap()
    }
}

fn int(t: &[char]) -> R<i128> {
    integer(t).ok_or(())
}

fn int_or_zero(t: Option<&[char]>) -> R<i128> {
    match t {
        Some(x) if !x.is_empty() => int(x),
        _ => Ok(0),
    }
}

fn joined_words(t: &[char]) -> Text {
    let mut out = vec![];
    let mut first = true;
    for w in t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()) {
        if !first {
            out.push(' ');
        }
        first = false;
        out.extend_from_slice(w);
    }
    out
}

/// `f'{op} {" ".join(args.split())}'` for each instruction of the register-named assembly.
fn op_lines(asm: &[char]) -> R<Vec<Text>> {
    let named = abi_register_names(asm).ok_or(())?;
    Ok(asm_instructions(&named)
        .into_iter()
        .map(|(op, args)| {
            let mut l = cs(&op);
            l.push(' ');
            l.extend(joined_words(&args));
            l
        })
        .collect())
}

fn join_nl(lines: &[Text]) -> Text {
    let mut out = vec![];
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.extend_from_slice(l);
    }
    out
}

fn words_bytes(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_be_bytes()).collect()
}

fn addr_at(code: &[u8], at: usize) -> Option<i64> {
    resolved(code, true).into_iter().find(|(o, _)| *o == at).map(|(_, a)| a)
}

fn contains(hay: &[char], needle: &str) -> bool {
    let n = cs(needle);
    hay.windows(n.len()).any(|w| w == n.as_slice())
}

fn rfind_brace(clean: &[char], start: usize, end: usize) -> Option<usize> {
    (start..end.min(clean.len())).rev().find(|&i| clean[i] == '}')
}

/// `pattern.fullmatch(text, pos, endpos)` / `.match(text, pos, endpos)`: the slice is cut at `endpos`.
fn at_span<'a>(r: &'a Regex, t: &'a [char], pos: usize, endpos: usize) -> Option<M<'a>> {
    let cut = &t[..endpos.min(t.len())];
    if pos > cut.len() {
        return None;
    }
    r.match_at(cut, pos).map(|m| M { r, t, m })
}

fn direct_word(source: &[char], name: &[char], header: &[char], resolve: &dyn Fn(&[char]) -> Option<i128>, address: i128, accesses: &[(usize, usize)]) -> R<Option<Text>> {
    let alias = format!("D_{:08X}", address);
    let hay: Text = [source, &['\n'][..], header].concat();
    if !(0..=0xFFFF_FFFF).contains(&address)
        || address % 4 != 0
        || resolve(&cs(&alias)) != Some(address)
        || re(&format!(r"\b{alias}\b")).search(&hay, 0).is_some()
    {
        return Ok(None);
    }
    let definition = find(source, name).ok_or(())?.0;
    let mut edits = vec![(definition, definition, cs(&format!("extern s32 {alias};\n\n")))];
    for &(a, b) in accesses {
        edits.push((a, b, cs(&alias)));
    }
    Ok(Some(edit(source, &edits)))
}

const TARGET: &str = r"lui \$v0, %hi\((?P<base>@I)(?: \+ (?P<offset>@N))?\)
lw \$v0, %lo\((?P=base)(?(offset) \+ (?P=offset))\)\(\$v0\)
lui \$v1, \((?P<multiplier>@N) >> 16\)
ori \$v1, \$v1, \((?P=multiplier) & 0xFFFF\)
mult \$v0, \$v1
mflo \$v0
addiu \$v1, \$v0, (?P<increment>@N)
addiu \$v0, \$v0, (?P<result>@N)
sra \$v0, \$v0, (?P<shift>@N)
lui \$at, %hi\((?P=base)(?(offset) \+ (?P=offset))\)
sw \$v1, %lo\((?P=base)(?(offset) \+ (?P=offset))\)\(\$at\)
jr \$ra
andi \$v0, \$v0, (?P<mask>@N)";

const DRAFT: &str = r"\s*s32 (?P<product>@I);\s*(?P=product) = (?P<read>M2C_FIELD\(&(?P<base>@I), s32 \*, (?P<offset>@N)\)) \* (?P<multiplier>@N);\s*(?P<write>(?P=read)) = \(s32\) \((?P=product) \+ (?P<increment>@N)\);\s*return \(\(s32\) \((?P=product) \+ (?P<result>@N)\) >> (?P<shift>@N)\) & (?P<mask>@N);\s*";

fn target_of(asm: &[char]) -> R<Option<(Regex, Text, Hit)>> {
    if !contains(asm, "mflo") || !contains(asm, "andi") || !contains(asm, "%hi(") {
        return Ok(None);
    }
    let text = join_nl(&op_lines(asm)?);
    static R: OnceLock<Regex> = OnceLock::new();
    let r = R.get_or_init(|| full(TARGET)).clone();
    let m = r.match_at(&text, 0);
    Ok(m.map(|m| (r, text, m)))
}

/// `applies(asm)`.
pub fn applies(asm: &[char]) -> R<bool> {
    Ok(target_of(asm)?.is_some())
}

/// `rewrite(source, name, asm, header='', resolve=None)`.
pub fn rewrite(source: &[char], name: &[char], asm: &[char], header: &[char], resolve: Resolve) -> R<Option<Text>> {
    let Some(resolve) = resolve else { return Ok(None) };
    if !contains(source, "M2C_FIELD") {
        return Ok(None);
    }
    let Some((tr, tt, tm)) = target_of(asm)? else { return Ok(None) };
    let target = M { r: &tr, t: &tt, m: tm };
    let Some(part) = view(source, name) else { return Ok(None) };
    if re(&format!(r"\bs32\s+{}\(void\)\s*$", esc(name))).search(&part.clean[..part.opening], 0).is_none() {
        return Ok(None);
    }
    let start = part.opening + 1;
    let stop = rfind_brace(&part.clean, start, part.end);
    let Some(stop) = stop else { return Ok(None) };
    static DR: OnceLock<Regex> = OnceLock::new();
    let dr = DR.get_or_init(|| full(DRAFT));
    let Some(draft) = at_span(dr, &part.clean, start, stop) else { return Ok(None) };
    for field in ["multiplier", "increment", "result", "shift", "mask"] {
        if int(draft.must(field))? != int(target.must(field))? {
            return Ok(None);
        }
    }
    let b0 = resolve(target.must("base"));
    let b1 = resolve(draft.must("base"));
    let (Some(b0), Some(b1)) = (b0, b1) else { return Ok(None) };
    let address = b0 + int_or_zero(target.get("offset"))?;
    if address != b1 + int(draft.must("offset"))? || !(0..=0xFFFF_FFFF).contains(&address) || address % 4 != 0 {
        return Ok(None);
    }
    let words = instructions(asm);
    if words.len() != 13 {
        return Ok(None);
    }
    let code = words_bytes(&words);
    if (addr_at(&code, 4), addr_at(&code, 40)) != (Some(address as i64), Some(address as i64)) {
        return Ok(None);
    }
    direct_word(source, name, header, resolve, address, &[draft.span("read"), draft.span("write")])
}

const COUNTDOWN: &str = r"^lui \$v0, %hi\((?P<base>@I)(?: \+ (?P<offset>@N))?\)
lw \$v0, %lo\((?P=base)(?(offset) \+ (?P=offset))\)\(\$v0\)
blez \$v0, (?P<nonpositive>\.L\w+)
nop
addiu \$v0, \$v0, -(?:1|0x1)
lui \$at, %hi\((?P=base)(?(offset) \+ (?P=offset))\)
j (?P<exit>\.L\w+)
sw \$v0, %lo\((?P=base)(?(offset) \+ (?P=offset))\)\(\$at\)
(?P=nonpositive):
bnez \$v0, (?P<skip>\.L\w+)
addiu \$v0, \$zero, -(?:1|0x1)
lui \$v1, %hi\((?P<obj>@I)(?: \+ (?P<objoff>@N))?\)
lw \$v1, %lo\((?P=obj)(?(objoff) \+ (?P=objoff))\)\(\$v1\)
lui \$at, %hi\((?P=base)(?(offset) \+ (?P=offset))\)
sw \$v0, %lo\((?P=base)(?(offset) \+ (?P=offset))\)\(\$at\)
sh \$zero, (?P<clear>@N)\(\$v1\)
(?P=skip):";

const COUNTDOWN_DRAFT: &str = r"\s*if \((?P<field>M2C_FIELD\(&(?P<base>@I), s32 \*, (?P<offset>@N)\)) > 0\) {\s*(?P=field) = \(s32\) \((?P=field) - 1\);\s*return;\s*}\s*if \((?P=field) == 0\) {\s*(?P=field) = -1;\s*M2C_FIELD\(M2C_FIELD\(&(?P<obj>@I), void \*\*, (?P<objoff>@N)\), s16 \*, (?P<clear>@N)\) = 0;\s*}";

fn countdown_target(asm: &[char]) -> R<Option<(Regex, Text, Hit)>> {
    if !contains(asm, "blez") || !contains(asm, "%hi(") {
        return Ok(None);
    }
    let rows = lines_of(asm).ok_or(())?;
    let lines: Vec<Text> = rows
        .iter()
        .filter(|l| !(l.starts_with(&cs("glabel ")) || l.starts_with(&cs("endlabel "))))
        .map(|l| joined_words(l))
        .collect();
    let text = join_nl(&lines);
    static R: OnceLock<Regex> = OnceLock::new();
    let r = compiled(&R, COUNTDOWN, true).clone();
    let Some(m) = r.match_at(&text, 0) else { return Ok(None) };
    let mm = M { r: &r, t: &text, m: m.clone() };
    let (a, b, c) = (mm.must("nonpositive"), mm.must("skip"), mm.must("exit"));
    if a == b || b == c || a == c {
        return Ok(None);
    }
    let tail = &text[mm.end()..];
    let exit_re = re_m(&format!(r"^{}:\njr \$ra\nnop$", esc(c)));
    if exit_re.search(tail, 0).is_none() {
        return Ok(None);
    }
    Ok(Some((r.clone(), text.clone(), m)))
}

/// `countdown_applies(asm)`.
pub fn countdown_applies(asm: &[char]) -> R<bool> {
    Ok(countdown_target(asm)?.is_some())
}

/// `rewrite_countdown(source, name, asm, header='', resolve=None)`.
pub fn rewrite_countdown(source: &[char], name: &[char], asm: &[char], header: &[char], resolve: Resolve) -> R<Option<Text>> {
    let Some(resolve) = resolve else { return Ok(None) };
    if !contains(source, "M2C_FIELD") {
        return Ok(None);
    }
    let Some((tr, tt, tm)) = countdown_target(asm)? else { return Ok(None) };
    let target = M { r: &tr, t: &tt, m: tm };
    let Some(part) = view(source, name) else { return Ok(None) };
    if re(&format!(r"\bvoid\s+{}\(void\)\s*$", esc(name))).search(&part.clean[..part.opening], 0).is_none() {
        return Ok(None);
    }
    static DR: OnceLock<Regex> = OnceLock::new();
    let dr = compiled(&DR, COUNTDOWN_DRAFT, false);
    let Some(draft) = at_span(dr, &part.clean, part.opening + 1, part.end) else { return Ok(None) };
    if int(draft.must("clear"))? != int(target.must("clear"))? {
        return Ok(None);
    }
    let address = |b: &M, key: &str, off: &str| -> R<Option<i128>> {
        match resolve(b.must(key)) {
            None => Ok(None),
            Some(base) => Ok(Some(base + int_or_zero(b.get(off))?)),
        }
    };
    let counter = address(&target, "base", "offset")?;
    let obj = address(&target, "obj", "objoff")?;
    let (Some(counter), Some(obj)) = (counter, obj) else { return Ok(None) };
    if obj == counter || counter != address(&draft, "base", "offset")?.unwrap_or(i128::MIN) {
        return Ok(None);
    }
    if Some(obj) != address(&draft, "obj", "objoff")? {
        return Ok(None);
    }
    let words = instructions(asm);
    if words.len() < 15 {
        return Ok(None);
    }
    for (high, low, opcode, expected) in [(0usize, 1usize, 35u32, counter), (5, 7, 43, counter), (10, 11, 35, obj), (12, 13, 43, counter)] {
        if words[high] >> 26 != 15 || words[low] >> 26 != opcode {
            return Ok(None);
        }
        let pair = words_bytes(&[words[high], words[low]]);
        if addr_at(&pair, 4).map(|a| a as i128) != Some(expected) {
            return Ok(None);
        }
    }
    let field = draft.must("field");
    let esc_field = re(&txt(&escape(field)));
    let region = &part.clean[..draft.end()];
    let accesses: Vec<(usize, usize)> =
        finditer(&esc_field, region, draft.start(), draft.end()).iter().map(|h| (h[0].unwrap(), h[1].unwrap())).collect();
    direct_word(source, name, header, resolve, counter, &accesses)
}

const RELOAD_WRAPPER: &str = r"addiu \$sp, \$sp, -(?P<frame>@N)
sw \$s0, (?P<saved>@N)\(\$sp\)
(?:move \$s0, \$a0|addu \$s0, \$a0, \$zero)
lui \$a0, %hi\((?P<base>@I)(?: \+ (?P<offset>@N))?\)
lw \$a0, %lo\((?P=base)(?(offset) \+ (?:(?P=offset)|\((?P=offset) & 0xFFFF\)))\)\(\$a0\)
sw \$ra, (?P<ret>@N)\(\$sp\)
jal (?P<first>@I)
addiu \$a1, \$zero, (?P<literal>@N)
lui \$a1, %hi\((?P=base)(?(offset) \+ (?P=offset))\)
lw \$a1, %lo\((?P=base)(?(offset) \+ (?:(?P=offset)|\((?P=offset) & 0xFFFF\)))\)\(\$a1\)
jal (?P<second>@I)
(?:move \$a0, \$s0|addu \$a0, \$s0, \$zero)
lw \$ra, (?P=ret)\(\$sp\)
lw \$s0, (?P=saved)\(\$sp\)
jr \$ra
addiu \$sp, \$sp, (?P=frame)";

fn count_sub(hay: &[char], needle: &str) -> usize {
    let n = cs(needle);
    let (mut i, mut c) = (0, 0);
    while i + n.len() <= hay.len() {
        if hay[i..i + n.len()] == n[..] {
            c += 1;
            i += n.len();
        } else {
            i += 1;
        }
    }
    c
}

fn reload_target(asm: &[char]) -> R<Option<(Regex, Text, Hit)>> {
    if count_sub(asm, "jal") != 2 || !contains(asm, "%hi(") {
        return Ok(None);
    }
    let text = join_nl(&op_lines(asm)?);
    static R: OnceLock<Regex> = OnceLock::new();
    let r = R.get_or_init(|| full(RELOAD_WRAPPER)).clone();
    Ok(r.match_at(&text, 0).map(|m| (r, text, m)))
}

/// `reload_applies(asm)`.
pub fn reload_applies(asm: &[char]) -> R<bool> {
    Ok(reload_target(asm)?.is_some())
}

/// `rewrite_reload_wrapper(source, name, asm, header='', resolve=None)`.
pub fn rewrite_reload_wrapper(source: &[char], name: &[char], asm: &[char], header: &[char], resolve: Resolve) -> R<Option<Text>> {
    let Some(resolve) = resolve else { return Ok(None) };
    if !contains(source, "M2C_FIELD") {
        return Ok(None);
    }
    let Some((tr, tt, tm)) = reload_target(asm)? else { return Ok(None) };
    let target = M { r: &tr, t: &tt, m: tm };
    let Some(part) = view(source, name) else { return Ok(None) };
    let sig = re(&pat(&format!(r"\bvoid\s+{}\s*\(\s*s32\s+(?P<arg>@I)\s*\)\s*$", esc(name))));
    let head = &part.clean[..part.opening];
    let Some(sm) = sig.search(head, 0) else { return Ok(None) };
    let arg = M { r: &sig, t: head, m: sm };
    let (first, second, argn) = (target.must("first"), target.must("second"), arg.must("arg"));
    let field = r"M2C_FIELD\(&(?P<base>@I), s32 \*, (?P<offset>@N)\)";
    let start = part.opening + 1;
    let Some(end) = rfind_brace(&part.clean, start, part.end) else { return Ok(None) };
    let draft_re = re(&pat(&format!(
        r"(?:\s*{}\((?P<read>{field}), (?P<literal>@N)\);\s*{}\({}, (?P<reload>(?P=read))\);\s*)\Z",
        txt(first),
        txt(second),
        txt(argn)
    )));
    let Some(draft) = at_span(&draft_re, &part.clean, start, end) else { return Ok(None) };
    if int(draft.must("literal"))? != int(target.must("literal"))? {
        return Ok(None);
    }
    let (old, original) = (resolve(draft.must("base")), resolve(target.must("base")));
    let (Some(old), Some(original)) = (old, original) else { return Ok(None) };
    let address = original + int_or_zero(target.get("offset"))?;
    if old + int(draft.must("offset"))? != address {
        return Ok(None);
    }
    let words = instructions(asm);
    if words.len() != 16 {
        return Ok(None);
    }
    let code = words_bytes(&words);
    if (addr_at(&code, 16), addr_at(&code, 36)) != (Some(address as i64), Some(address as i64)) {
        return Ok(None);
    }
    direct_word(source, name, header, resolve, address, &[draft.span("read"), draft.span("reload")])
}

const BRANCH_BYTE: &str = r"lui (?P<load>\$\w+), %hi\((?P<base>@I)(?: \+ (?P<offset>@N))?\)
lbu (?P=load), %lo\((?P=base)(?(offset) \+ (?:\()?(?P=offset)(?: & 0xFFFF\))?)\)\((?P=load)\)
addiu (?P<compare>\$\w+), \$zero, (?P<value>@N)
bne (?P=load), (?P=compare), \.L\w+
nop
lui (?P<store>\$\w+), %hi\((?P=base)(?(offset) \+ (?P=offset))\)
sb \$zero, %lo\((?P=base)(?(offset) \+ (?:\()?(?P=offset)(?: & 0xFFFF\))?)\)\((?P=store)\)";

const BYTE_TEST: &str = r"if\s*\(\s*(?P<field>M2C_FIELD\(\s*&(?P<base>@I),\s*u8\s*\*,\s*(?P<offset>@N)\s*\))\s*==\s*(?P<value>@N)\s*\)\s*{\s*(?P<clear>(?P=field))\s*=\s*0U?\s*;";

/// The `_BRANCH_BYTE` matches in the instruction text, with the line each starts on.
fn branch_byte_matches(asm: &[char]) -> R<(Text, Vec<(Hit, usize)>)> {
    let named = abi_register_names(asm).ok_or(())?;
    let lines: Vec<Text> = listing_text(&named).iter().map(|row| joined_words(row)).collect();
    let text = join_nl(&lines);
    static R: OnceLock<Regex> = OnceLock::new();
    let r = compiled(&R, BRANCH_BYTE, false);
    let found = finditer(r, &text, 0, text.len())
        .into_iter()
        .map(|m| {
            let at = m[0].unwrap();
            let line = text[..at].iter().filter(|&&c| c == '\n').count();
            (m, line)
        })
        .collect();
    Ok((text, found))
}

/// `branch_byte_applies(asm)`.
pub fn branch_byte_applies(asm: &[char]) -> R<bool> {
    if !contains(asm, "lbu") || !contains(asm, "sb ") {
        return Ok(false);
    }
    Ok(!branch_byte_matches(asm)?.1.is_empty())
}

/// `rewrite_branch_byte(source, name, asm, header='', resolve=None)`.
pub fn rewrite_branch_byte(source: &[char], name: &[char], asm: &[char], header: &[char], resolve: Resolve) -> R<Option<Text>> {
    let Some(resolve) = resolve else { return Ok(None) };
    if !contains(source, "M2C_FIELD") || !branch_byte_applies(asm)? {
        return Ok(None);
    }
    let Some(part) = view(source, name) else { return Ok(None) };
    let words = instructions(asm);
    let (text, found) = branch_byte_matches(asm)?;
    static R: OnceLock<Regex> = OnceLock::new();
    let r = compiled(&R, BRANCH_BYTE, false);
    let operand = |at: usize, opcode: u32| -> Option<i128> {
        let end = (at + 2).min(words.len());
        let pair = if at <= end { &words[at..end] } else { &words[0..0] };
        if pair.len() == 2 && pair[0] >> 26 == 15 && pair[1] >> 26 == opcode {
            addr_at(&words_bytes(pair), 4).map(|a| a as i128)
        } else {
            None
        }
    };
    let mut targets: Vec<(i128, Vec<i128>)> = vec![];
    for (m, start) in found {
        let target = M { r, t: &text, m };
        let address = operand(start, 36);
        let base = resolve(target.must("base"));
        let Some(a) = address else { continue };
        if Some(a) != operand(start + 5, 40) {
            continue;
        }
        let Some(base) = base else { continue };
        if a != base + int_or_zero(target.get("offset"))? {
            continue;
        }
        let value = int(target.must("value"))?;
        match targets.iter_mut().find(|(k, _)| *k == a) {
            Some(e) => {
                if !e.1.contains(&value) {
                    e.1.push(value)
                }
            }
            None => targets.push((a, vec![value])),
        }
    }
    static BT: OnceLock<Regex> = OnceLock::new();
    let bt = compiled(&BT, BYTE_TEST, false);
    let hay: Text = [header, &part.clean[..]].concat();
    for m in finditer(bt, &part.clean, part.opening + 1, part.end) {
        let draft = M { r: bt, t: &part.clean, m };
        let Some(base) = resolve(draft.must("base")) else { continue };
        if re(&format!(r"\bvolatile\b[^;{{}}\n]*\b{}\b", txt(draft.must("base")))).search(&hay, 0).is_some() {
            continue;
        }
        let address = base + int(draft.must("offset"))?;
        let want = int(draft.must("value"))?;
        if targets.iter().find(|(k, _)| *k == address).map(|(_, v)| v.as_slice()) != Some(&[want][..]) {
            continue;
        }
        let alias = format!("D_{:08X}", address);
        let both: Text = [source, &['\n'][..], header].concat();
        if !(0..=0xFFFF_FFFF).contains(&address) || resolve(&cs(&alias)) != Some(address) || re(&format!(r"\b{alias}\b")).search(&both, 0).is_some() {
            continue;
        }
        let uses = re(&format!(
            r"\bM2C_FIELD\(\s*&{}\s*,[^,]+,\s*{}\s*\)",
            txt(draft.must("base")),
            txt(draft.must("offset"))
        ));
        if finditer(&uses, &part.clean, 0, part.clean.len()).len() != 2 {
            continue;
        }
        let definition = find(source, name).ok_or(())?.0;
        let (f0, f1) = draft.span("field");
        let (c0, c1) = draft.span("clear");
        return Ok(Some(edit(
            source,
            &[(definition, definition, cs(&format!("extern u8 {alias};\n\n"))), (f0, f1, cs(&alias)), (c0, c1, cs(&alias))],
        )));
    }
    Ok(None)
}

const INCREMENT_TARGET: &str = r"lui (?P<readreg>\$\w+), %hi\((?P<base>@I)(?: \+ (?P<offset>@N))?\)
lw (?P<value>\$\w+), %lo\((?P=base)(?(offset) \+ (?P=offset))\)\((?P=readreg)\)
addiu (?P=value), (?P=value), (?P<amount>@N)
lui (?P<storereg>\$\w+), %hi\((?P=base)(?(offset) \+ (?P=offset))\)
sw (?P=value), %lo\((?P=base)(?(offset) \+ (?P=offset))\)\((?P=storereg)\)";

const INCREMENT_DRAFT: &str = r"(?P<field>M2C_FIELD\(\s*&\s*(?P<base>@I)\s*,\s*s32\s*\*\s*,\s*(?P<offset>@N)\s*\))\s*=\s*\(\s*s32\s*\)\s*\(\s*(?P<read>(?P=field))\s*\+\s*(?P<amount>@N)\s*\)\s*;";

/// `re.sub(r'\s+', '', text)`.
fn squashed(t: &[char]) -> String {
    t.iter().filter(|&&c| !py_isspace(c)).collect()
}

/// The single, unmodified `M2C_FIELD` macro definition the rewrites rely on.
fn plain_field_macro(context: &[char]) -> bool {
    let defs = re_m(r"^\s*#\s*define\s+M2C_FIELD([^\n]*)");
    let found = finditer(&defs, context, 0, context.len());
    if found.len() != 1 {
        return false;
    }
    let body = &context[found[0][2].unwrap()..found[0][3].unwrap()];
    squashed(body) == "(expr,type_ptr,offset)(*(type_ptr)((s8*)(expr)+(offset)))"
        && re_m(r"^\s*#\s*undef\s+M2C_FIELD\b").search(context, 0).is_none()
}

/// `_statement(part, position)` of target_memory_repairs.
fn statement(part: &super::integer_repair_support::View, position: usize) -> bool {
    let region = &part.clean[part.opening + 1..position];
    let mut end = region.len();
    while end > 0 && py_isspace(region[end - 1]) {
        end -= 1;
    }
    let prefix = &region[..end];
    match prefix.last() {
        None => true,
        Some(c) if ";{}".contains(*c) => true,
        _ => re(&format!(r"(?:^|[;{{}}])\s*{IDENT}\s*:$")).search(prefix, 0).is_some(),
    }
}

/// `rewrite_increment(source, name, asm, header='', resolve=None)`.
pub fn rewrite_increment(source: &[char], name: &[char], asm: &[char], header: &[char], resolve: Resolve) -> R<Option<Text>> {
    let Some(resolve) = resolve else { return Ok(None) };
    if !contains(source, "M2C_FIELD") || !contains(asm, "%hi(") {
        return Ok(None);
    }
    let context: Text = [header, &['\n'][..], source].concat();
    if !plain_field_macro(&context) {
        return Ok(None);
    }
    let Some(part) = view(source, name) else { return Ok(None) };
    let lines = op_lines(asm)?;
    let words = instructions(asm);
    if lines.len() != words.len() {
        return Ok(None);
    }
    let text = join_nl(&lines);
    static R: OnceLock<Regex> = OnceLock::new();
    let r = compiled(&R, INCREMENT_TARGET, false);
    let found = finditer(r, &text, 0, text.len());
    if found.len() != 1 {
        return Ok(None);
    }
    let target = M { r, t: &text, m: found[0].clone() };
    let index = text[..target.start()].iter().filter(|&&c| c == '\n').count();
    let Some(base) = resolve(target.must("base")) else { return Ok(None) };
    let address = base + int_or_zero(target.get("offset"))?;
    for (high, low, opcode) in [(index, index + 1, 35u32), (index + 3, index + 4, 43)] {
        if high >= words.len() || low >= words.len() {
            return Err(());
        }
        if words[high] >> 26 != 15 || words[low] >> 26 != opcode {
            return Ok(None);
        }
        if addr_at(&words_bytes(&[words[high], words[low]]), 4).map(|a| a as i128) != Some(address) {
            return Ok(None);
        }
    }
    static D: OnceLock<Regex> = OnceLock::new();
    let dr = compiled(&D, INCREMENT_DRAFT, false);
    for m in finditer(dr, &part.clean, part.opening + 1, part.end) {
        let draft = M { r: dr, t: &part.clean, m };
        if !statement(&part, draft.start()) {
            continue;
        }
        let Some(base) = resolve(draft.must("base")) else { continue };
        if base + int(draft.must("offset"))? != address || int(draft.must("amount"))? != int(target.must("amount"))? {
            continue;
        }
        return direct_word(source, name, header, resolve, address, &[draft.span("field"), draft.span("read")]);
    }
    Ok(None)
}

/// `rewrite_hoisted_word_read(source, name, rows, asm, header='', resolve=None)`; `rows` are `(mark, left, right)`.
pub fn rewrite_hoisted_word_read(
    source: &[char],
    name: &[char],
    rows: &[(Text, Text, Text)],
    asm: &[char],
    header: &[char],
    resolve: Resolve,
) -> R<Option<Text>> {
    let Some(resolve) = resolve else { return Ok(None) };
    if !contains(source, "M2C_FIELD") {
        return Ok(None);
    }
    let context: Text = [header, &['\n'][..], source].concat();
    if !plain_field_macro(&context) {
        return Ok(None);
    }
    let reg = r"\$[a-z0-9]+";
    let direct = re(&pat(&format!(r"(?:lw (?P<value>{reg}), %lo\((?P<symbol>@I)\)\((?P<valuebase>{reg})\))\Z")));
    let indirect = re(&format!(r"(?:lw (?P<value>{reg}), (?:0)?\((?P<base>{reg})\))\Z"));
    let mut targets: Vec<(Text, i128)> = vec![];
    for (mark, left, right) in rows {
        let (Some(a), Some(b)) = (direct.match_at(left, 0), indirect.match_at(right, 0)) else { continue };
        let a = M { r: &direct, t: left, m: a };
        let b = M { r: &indirect, t: right, m: b };
        if mark == &[' '] || a.must("value") != b.must("value") || a.must("valuebase") != a.must("value") {
            continue;
        }
        let symbol = esc(a.must("symbol"));
        let scratch = esc(b.must("base"));
        let lui_a = re(&format!(r"(?:lui {}, %hi\({symbol}\))\Z", esc(a.must("value"))));
        let lui_b = re(&format!(r"(?:lui {scratch}, %hi\({symbol}\))\Z"));
        let add_b = re(&format!(r"(?:addiu {scratch}, {scratch}, %lo\({symbol}\))\Z"));
        if !rows.iter().any(|(_, x, _)| lui_a.match_at(x, 0).is_some())
            || !rows.iter().any(|(_, _, y)| lui_b.match_at(y, 0).is_some())
            || !rows.iter().any(|(_, _, y)| add_b.match_at(y, 0).is_some())
        {
            continue;
        }
        if let Some(address) = resolve(a.must("symbol")) {
            targets.push((a.must("value").to_vec(), address));
        }
    }
    if targets.len() != 1 {
        return Ok(None);
    }
    let (value, address) = targets[0].clone();
    let lines: Vec<Text> = op_lines(asm)?.iter().map(|l| strip(l).to_vec()).collect();
    let words = instructions(asm);
    if lines.len() != words.len() {
        return Ok(None);
    }
    let v = esc(&value);
    let high = re(&pat(&format!(r"(?:lui {v}, %hi\((?P<base>@I)(?: \+ (?P<offset>@N))?\))\Z")));
    let low = re(&pat(&format!(r"(?:lw {v}, %lo\((?P<base>@I)(?: \+ (?P<offset>@N))?\)\({v}\))\Z")));
    let mut proven = false;
    for i in 0..lines.len().saturating_sub(1) {
        let (Some(a), Some(b)) = (high.match_at(&lines[i], 0), low.match_at(&lines[i + 1], 0)) else { continue };
        let a = M { r: &high, t: &lines[i], m: a };
        let b = M { r: &low, t: &lines[i + 1], m: b };
        if (a.get("base"), a.get("offset")) != (b.get("base"), b.get("offset")) {
            continue;
        }
        let Some(base) = resolve(a.must("base")) else { continue };
        if base + int_or_zero(a.get("offset"))? == address && words[i] >> 26 == 15 && words[i + 1] >> 26 == 35 {
            if addr_at(&words_bytes(&[words[i], words[i + 1]]), 4).map(|x| x as i128) == Some(address) {
                proven = true;
            }
        }
    }
    if !proven {
        return Ok(None);
    }
    let Some(part) = view(source, name) else { return Ok(None) };
    let field = re(&pat(r"M2C_FIELD\(\s*&\s*(?P<base>@I)\s*,\s*s32\s*\*\s*,\s*(?P<offset>@N)\s*\)"));
    let cleaned = blank(&context);
    let macros: Vec<Text> = finditer(&re_m(&pat(r"^\s*#\s*define\s+(@I)")), &cleaned, 0, cleaned.len())
        .iter()
        .map(|m| cleaned[m[2].unwrap()..m[3].unwrap()].to_vec())
        .collect();
    let mut matches: Vec<(usize, usize)> = vec![];
    for m in finditer(&field, &part.clean, part.opening + 1, part.end - 1) {
        let hit = M { r: &field, t: &part.clean, m };
        if let Some(base) = resolve(hit.must("base")) {
            if !macros.contains(&hit.must("base").to_vec()) && base + int(hit.must("offset"))? == address {
                matches.push((hit.start(), hit.end()));
            }
        }
    }
    if matches.len() == 1 { direct_word(source, name, header, resolve, address, &matches) } else { Ok(None) }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let opt_text = |r: R<Option<Text>>| match r {
        Ok(v) => opt(v, |t| s(&t)),
        Err(()) => "ni".into(),
    };
    let flag = |k: usize| a.get(k).is_some_and(|x| *x == "1");
    let table = |k: usize| -> Vec<(Text, i128)> {
        items(a[k])
            .iter()
            .map(|p| {
                let it = items(p);
                (text(it[0]), int(it[1]) as i128)
            })
            .collect()
    };
    let _ = scaffold_strip::unfence;
    match name {
        "relocated_global_update.applies" => Some(applies(&text(a[0])).map_or("ni".into(), b)),
        "relocated_global_update.countdown_applies" => Some(countdown_applies(&text(a[0])).map_or("ni".into(), b)),
        "relocated_global_update.reload_applies" => Some(reload_applies(&text(a[0])).map_or("ni".into(), b)),
        "relocated_global_update.branch_byte_applies" => Some(branch_byte_applies(&text(a[0])).map_or("ni".into(), b)),
        "relocated_global_update.rewrite"
        | "relocated_global_update.rewrite_countdown"
        | "relocated_global_update.rewrite_reload_wrapper"
        | "relocated_global_update.rewrite_branch_byte"
        | "relocated_global_update.rewrite_increment" => {
            let t = table(4);
            let resolve = |n: &[char]| t.iter().find(|(k, _)| k == n).map(|(_, v)| *v);
            let r: Resolve = if flag(5) { Some(&resolve) } else { None };
            let (src, nm, asm, hd) = (text(a[0]), text(a[1]), text(a[2]), text(a[3]));
            let f = match name {
                "relocated_global_update.rewrite" => rewrite,
                "relocated_global_update.rewrite_countdown" => rewrite_countdown,
                "relocated_global_update.rewrite_reload_wrapper" => rewrite_reload_wrapper,
                "relocated_global_update.rewrite_branch_byte" => rewrite_branch_byte,
                _ => rewrite_increment,
            };
            Some(opt_text(f(&src, &nm, &asm, &hd, r)))
        }
        "relocated_global_update.rewrite_hoisted_word_read" => {
            let t = table(5);
            let resolve = |n: &[char]| t.iter().find(|(k, _)| k == n).map(|(_, v)| *v);
            let r: Resolve = if flag(6) { Some(&resolve) } else { None };
            let rows: Vec<(Text, Text, Text)> = items(a[2])
                .iter()
                .map(|p| {
                    let it = items(p);
                    (text(it[0]), text(it[1]), text(it[2]))
                })
                .collect();
            Some(opt_text(rewrite_hoisted_word_read(&text(a[0]), &text(a[1]), &rows, &text(a[3]), &text(a[4]), r)))
        }
        _ => None,
    }
}
