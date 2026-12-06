//! draft_call_recovery.py: recover MIPS call operands lost when drafting C. Ported in full: `variants`, `baseline_variants`,
//! `stack_variants`, `rename_local_calls` and the forwarded-`memcpy` repair. `resolve` is a closure (the dispatch takes a
//! `{symbol: address}` table and a flag saying a callable was given; the Python stand-in is `table.get`, see
//! tests/modgen/draft_call_recovery.py). `Err` (answered `ni`) where a sibling module's port or the Python would raise.
use super::csource::{blank, splitlines};
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::mips_returns::instructions;
use super::pattern_repairs::{close, finditer, re, re_m, slice};
use super::wave3_m_util::{fullmatch, grp};
use super::{cs, escape, rx};
use super::{heap_span_drafts, ido_buffer_drafts, ido_cursor_drafts, ido_indirect_event, ido_mapped_poll, ido_matrix_copy, ido_packed_stack_word};
use super::{ido_stack_iterators, ido_strided_cursor, ido_switch_reply, ido_typed_loops, kmc_buffer_drafts, kmc_cartridge_io};

type Text = Vec<char>;
type R<T> = Result<T, ()>;
type Resolve<'a> = Option<&'a dyn Fn(&[char]) -> Option<i128>>;
type Out = Vec<(String, Text)>;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn hex(t: &[char]) -> i64 {
    i64::from_str_radix(&t.iter().collect::<String>(), 16).unwrap()
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Direct,
    Indirect,
}

struct Ins {
    pc: i64,
    word: i64,
    text: Text,
}

fn decode(asm: &[char]) -> Vec<Ins> {
    let r = re(r"/\*\s*[0-9a-fA-F]+\s+([0-9a-fA-F]{8})\s+([0-9a-fA-F]{8})\s*\*/\s*(.*)");
    let mut out = vec![];
    for line in splitlines(asm) {
        if let Some(m) = r.search(line, 0) {
            out.push(Ins { pc: hex(grp(line, &m, 1).unwrap()), word: hex(grp(line, &m, 2).unwrap()), text: grp(line, &m, 3).unwrap().to_vec() });
        }
    }
    out
}

fn full(p: &str, t: &[char]) -> bool {
    fullmatch(&[&cs(p)], 0, t).is_some()
}

fn indirect_labels(decoded: &[Ins]) -> Vec<Text> {
    let mut out = vec![];
    let upper = cs(r"lui\s+(\$\w+),\s*%hi\((\.L[0-9a-fA-F]{8})\)\s*$");
    for i in 0..decoded.len().saturating_sub(1) {
        let ins = &decoded[i];
        let Some(m) = fullmatch(&[&upper], 0, &ins.text) else { continue };
        let (register, label) = (grp(&ins.text, &m, 1).unwrap().to_vec(), grp(&ins.text, &m, 2).unwrap().to_vec());
        let reg = esc(&register);
        let low = &decoded[i + 1];
        if low.pc != ins.pc + 4 || !full(&format!(r"lw\s+{reg},\s*%lo\({}\)\({reg}\)\s*", esc(&label)), &low.text) {
            continue;
        }
        let (hi, lo) = (ins.word, low.word);
        let rt = (hi >> 16) & 31;
        let disp = lo & 0xFFFF;
        let address = ((hi & 0xFFFF) << 16) + disp - if disp & 0x8000 != 0 { 0x10000 } else { 0 };
        if hi >> 26 != 0x0F || lo >> 26 != 0x23 || rt == 0 || rt != ((lo >> 21) & 31) || rt != ((lo >> 16) & 31) || (address & 0xFFFFFFFF) != hex(&label[2..]) {
            continue;
        }
        let jalr = format!(r"jalr\s+{reg}\s*");
        let other = re(&format!(r"(?:lui|addiu|ori|sw)\s+(?!{reg}\b)\$\w+,"));
        for later in decoded.iter().skip(i + 2).take(8) {
            if full(&jalr, &later.text) {
                let w = later.word;
                if w >> 26 == 0 && (w & 63) == 9 && ((w >> 21) & 31) == rt {
                    out.push(label.clone());
                }
                break;
            }
            if other.match_at(&later.text, 0).is_none() {
                break;
            }
        }
    }
    out
}

/// `rename_local_calls(source, name, asm, header='')`: out-of-function direct targets and indirect pointer slots named from
/// the instruction bytes; `None` when nothing is named.
pub fn rename_local_calls(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Text> {
    if asm.is_empty() || !asm.windows(2).any(|w| w == ['.', 'L']) {
        return None;
    }
    let part = view(source, name)?;
    let decoded = decode(asm);
    if decoded.is_empty() {
        return None;
    }
    let first = decoded.iter().map(|d| d.pc).min().unwrap();
    let last = decoded.iter().map(|d| d.pc).max().unwrap();
    let mut targets: Vec<(Text, Option<Kind>)> = vec![];
    for label in indirect_labels(&decoded) {
        let v = hex(&label[2..]);
        if first <= v && v <= last {
            continue;
        }
        match targets.iter_mut().find(|t| t.0 == label) {
            Some(t) => t.1 = Some(Kind::Indirect),
            None => targets.push((label, Some(Kind::Indirect))),
        }
    }
    let direct = cs(r"jal\s+(\.L([0-9a-fA-F]{8}))\s*$");
    for ins in &decoded {
        let Some(call) = fullmatch(&[&direct], 0, &ins.text) else { continue };
        let label = grp(&ins.text, &call, 1).unwrap().to_vec();
        let address = hex(grp(&ins.text, &call, 2).unwrap());
        let encoded = ((ins.pc + 4) & 0xF0000000) | ((ins.word & 0x03FFFFFF) << 2);
        if ins.word >> 26 != 3 || address != encoded || (first <= address && address <= last) {
            continue;
        }
        match targets.iter_mut().find(|t| t.0 == label) {
            Some(t) => t.1 = if t.1 == Some(Kind::Direct) { Some(Kind::Direct) } else { None },
            None => targets.push((label, Some(Kind::Direct))),
        }
    }
    let mut edits = vec![];
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(&part.clean);
    for (label, kind) in &targets {
        let Some(kind) = kind else { continue };
        let symbol = cs(&format!("func_{:08X}", hex(&label[2..])));
        if re(&format!(r"\b{}\b", esc(&symbol))).search(&context, 0).is_some() || re_m(&format!(r"^\s*{}:", esc(label))).search(asm, 0).is_some() {
            continue;
        }
        let token = format!(r"(?<![\w.]){}\b(?=\s*\()", esc(label));
        let head = &part.clean[..part.opening];
        let (stub, group) = if *kind == Kind::Direct {
            let r = re_m(&format!(r"^[ \t]*(?:extern\s+)?[\w *]+\s+(?P<label>{token})\s*\([^()]*\)\s*;[ \t]*/\* extern \*/"));
            (r.search(&source[..part.opening], 0), r.names["label"])
        } else {
            let r = re_m(&format!(r"^[ \t]*extern\s+[\w *]+\s*\(\s*\*\s*(?P<label>{})\s*\)\s*\([^()]*\)\s*;", esc(label)));
            (r.search(head, 0), r.names["label"])
        };
        let Some(stub) = stub else { continue };
        let at = stub[2 * group].unwrap();
        if !part.clean[at..].starts_with(label) {
            continue;
        }
        let uses = finditer(&re(&token), &part.clean, part.opening + 1, part.end);
        if uses.is_empty() {
            continue;
        }
        edits.push((at, stub[2 * group + 1].unwrap(), symbol.clone()));
        edits.extend(uses.iter().map(|u| (u[0].unwrap(), u[1].unwrap(), symbol.clone())));
    }
    if edits.is_empty() { None } else { Some(edit(source, &edits)) }
}

fn memcpy_wrapper(source: &[char], name: &[char], asm: &[char], header: &[char]) -> R<Option<Text>> {
    if asm.is_empty() {
        return Ok(None);
    }
    let Some(part) = view(source, name) else { return Ok(None) };
    let saved = r"\$s[0-7]";
    let pattern = format!(
        "addiu \\$sp, \\$sp, -(?P<frame>{NUMBER})\\n\
         sw (?P<base>{saved}), (?P<base_slot>{NUMBER})\\(\\$sp\\)\\n\
         (?:addu (?P=base), \\$a0, \\$zero|move (?P=base), \\$a0)\\n\
         sw (?P<size>{saved}), (?P<size_slot>{NUMBER})\\(\\$sp\\)\\n\
         sw \\$ra, (?P<ra_slot>{NUMBER})\\(\\$sp\\)\\n\
         jal memcpy\\n(?:addu (?P=size), \\$a2, \\$zero|move (?P=size), \\$a2)\\n\
         addu \\$v0, (?P=base), (?P=size)\\n\
         lw \\$ra, (?P=ra_slot)\\(\\$sp\\)\\n\
         lw (?P=base), (?P=base_slot)\\(\\$sp\\)\\n\
         lw (?P=size), (?P=size_slot)\\(\\$sp\\)\\n\
         jr \\$ra\\naddiu \\$sp, \\$sp, (?P=frame)"
    );
    let mut joined: Text = vec![];
    for (k, row) in instructions(asm).iter().enumerate() {
        if k > 0 {
            joined.push('\n');
        }
        let words: Vec<&[char]> = row.split(|c| crate::scan::py_isspace(*c)).filter(|p| !p.is_empty()).collect();
        joined.extend(words.join(&' '));
    }
    let copy = rx(&[&cs("(?:"), &cs(&pattern), &cs(r")\Z")], 0);
    let Some(target) = copy.match_at(&joined, 0) else { return Ok(None) };
    let g = |n: &str| grp(&joined, &target, copy.names[n]).unwrap().to_vec();
    if g("base") == g("size") {
        return Ok(None);
    }
    let mut slots = vec![];
    for n in ["base_slot", "size_slot", "ra_slot"] {
        let v = integer(&g(n)).ok_or(())?;
        if !slots.contains(&v) {
            slots.push(v);
        }
    }
    if slots.len() != 3 {
        return Ok(None);
    }
    let clean = &part.clean;
    let head = &clean[..part.opening];
    let sig = rx(
        &[&cs(r"\b[su]32\s+"), &escape(name), &cs(&format!(r"\s*\(\s*[su]32\s+(?P<base>{IDENT})\s*,(?P<size>\s*[su]32\s+{IDENT})\s*\)\s*$"))],
        0,
    );
    let Some(signature) = sig.search(head, 0) else { return Ok(None) };
    let Some(end) = close(clean, part.opening, '{', '}').filter(|&e| e != 0) else { return Ok(None) };
    let (sb, ss) = (sig.names["base"], sig.names["size"]);
    let sig_base = grp(head, &signature, sb).unwrap().to_vec();
    let size_text = grp(head, &signature, ss).unwrap().to_vec();
    let size: Text = size_text.split(|c| crate::scan::py_isspace(*c)).filter(|p| !p.is_empty()).last().unwrap().to_vec();
    let start = part.opening + 1;
    let inner = slice(clean, start, end - 1);
    let bodyre = rx(&[&cs(r"(?:\s*(?P<call>memcpy\(\s*\))\s*;\s*return\s+"), &sig_base, &cs(r"\s*\+\s*"), &size, &cs(r"\s*;\s*)\Z")], 0);
    let Some(body) = bodyre.match_at(inner, 0) else { return Ok(None) };
    if size == sig_base {
        return Ok(None);
    }
    let prefix = head;
    let stub = re_m(r"^[ \t]*(?:M2C_UNK|s32)\s+memcpy\s*\(\s*\)\s*;[^\S\n]*\n").search(prefix, 0);
    let rest: Text = match &stub {
        Some(s) => [&prefix[..s[0].unwrap()], &prefix[s[1].unwrap()..]].concat(),
        None => prefix.to_vec(),
    };
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(&rest);
    let decl = re(r"\bvoid\s*\*\s*memcpy\s*\(\s*void\s*\*\s*(?:\w+)?\s*,\s*(?:const\s+void|void\s+const)\s*\*\s*(?:\w+)?\s*,\s*(?:size_t|u32|unsigned\s+(?:int|long))(?:\s+\w+)?\s*\)\s*;");
    let declarations = decl.find_all(&context);
    let word = re(r"\bmemcpy\b");
    if declarations.len() > 1 || (word.search(&context, 0).is_some() && declarations.is_empty()) {
        return Ok(None);
    }
    if let Some(d) = declarations.first() {
        let remainder = [&context[..d[0].unwrap()], &context[d[1].unwrap()..]].concat();
        if word.search(&remainder, 0).is_some() {
            return Ok(None);
        }
    }
    let mut hay = clean.to_vec();
    hay.push('\n');
    hay.extend(blank(header));
    if re(r"\barg1\b").search(&hay, 0).is_some() {
        return Ok(None);
    }
    let mut params = cs("void *arg1,");
    params.extend_from_slice(&source[signature[2 * ss].unwrap()..signature[2 * ss + 1].unwrap()]);
    let mut call = cs("memcpy((void *)");
    call.extend_from_slice(&sig_base);
    call.extend(cs(", arg1, "));
    call.extend_from_slice(&size);
    call.push(')');
    let mut spaced = vec![' '];
    spaced.extend(params);
    let cg = bodyre.names["call"];
    let mut edits = vec![
        (signature[2 * ss].unwrap(), signature[2 * ss + 1].unwrap(), spaced),
        (start + body[2 * cg].unwrap(), start + body[2 * cg + 1].unwrap(), call),
    ];
    let prototype = if declarations.is_empty() { cs("void *memcpy(void *, const void *, unsigned int);\n") } else { vec![] };
    if let Some(s) = &stub {
        edits.push((s[0].unwrap(), s[1].unwrap(), prototype));
    } else if !prototype.is_empty() {
        let at = signature[0].unwrap();
        edits.push((at, at, prototype));
    }
    Ok(Some(edit(source, &edits)))
}

fn one(family: &str, c: Option<Text>) -> Option<Out> {
    c.filter(|t| !t.is_empty()).map(|t| vec![(family.to_string(), t)])
}

fn pairs(v: Vec<(Text, Text)>) -> Out {
    v.into_iter().map(|(f, t)| (f.iter().collect(), t)).collect()
}

/// `stack_variants(source, name, asm, header)`.
pub fn stack_variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> R<Out> {
    if let Some(o) = one("ido_switch_reply", ido_switch_reply::rewrite(source, name, asm, header).ok_or(())?) {
        return Ok(o);
    }
    if let Some(o) = one("ido_stack_iterator", ido_stack_iterators::rewrite(source, name, asm, header).ok_or(())?) {
        return Ok(o);
    }
    Ok(vec![])
}

/// `baseline_variants(source, name, asm, header, toolchain, resolve=None)`.
pub fn baseline_variants(source: &[char], name: &[char], asm: &[char], header: &[char], toolchain: &[char], resolve: Resolve) -> R<Out> {
    let tc: String = toolchain.iter().collect();
    if tc == "gcc-2.7.2-kmc" {
        if let Some(o) = one("kmc_cartridge_io", kmc_cartridge_io::rewrite(source, name, asm, header, resolve).ok_or(())?) {
            return Ok(o);
        }
        if let Some(o) = one("kmc_heap_span", heap_span_drafts::rewrite(source, name, asm, header).ok_or(())?) {
            return Ok(o);
        }
        return kmc_buffer_drafts::variants(source, name, asm, header).ok_or(());
    }
    if tc != "ido-7.1" {
        return Ok(vec![]);
    }
    let typed = pairs(ido_typed_loops::variants(source, name, asm, header)?);
    if !typed.is_empty() {
        return Ok(typed);
    }
    let buffer = pairs(ido_buffer_drafts::variants(source, name, asm, header)?);
    if !buffer.is_empty() {
        return Ok(buffer);
    }
    if let Some(o) = one("ido_packed_stack_word", ido_packed_stack_word::rewrite(source, name, asm, header).ok_or(())?) {
        return Ok(o);
    }
    if let Some(o) = one("ido_unrolled_matrix_copy", ido_matrix_copy::rewrite(source, name, asm, header)?) {
        return Ok(o);
    }
    if let Some(o) = one("ido_mapped_poll_read", ido_mapped_poll::rewrite(source, name, asm, header, resolve).ok_or(())?) {
        return Ok(o);
    }
    stack_variants(source, name, asm, header)
}

/// `variants(source, name, asm, header, toolchain, *, resolve=None)`: at most one evidence-based repair before the first compile.
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char], toolchain: &[char], resolve: Resolve) -> R<Out> {
    if source.is_empty() {
        return Ok(vec![]);
    }
    if source.windows(2).any(|w| w == ['.', 'L']) {
        if let Some(o) = one("initial_external_call_labels", rename_local_calls(source, name, asm, header)) {
            return Ok(o);
        }
    }
    let tc: String = toolchain.iter().collect();
    if tc == "gcc-2.7.2-kmc" && source.windows(6).any(|w| w == ['m', 'e', 'm', 'c', 'p', 'y']) {
        if let Some(o) = one("initial_forwarded_memcpy", memcpy_wrapper(source, name, asm, header)?) {
            return Ok(o);
        }
    }
    if tc == "ido-7.1" {
        if let Some(o) = one("ido_indirect_event", ido_indirect_event::rewrite(source, name, asm, header).ok_or(())?) {
            return Ok(o);
        }
        let base = baseline_variants(source, name, asm, header, toolchain, resolve)?;
        if !base.is_empty() {
            return Ok(base);
        }
        let strided = pairs(ido_strided_cursor::rewrite(source, name, asm, header)?);
        if !strided.is_empty() {
            return Ok(strided);
        }
        return Ok(pairs(ido_cursor_drafts::variants(source, name, asm, header).ok_or(())?));
    }
    baseline_variants(source, name, asm, header, toolchain, resolve)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let out = |r: R<Out>| r.map_or("ni".to_string(), |v| list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])));
    let table = |x: &str| -> Vec<(Text, i128)> { items(x).iter().map(|p| { let it = items(p); (text(it[0]), it[1].parse().unwrap()) }).collect() };
    match name {
        "draft_call_recovery.variants" | "draft_call_recovery.baseline_variants" => {
            // Two shapes of the last arguments: the recorded corpus's (`table`, `present` flag) and the app's, which sends the
            // Python signature's `resolve` alone: `none` (no symbol table: the Python's `resolve=None`) or the table itself.
            let shaped = a.len() > 6;
            let table_at = if shaped { a[5] } else { a.get(5).copied().unwrap_or("none") };
            if a.len() < 5 || a[..5].iter().any(|x| *x == "none") || (shaped && !table_at.starts_with('[')) {
                return Some("ni".into());
            }
            let t = if table_at.starts_with('[') { table(table_at) } else { vec![] };
            let f = move |n: &[char]| t.iter().find(|(k, _)| k == n).map(|(_, v)| *v);
            let (src, nm, asm, hd, tc) = (text(a[0]), text(a[1]), text(a[2]), text(a[3]), text(a[4]));
            let present = if shaped { a[6] == "1" } else { table_at.starts_with('[') };
            let resolve: Resolve = if present { Some(&f) } else { None };
            let r = if name.ends_with(".variants") { variants(&src, &nm, &asm, &hd, &tc, resolve) } else { baseline_variants(&src, &nm, &asm, &hd, &tc, resolve) };
            Some(out(r))
        }
        "draft_call_recovery.stack_variants" => {
            if a[..4].iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            Some(out(stack_variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]))))
        }
        "draft_call_recovery.rename_local_calls" => {
            if a[..4].iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            Some(opt(rename_local_calls(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])), |t| s(&t)))
        }
        _ => None,
    }
}

#[cfg(test)]
mod resolve_shape_tests {
    use super::super::fmt::wire;
    use super::dispatch;

    /// The app sends the Python signature's `resolve` alone: `none` is `resolve=None`, as the corpus's `[]` table with flag 0 is.
    #[test]
    fn the_apps_shape_without_a_symbol_table_is_answered() {
        let (src, name, asm, header, tc) = (wire("void f(void) {}"), wire("f"), wire(""), wire(""), wire("ido-7.1"));
        let app = dispatch("draft_call_recovery.variants", &[&src, &name, &asm, &header, &tc, "none"]).unwrap();
        let corpus = dispatch("draft_call_recovery.variants", &[&src, &name, &asm, &header, &tc, "[]", "0"]).unwrap();
        assert_ne!(app, "ni");
        assert_eq!(app, corpus);
    }
}
