//! global_pointer_local_repairs.py: a global pointer the C tests and uses, held in a local from its test on, plus the linked
//! insert, list transfer, scoped field read and table compare pointer rewrites that live beside it.
//! Complete; `Err(())` (answered `ni`) only where the Python raises (assembly the register-name reader rejects, a number
//! Python's `int` reads in its own way or beyond 128 bits).
use super::call_lifetime_repairs::block_path;
use super::csource::{blank, find};
use super::frame_padding_repairs::declaration_ends;
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::loaded_byte_repairs::declarators;
use super::measured_stack_drafts::lines_of;
use super::mips::hex_to_decimal;
use super::pattern_repairs::{close, close_paren, finditer, re, re_m, rstrip, slice};
use super::wave3_m_util::{strip, sub, Caps};
use super::{cs, escape};
use crate::pyre::Regex;
use std::collections::BTreeSet;

type Text = Vec<char>;
type R<T> = Result<T, ()>;
type Row = (Text, Text, Text);

const FAMILY: &str = "global_pointer_local";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn ee(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn contains(t: &[char], s: &str) -> bool {
    st(t).contains(s)
}
fn num(t: &[char]) -> R<i128> {
    integer(t).ok_or(())
}

struct Mt<'a> {
    t: &'a [char],
    c: Caps,
    re: Regex,
}
impl<'a> Mt<'a> {
    fn get(&self, n: &str) -> &'a [char] {
        let k = *self.re.names.get(n).unwrap();
        &self.t[self.c[2 * k].unwrap()..self.c[2 * k + 1].unwrap()]
    }
}
fn full<'a>(p: &str, t: &'a [char]) -> Option<Mt<'a>> {
    let r = super::rx(&[&cs("(?:"), &cs(p), &cs(r")\Z")], 0);
    let c = r.match_at(t, 0)?;
    Some(Mt { t, c, re: r })
}
fn search<'a>(p: &str, t: &'a [char]) -> Option<Mt<'a>> {
    let r = re(p);
    let c = r.search(t, 0)?;
    Some(Mt { t, c, re: r })
}
fn grp<'a>(t: &'a [char], c: &Caps, n: usize) -> &'a [char] {
    &t[c[2 * n].unwrap()..c[2 * n + 1].unwrap()]
}
fn joined_words(t: &[char]) -> Text {
    let mut w = vec![];
    for x in t.split(|c| crate::scan::py_isspace(*c)).filter(|x| !x.is_empty()) {
        if !w.is_empty() {
            w.push(' ');
        }
        w.extend_from_slice(x);
    }
    w
}
fn rfind_range(t: &[char], c: char, lo: usize, hi: usize) -> Option<usize> {
    (lo..hi.min(t.len())).rev().find(|&i| t[i] == c)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    let body = slice(&clean, opening, end).to_vec();
    let signature = slice(&clean, span.0, opening);
    let params: BTreeSet<Text> = re(&format!(r"({IDENT})\s*(?:,|\))")).find_all(signature).iter().map(|m| grp(signature, m, 1).to_vec()).collect();
    let locals: BTreeSet<Text> = re_m(&format!(r"^[ \t]*(?:[\w ]+?)[\s*]+({IDENT})\s*(?:\[[^]]*\])?\s*;"))
        .find_all(&body)
        .iter()
        .map(|m| grp(&body, m, 1).to_vec())
        .collect();
    let mut result: Vec<(Text, Text)> = vec![];
    let test_re = re_m(&format!(r"^(?P<indent>[ \t]*)if\s*\(\s*(?:\(\s*(?P<p>{IDENT})\s*\)|(?P<g>{IDENT}))\s*!=\s*(?:NULL|0)\s*\)\s*\{{"));
    for test in finditer(&test_re, &body, 0, body.len()) {
        let k = |n: &str| *test_re.names.get(n).unwrap();
        let (gk, pk, ik) = (k("g"), k("p"), k("indent"));
        let g = if test[2 * gk].is_some() { grp(&body, &test, gk) } else { grp(&body, &test, pk) }.to_vec();
        if params.contains(&g) || locals.contains(&g) || g.starts_with(&cs("__repair")) {
            continue;
        }
        let gs = ee(&g);
        // `g -= 1` and `g++` too: the local alone would take the new value
        let written = re(&format!(r"(?<![\w.>]){gs}\s*(?:(?:<<|>>|[-+*/%&|^])?=(?!=)|\+\+|--)|(?:\+\+|--)\s*{gs}\b|(?&)\s*{gs}\b"));
        let (tstart, tend) = (test[0].unwrap(), test[1].unwrap());
        let mut rest = body[tstart..].to_vec();
        if written.search(&body, 0).is_some() {
            let open = tend - 1;
            let Some(block) = close(&body, open, '{', '}') else { continue };
            rest = body[tstart..block].to_vec();
            if written.search(&rest, 0).is_some() {
                continue;
            }
        }
        let uses: Vec<usize> = re(&format!(r"(?<![\w.>]){gs}\b")).find_all(&rest).iter().map(|m| m[0].unwrap()).collect();
        if uses.len() < 3 {
            continue;
        }
        let last = tstart + uses[uses.len() - 1];
        let between = slice(&body, tstart, last);
        // A call that returns before a later use may have given the global another value, whatever it was passed
        // (`free_one(D_1); g(D_1);`), and a loop runs a later call before an earlier use.
        let skip = ["M2C_FIELD", "if", "switch", "while", "for", "return", "sizeof"];
        let looped = re(r"\b(?:for|while|do|goto)\b").search(between, 0).is_some();
        let mut bad = false;
        for c in re(&format!(r"\b({IDENT})\s*\(")).find_all(&rest) {
            if skip.iter().any(|x| cs(x) == grp(&rest, &c, 1)) {
                continue;
            }
            let from = tstart + c[1].unwrap();
            let to = close_paren(&body, from - 1).unwrap_or(body.len());
            if to <= last || looped {
                bad = true;
                break;
            }
        }
        if bad {
            continue;
        }
        let local = format!("__repair_{}", st(&g));
        let mut text = source.to_vec();
        for p in uses.iter().rev() {
            let at = opening + tstart + p;
            text = [&text[..at], &cs(&local)[..], &text[at + g.len()..]].concat();
        }
        let at = opening + tstart;
        let ins = format!("{}{local} = {};\n", st(grp(&body, &test, ik)), st(&g));
        text = [&text[..at], &cs(&ins)[..], &text[at..]].concat();
        let ins2 = format!("\n    void *{local};");
        text = [&text[..opening + 1], &cs(&ins2)[..], &text[opening + 1..]].concat();
        result.push((cs(FAMILY), text));
        if result.len() >= 4 {
            break;
        }
    }
    result
}

fn asm_text(asm: &[char]) -> R<Text> {
    let lines = lines_of(asm).ok_or(())?;
    let mut out: Vec<Text> = vec![];
    for l in lines {
        if l.starts_with(&cs("glabel ")) || l.starts_with(&cs("endlabel ")) {
            continue;
        }
        out.push(joined_words(&l));
    }
    let mut text = vec![];
    for (i, l) in out.iter().enumerate() {
        if i > 0 {
            text.push('\n');
        }
        text.extend_from_slice(l);
    }
    Ok(text)
}

const LINKED: &str = r"lui \$v1, %hi\((?P<global>IDENT_)\)\nlw \$v1, %lo\((?P=global)\)\(\$v1\)\nlw \$v0, (?P<field>NUMBER_)\(\$v1\)\nsw \$v0, (?:0x0|0)?\(\$a0\)\njr \$ra\nsw \$a0, (?P=field)\(\$v1\)";

fn linked_target(text: &[char]) -> Option<(Text, Text)> {
    let p = LINKED.replace("IDENT_", IDENT).replace("NUMBER_", NUMBER);
    let m = full(&p, text)?;
    Some((m.get("global").to_vec(), m.get("field").to_vec()))
}

fn linked_lines(asm: &[char]) -> R<Option<Text>> {
    let s = st(asm);
    if !s.contains("sw") || !s.contains("%hi(") {
        return Ok(None);
    }
    Ok(Some(asm_text(asm)?))
}

/// `linked_insert_applies(asm)`.
pub fn linked_insert_applies(asm: &[char]) -> R<bool> {
    Ok(match linked_lines(asm)? {
        Some(t) => linked_target(&t).is_some(),
        None => false,
    })
}

fn decimal(text: &[char]) -> Text {
    let r = re(r"(?<!\w)0x[0-9a-fA-F]+\b");
    let mut out = vec![];
    let mut last = 0;
    for m in r.find_all(text) {
        let (s, en) = (m[0].unwrap(), m[1].unwrap());
        out.extend_from_slice(&text[last..s]);
        out.extend(hex_to_decimal(&text[s + 2..en]).chars());
        last = en;
    }
    out.extend_from_slice(&text[last..]);
    out
}

/// `rewrite_linked_insert(source, name, asm, header='')`.
pub fn rewrite_linked_insert(source: &[char], name: &[char], asm: &[char], header: &[char]) -> R<Option<Text>> {
    let local = "__repair_link_base";
    let mut both = source.to_vec();
    both.extend_from_slice(header);
    if !contains(source, "M2C_FIELD") || contains(&both, local) {
        return Ok(None);
    }
    let Some(lines) = linked_lines(asm)? else { return Ok(None) };
    let Some((pointer, tfield)) = linked_target(&lines) else { return Ok(None) };
    let Some(part) = view(source, name) else { return Ok(None) };
    let head = slice(&part.clean, 0, part.opening);
    let Some(sig) = search(&format!(r"\bvoid\s+{}\s*\(\s*M2C_UNK\s*\*\s*(?P<arg>{IDENT})\s*\)\s*$", ee(name)), head) else { return Ok(None) };
    let arg = sig.get("arg").to_vec();
    if arg == pointer {
        return Ok(None);
    }
    let start = part.opening + 1;
    let end = rfind_range(&part.clean, '}', start, part.end).ok_or(())?;
    let (p, a) = (ee(&pointer), ee(&arg));
    let field = format!(r"M2C_FIELD\({p}, M2C_UNK \*\*, (?P<offset>{NUMBER})\)");
    let same = format!(r"M2C_FIELD\({p}, M2C_UNK \*\*, (?P=offset)\)");
    let body = joined_words(slice(&part.clean, start, end));
    let draft = full(&format!(r"{field} = {a}; \*{a} = {same};"), &body).or_else(|| full(&format!(r"\*{a} = {field}; {same} = {a};"), &body));
    let Some(draft) = draft else { return Ok(None) };
    if num(draft.get("offset"))? != num(&tfield)? {
        return Ok(None);
    }
    let (local, arg_s, ptr) = (local.to_string(), st(&arg), st(&pointer));
    let access = format!("M2C_FIELD({local}, M2C_UNK **, {})", st(draft.get("offset")));
    let text = format!(
        "
    void *{local};

    {local} = {ptr};
    *{arg_s} = {access};
    {access} = {arg_s};
"
    );
    Ok(Some(edit(source, &[(start, end, cs(&text))])))
}

const TRANSFER: &str = r"addiu \$sp, \$sp, -(?P<frame>NUMBER_)\nsw \$s1, (?P<save1>NUMBER_)\(\$sp\)\nmove \$s1, \$a0\nsw \$ra, (?P<ret>NUMBER_)\(\$sp\)\nsw \$s0, (?P<save0>NUMBER_)\(\$sp\)\nlw \$s0, (?P<head>NUMBER_)\(\$s1\)\nbeqz \$s0, (?P<exit>\.L\w+)\nnop\n(?P<loop>\.L\w+):\njal (?P<unlink>IDENT_)\nmove \$a0, \$s0\nmove \$a0, \$s0\njal (?P<link>IDENT_)\naddiu \$a1, \$s1, (?P<dest>NUMBER_)\nlw \$s0, (?P=head)\(\$s1\)\nbnez \$s0, (?P=loop)\nnop\n(?P=exit):\nlw \$ra, (?P=ret)\(\$sp\)\nlw \$s1, (?P=save1)\(\$sp\)\nlw \$s0, (?P=save0)\(\$sp\)\njr \$ra\naddiu \$sp, \$sp, (?P=frame)";

/// `_list_transfer(asm)`: the matched text (groups read by [`transfer_get`]), or `None`.
fn list_transfer(asm: &[char]) -> R<Option<Text>> {
    let s = st(asm);
    if s.matches("jal").count() != 2 || !s.contains("bnez") {
        return Ok(None);
    }
    let text = asm_text(asm)?;
    // `re.sub(r'(?m)^addu (\$\w+), (\$\w+), \$zero$', r'move \1, \2', text)`
    let r = re_m(r"^addu (\$\w+), (\$\w+), \$zero$");
    let mut out = vec![];
    let mut at = 0;
    for m in r.find_all(&text) {
        out.extend_from_slice(&text[at..m[0].unwrap()]);
        out.extend(cs("move "));
        out.extend_from_slice(grp(&text, &m, 1));
        out.extend(cs(", "));
        out.extend_from_slice(grp(&text, &m, 2));
        at = m[1].unwrap();
    }
    out.extend_from_slice(&text[at..]);
    Ok(Some(out))
}

fn transfer_match(text: &[char]) -> Option<Mt<'_>> {
    full(&TRANSFER.replace("IDENT_", IDENT).replace("NUMBER_", NUMBER), text)
}

/// `list_transfer_applies(asm)`.
pub fn list_transfer_applies(asm: &[char]) -> R<bool> {
    let Some(text) = list_transfer(asm)? else { return Ok(false) };
    Ok(match transfer_match(&text) {
        Some(t) => t.get("loop") != t.get("exit"),
        None => false,
    })
}

/// `rewrite_list_transfer(source, name, asm, header='')`.
pub fn rewrite_list_transfer(source: &[char], name: &[char], asm: &[char], header: &[char]) -> R<Option<Text>> {
    let local = "__repair_transfer_node";
    let mut both = source.to_vec();
    both.extend_from_slice(header);
    if !contains(source, "M2C_FIELD") || contains(&both, local) {
        return Ok(None);
    }
    let Some(text) = list_transfer(asm)? else { return Ok(None) };
    let Some(target) = transfer_match(&text) else { return Ok(None) };
    if target.get("loop") == target.get("exit") {
        return Ok(None);
    }
    let Some(part) = view(source, name) else { return Ok(None) };
    let head_s = slice(&part.clean, 0, part.opening);
    let Some(sig) = search(&format!(r"\bvoid\s+{}\s*\(\s*void\s*\*\s*(?P<arg>{IDENT})\s*\)\s*$", ee(name)), head_s) else { return Ok(None) };
    let arg = st(sig.get("arg"));
    let (head, dest) = (num(target.get("head"))?, num(target.get("dest"))?);
    if head == dest || head % 4 != 0 || dest % 4 != 0 {
        return Ok(None);
    }
    let (remove, insert) = (st(target.get("unlink")), st(target.get("link")));
    let field = format!("M2C_FIELD({arg}, s32 *, {head})");
    let start = part.opening + 1;
    let end = rfind_range(&part.clean, '}', start, part.end).ok_or(())?;
    let draft = format!("if ({field} != 0) {{ do {{ {remove}({field}); {insert}({field}, {arg} + {dest}); }} while ({field} != 0); }}");
    if joined_words(&decimal(slice(&part.clean, start, end))) != cs(&draft) {
        return Ok(None);
    }
    let local = local.to_string();
    let fixed = format!(
        "
    s32 {local};

    {local} = {field};
    while ({local} != 0) {{
        {remove}({local});
        {insert}({local}, {arg} + {dest});
        {local} = {field};
    }}
"
    );
    Ok(Some(edit(source, &[(start, end, cs(&fixed))])))
}

type Gaps = Vec<((Text, i128), usize)>;

fn pointer_field_gaps(instructions: &[Text]) -> R<Gaps> {
    let relocation = format!(r"lw (?P<base>\$\w+), %lo\((?P<symbol>{IDENT})\)\((?P=base)\)");
    let mut gaps: Gaps = vec![];
    for (i, instruction) in instructions.iter().enumerate() {
        let Some(load) = full(&relocation, instruction) else { continue };
        let (base, symbol) = (load.get("base"), load.get("symbol"));
        if i == 0 || instructions[i - 1] != cs(&format!("lui {}, %hi({})", st(base), st(symbol))) {
            continue;
        }
        let field = format!(r"lw \$\w+, (0x[0-9a-f]+|[1-9][0-9]*)\({}\)", ee(base));
        let after = &instructions[i + 1..instructions.len().min(i + 25)];
        for (d, op) in after.iter().enumerate() {
            let distance = d + 1;
            if let Some(found) = full(&field, op) {
                let f = found.c.clone();
                let text = grp(op, &f, 1);
                let val = if text.starts_with(&cs("0x")) { i128::from_str_radix(&st(&text[2..]), 16).map_err(|_| ())? } else { st(text).parse::<i128>().map_err(|_| ())? };
                let key = (symbol.to_vec(), val);
                match gaps.iter_mut().find(|(k, _)| *k == key) {
                    Some(g) => g.1 = g.1.max(distance),
                    None => gaps.push((key, distance)),
                }
                break;
            }
            if re(&format!(r"\w+ {},", ee(base))).match_at(op, 0).is_some() && !["sw ", "sh ", "sb "].iter().any(|p| op.starts_with(&cs(p))) {
                break;
            }
        }
    }
    Ok(gaps)
}

/// `scoped_field_reads(source, name, rows)`.
pub fn scoped_field_reads(source: &[char], name: &[char], rows: &[Row]) -> R<Vec<(Text, Text)>> {
    if !rows.iter().any(|r| contains(&r.1, "%lo(")) {
        return Ok(vec![]);
    }
    let t_rows: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let c_rows: Vec<Text> = rows.iter().filter(|r| !r.2.is_empty()).map(|r| r.2.clone()).collect();
    let target = pointer_field_gaps(&t_rows)?;
    let candidate = pointer_field_gaps(&c_rows)?;
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let mut proposals: Vec<(Text, Text)> = vec![];
    for ((symbol, field), gap) in &target {
        let Some(actual) = candidate.iter().find(|(k, _)| k.0 == *symbol && k.1 == *field).map(|x| x.1) else { continue };
        if *gap <= actual || declarators(&part.clean, symbol).len() != 1 {
            continue;
        }
        let sym = ee(symbol);
        if re_m(&format!(r"^\s*extern\s+void\s*\*\s*{sym}\s*;")).search(slice(&part.clean, 0, part.opening), 0).is_none() {
            continue;
        }
        let read = re_m(&format!(
            r"^(?P<indent>[ \t]*){IDENT}\s*=\s*\(\s*\*\s*\(\s*(?:s32|u32|int)\s*\*\s*\)\s*\(\s*\(\s*char\s*\*\s*\)\s*\(\s*(?P<base>{sym})\s*\)\s*\+\s*(?P<field>0[xX][0-9a-fA-F]+|[1-9][0-9]*)\s*\)\s*\)\s*;"
        ));
        for c in finditer(&read, &part.clean, part.opening + 1, part.end) {
            let k = |n: &str| *read.names.get(n).unwrap();
            let ftext = grp(&part.clean, &c, k("field"));
            let fval = if ftext.starts_with(&cs("0x")) || ftext.starts_with(&cs("0X")) {
                i128::from_str_radix(&st(&ftext[2..]), 16).map_err(|_| ())?
            } else {
                st(ftext).parse::<i128>().map_err(|_| ())?
            };
            if fval != *field {
                continue;
            }
            let (astart, aend) = (c[0].unwrap(), c[1].unwrap());
            let later = slice(&part.clean, aend, part.end);
            let Some(reuse) = search(&format!(r"(?<=[;{{}}])\s*(?P<local>{IDENT})\s*=\s*{sym}\s*;"), later) else { continue };
            let local = reuse.get("local").to_vec();
            let before = rstrip(slice(&part.clean, part.opening, astart));
            let between = &later[..reuse.c[0].unwrap()];
            let ls = ee(&local);
            if before.is_empty()
                || !";{}".contains(*before.last().unwrap())
                || declarators(&part.clean, &local).len() != 1
                || re(&format!(r"(?<=[;{{}}])\s*void\s*\*\s*{ls}\s*;")).search(before, 0).is_none()
                || re(&format!(r"\b(?:{ls}|goto|return|continue|break)\b")).search(between, 0).is_some()
                || re(&format!(r"(?&)\s*\(*\s*{ls}\b")).search(part.body(), 0).is_some()
            {
                continue;
            }
            let indent = st(grp(&part.clean, &c, k("indent")));
            let (l, s) = (st(&local), st(symbol));
            let capture = format!("{indent}do {{\n{indent}    {l} = {s};\n{indent}}} while (0);\n");
            let b = (c[2 * k("base")].unwrap(), c[2 * k("base") + 1].unwrap());
            proposals.push((cs("measured_scoped_global_field"), edit(source, &[(astart, astart, cs(&capture)), (b.0, b.1, local.clone())])));
        }
    }
    proposals.truncate(4);
    Ok(proposals)
}

fn table_register_swaps(rows: &[Row]) -> Vec<Text> {
    let base = r"lui (\$\w+), %hi\(([A-Za-z_]\w*)\)";
    let mut found: Vec<Text> = vec![];
    for i in 0..rows.len().saturating_sub(1) {
        let (Some(a), Some(b)) = (full(base, &rows[i].1), full(base, &rows[i].2)) else { continue };
        let (a1, a2) = (grp(&rows[i].1, &a.c, 1), grp(&rows[i].1, &a.c, 2));
        let (b1, b2) = (grp(&rows[i].2, &b.c, 1), grp(&rows[i].2, &b.c, 2));
        if a1 == b1 || a2 != b2 {
            continue;
        }
        let (left, right) = (&rows[i + 1].1, &rows[i + 1].2);
        if *left == cs(&format!("addiu {0}, {0}, %lo({1})", st(a1), st(a2))) && *right == cs(&format!("addiu {0}, {0}, %lo({1})", st(b1), st(b2))) && !found.contains(&a2.to_vec()) {
            found.push(a2.to_vec());
        }
    }
    found
}

/// `measured_table_compare_pointer(source, name, rows, header='')`.
pub fn measured_table_compare_pointer(source: &[char], name: &[char], rows: &[Row], header: &[char]) -> R<Vec<(Text, Text)>> {
    let tables = table_register_swaps(rows);
    let part = if tables.is_empty() { None } else { view(source, name) };
    let fresh = "__repair_table_compare";
    let mut both = source.to_vec();
    both.extend_from_slice(header);
    let Some(part) = part else { return Ok(vec![]) };
    if contains(&both, fresh) || re(r"\b(?:asm|__asm|__asm__|goto|setjmp|longjmp)\b").search(part.body(), 0).is_some() {
        return Ok(vec![]);
    }
    let mut hay = blank(header);
    hay.push('\n');
    hay.extend_from_slice(&part.clean);
    let hay: Text = st(&hay).replace("\\\n", " ").chars().collect();
    let macros: Vec<Text> = re_m(r"^[ \t]*#\s*(?:define|undef)\s+([^\n]+)").find_all(&hay).iter().map(|m| grp(&hay, m, 1).to_vec()).collect();
    let mut declarations: Vec<Text> = vec![];
    let mut begin = part.opening + 1;
    for end in declaration_ends(&part) {
        if let Some(d) = full(&format!(r"\s*s32\s*\*\s*({IDENT})\s*;"), slice(&part.clean, begin, end)) {
            declarations.push(grp(slice(&part.clean, begin, end), &d.c, 1).to_vec());
        }
        begin = end;
    }
    let pb = part.body();
    let mut guards: BTreeSet<usize> = BTreeSet::new();
    for m in re(r"\bif\s*\(").find_all(pb) {
        let Some(end) = close_paren(&part.clean, part.opening + m[1].unwrap()) else { continue };
        if let Some(b) = re(r"\s*\{").match_at(slice(&part.clean, end, part.clean.len()), 0) {
            guards.insert(end + b[1].unwrap() - 1);
        }
    }
    let mut switches: BTreeSet<usize> = BTreeSet::new();
    for m in re(r"\bswitch\s*\(").find_all(pb) {
        let prefix = rstrip(&pb[..m[0].unwrap()]);
        if !prefix.is_empty() && !";{}".contains(*prefix.last().unwrap()) {
            continue;
        }
        let Some(end) = close_paren(&part.clean, part.opening + m[1].unwrap()) else { continue };
        if let Some(b) = re(r"\s*\{").match_at(slice(&part.clean, end, part.clean.len()), 0) {
            switches.insert(end + b[1].unwrap() - 1);
        }
    }
    let walk_p = format!(
        r"(?m)^(?P<indent>[ \t]*)(?P<local>{IDENT})\s*=\s*&(?P<table>{IDENT})\s*;\s*(?P=local)\s*\+=\s*{IDENT}\s*;\s*(?P=local)\s*\+=\s*{IDENT}\s*;\s*{IDENT}\s*=\s*{IDENT}\s*;\s*if\s*\(\s*\(\s*\*(?P=local)\s*\)\s*=="
    );
    let walk = re(&walk_p);
    let mut out: Vec<(Text, Text)> = vec![];
    for hit in finditer(&walk, &part.clean, part.opening + 1, part.end) {
        let k = |n: &str| *walk.names.get(n).unwrap();
        let local = grp(&part.clean, &hit, k("local")).to_vec();
        let table = grp(&part.clean, &hit, k("table")).to_vec();
        let indent = grp(&part.clean, &hit, k("indent")).to_vec();
        if !declarations.contains(&local) || !tables.contains(&table) {
            continue;
        }
        let mut skip = false;
        for macro_ in &macros {
            let ids = re(IDENT).find_all(macro_);
            let hit_id = ids.iter().any(|m| {
                let w = &macro_[m[0].unwrap()..m[1].unwrap()];
                w == &local[..] || w == &table[..]
            });
            if hit_id || re(r"s32\b").match_at(macro_, 0).is_some() {
                skip = true;
                break;
            }
        }
        if skip {
            continue;
        }
        let ls = ee(&local);
        if re(&format!(r"(?&)\s*\(*\s*{ls}\b")).search(pb, 0).is_some() {
            continue;
        }
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let path = block_path(&part, hs);
        if path.len() != 3 || !switches.contains(&path[1]) || !guards.contains(&path[2]) {
            continue;
        }
        let prefix = rstrip(slice(&part.clean, path[2] + 1, hs));
        let shadow = format!(r"\b{IDENT}(?:\s+\**\s*|\s*\*+\s*){ls}\s*(?=[;=,\[])");
        if (!prefix.is_empty() && !";{}".contains(*prefix.last().unwrap())) || re(&shadow).find_all(pb).len() != 1 {
            continue;
        }
        if re(&format!(r"\b{ls}\b")).search(prefix, 0).is_some() || re(&format!(r"\b{ls}\b")).search(slice(&part.clean, he, part.end), 0).is_some() {
            continue;
        }
        let prior = slice(&part.clean, part.opening + 1, path[2]);
        if re(&format!(r"\b{ls}\b")).find_all(prior).len() < 2 || re(&shadow).search(slice(&part.clean, path[2] + 1, hs), 0).is_some() {
            continue;
        }
        if slice(&part.clean, hs, he) != slice(source, hs, he) {
            continue;
        }
        let moved = sub(&re(&format!(r"\b{ls}\b")), &cs(fresh), slice(&part.clean, hs, he), 0);
        let earliest = re(r"\S").search(slice(&part.clean, path[2] + 1, hs), 0);
        let declaration = format!("s32 *{fresh};");
        let mut edits = vec![(hs, he, moved)];
        match earliest {
            Some(e) => {
                let insert = path[2] + 1 + e[0].unwrap();
                edits.push((insert, insert, cs(&format!("{declaration}\n{}", st(&indent)))));
            }
            None => edits.push((hs, hs, cs(&format!("{}{declaration}\n", st(&indent))))),
        }
        out.push((cs("table_compare_pointer_scope"), edit(source, &edits)));
    }
    out.truncate(2);
    let _ = strip;
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let asm = |x: &str| text(x);
    let rows = |x: &str| -> Vec<Row> {
        items(x)
            .iter()
            .map(|r| {
                let p = items(r);
                (text(p[0]), text(p[1]), text(p[2]))
            })
            .collect()
    };
    let pairs = |v: Vec<(Text, Text)>| list(&v, |(f, t)| tuple(&[s(f), s(t)]));
    match name {
        "global_pointer_local_repairs.variants" => Some(pairs(variants(&text(a[0]), &text(a[1])))),
        "global_pointer_local_repairs.linked_insert_applies" => Some(linked_insert_applies(&asm(a[0])).map_or("ni".into(), b)),
        "global_pointer_local_repairs.list_transfer_applies" => Some(list_transfer_applies(&asm(a[0])).map_or("ni".into(), b)),
        "global_pointer_local_repairs.rewrite_linked_insert" => {
            let h = a.get(3).map_or(vec![], |h| text(h));
            Some(rewrite_linked_insert(&text(a[0]), &text(a[1]), &asm(a[2]), &h).map_or("ni".into(), |r| opt(r, |t| s(&t))))
        }
        "global_pointer_local_repairs.rewrite_list_transfer" => {
            let h = a.get(3).map_or(vec![], |h| text(h));
            Some(rewrite_list_transfer(&text(a[0]), &text(a[1]), &asm(a[2]), &h).map_or("ni".into(), |r| opt(r, |t| s(&t))))
        }
        "global_pointer_local_repairs.scoped_field_reads" => Some(scoped_field_reads(&text(a[0]), &text(a[1]), &rows(a[2])).map_or("ni".into(), pairs)),
        "global_pointer_local_repairs.measured_table_compare_pointer" => {
            let h = a.get(3).map_or(vec![], |h| text(h));
            Some(measured_table_compare_pointer(&text(a[0]), &text(a[1]), &rows(a[2]), &h).map_or("ni".into(), pairs))
        }
        _ => None,
    }
}

#[cfg(test)]
mod dec30_tests {
    use super::*;

    #[test]
    fn a_global_that_is_counted_down_keeps_its_name() {
        let src = "extern s32 D_1;\nvoid f(void) {\n    if (D_1 != 0) {\n        x = D_1;\n        h(D_1);\n    }\n}\n";
        assert!(!variants(&cs(src), &cs("f")).is_empty());
        for step in ["D_1 -= 1;", "D_1++;", "--D_1;", "D_1 |= 2;"] {
            assert!(variants(&cs(&src.replace("        h(D_1);", &format!("        {step}"))), &cs("f")).is_empty(), "{step}");
        }
    }
}

#[cfg(test)]
mod call_tests {
    use super::*;

    #[test]
    fn a_call_between_the_uses_keeps_the_global_read_again() {
        let src = "extern s32 D_1;\nvoid f(void) {\n    if (D_1 != 0) {\n        a = D_1;\n        g(D_1);\n    }\n}\n";
        assert!(!variants(&cs(src), &cs("f")).is_empty());
        let called = src.replace("        a = D_1;", "        h(D_1);");
        assert!(variants(&cs(&called), &cs("f")).is_empty());
    }
}
