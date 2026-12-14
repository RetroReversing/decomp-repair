//! Rust-only repair: a goto loop bounded by a parameter the function has just stored in a field, written as a
//! `while (1)` loop that reads its bound back from that field, in one child with the two edits it needed beside it.
//!
//! m2c writes `p->n = count; ... loop: if (i < count) { ...; i += 1; goto loop; }`. The original read the bound from
//! the record it had just filled (`while (1) { if (i >= p->n) break; ... }`): a real loop (loop notes, so the
//! allocator weights the counter, the accumulator and the compared address by loop depth and gives them `$t0`, `$t1`
//! before the record pointer) whose invariant field load loop.c hoists into a copy of the stored value
//! (`lw $v0, 0x24($sp); move $t3, $v0`). Two more edits only pay off with it:
//! - a narrow accumulator (`u16`/`s16`) that adds a word field (`acc = acc + M2C_FIELD(o, s32 *, 8)`) staged through an
//!   `s32` temporary, so the tree-level narrowing of the sum does not turn the word load into `lhu 0xa` (SN GCC 2.8.1
//!   narrows it; the target keeps `lw`);
//! - an address alias m2c set first (`__base_X = &X;`) set after the zero initialisations that follow it, so the
//!   first scheduler keeps the zero moves first and the `lui` pair after them.
//! The child is offered on the source as it is, and also after dropping an `unused_parameter` m2c inserted
//! (`unused_parameter_drop`) and with `M2C_FIELD` accesses as struct members (`struct_retype_raw_offsets`): the
//! member stores are `MEM_IN_STRUCT_P`, so the loads of the stack arguments are free to follow them.
//!
//! Measured on SN GCC 2.8.1 (`-G0 -mips3 -O2 -mgas -meb -mcpu=VR4300 -mhard-float -mfp64`), a 46-instruction record
//! initialiser of an N64 bowling game that stores ten arguments and sums a list: the saved m2c best scored 810 under
//! that profile; the retyped source with only the loop scored 465, loop + order 200, loop + temporary 265, all three 0.
//! Hypotheses from the dumps (allocation order, sched1 order), not read in SN's own source, which is not public.
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "stored_bound_while_readback",
    families: &["stored_bound_while_readback"],
    needs: &["source", "name"],
    order: 1002,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "stored_bound_while_readback";

type Text = Vec<char>;

fn is_ident_char(c: char) -> bool { c.is_ascii_alphanumeric() || c == '_' }

fn is_ident(s: &str) -> bool {
    !s.is_empty() && s.chars().all(is_ident_char) && !s.chars().next().unwrap().is_ascii_digit()
}

/// Byte range of the function's body (the text between its outer braces, exclusive).
fn body_range(src: &str, name: &str) -> Option<(usize, usize)> {
    let bytes = src.as_bytes();
    let mut from = 0;
    while let Some(off) = src[from..].find(name) {
        let at = from + off;
        from = at + name.len();
        if at > 0 && is_ident_char(bytes[at - 1] as char) { continue }
        let rest = &src[at + name.len()..];
        let trimmed = rest.trim_start();
        if !trimmed.starts_with('(') { continue }
        let open_paren = at + name.len() + (rest.len() - trimmed.len());
        let close_paren = matching(src, open_paren, '(', ')')?;
        let after = &src[close_paren + 1..];
        let t = after.trim_start();
        if !t.starts_with('{') { continue }
        let open = close_paren + 1 + (after.len() - t.len());
        let close = matching(src, open, '{', '}')?;
        return Some((open + 1, close));
    }
    None
}

fn matching(src: &str, open: usize, o: char, c: char) -> Option<usize> {
    let mut depth = 0i32;
    for (i, ch) in src[open..].char_indices() {
        if ch == o { depth += 1 } else if ch == c {
            depth -= 1;
            if depth == 0 { return Some(open + i) }
        }
    }
    None
}

fn params(src: &str, name: &str) -> Vec<String> {
    let Some((open, _)) = body_range(src, name) else { return vec![] };
    let head = &src[..open];
    let Some(close) = head.rfind(')') else { return vec![] };
    let Some(start) = head[..close].find(&format!("{name}(")).map(|p| p + name.len() + 1) else { return vec![] };
    head[start..close]
        .split(',')
        .filter_map(|p| {
            let p = p.trim();
            let n: String = p.chars().rev().take_while(|&c| is_ident_char(c)).collect::<Vec<_>>().into_iter().rev().collect();
            (is_ident(&n) && n != "void").then_some(n)
        })
        .collect()
}

/// The goto loop `LABEL:\n IND if (I < P) {` ... `goto LABEL;\n IND }` bounded by a parameter `P` stored earlier as
/// `LHS = P;` with a field on the left: rewritten as `while (1) { if (I >= LHS) break; ... }`.
fn loop_readback(src: &str, name: &str) -> Option<String> {
    let (bs, be) = body_range(src, name)?;
    let body = &src[bs..be];
    let ps = params(src, name);
    let lines: Vec<&str> = body.split_inclusive('\n').collect();
    for (k, line) in lines.iter().enumerate() {
        let label = line.trim();
        if !label.ends_with(':') { continue }
        let label = &label[..label.len() - 1];
        if !is_ident(label) || k + 1 >= lines.len() { continue }
        let cond = lines[k + 1];
        let ind: String = cond.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let c = cond.trim();
        let Some(inner) = c.strip_prefix("if (").and_then(|r| r.strip_suffix(") {")) else { continue };
        let Some((i, p)) = inner.split_once(" < ") else { continue };
        let (i, p) = (i.trim(), p.trim());
        if !is_ident(i) || !ps.iter().any(|x| x == p) { continue }
        // The stored field: the last `LHS = P;` above the label whose left side is not a plain name.
        let mut lhs = None;
        for l in &lines[..k] {
            let t = l.trim();
            if let Some(left) = t.strip_suffix(&format!(" = {p};")) {
                let left = left.trim();
                if !is_ident(left) && !left.contains('=') && !left.contains(';') { lhs = Some(left.to_string()) }
            }
        }
        let lhs = lhs?;
        // The loop's closing lines: `IND    goto LABEL;` then `IND}`.
        let goto_line = format!("{ind}    goto {label};");
        let close_line = format!("{ind}}}");
        let mut end = None;
        for j in k + 2..lines.len() {
            if lines[j].trim_end() == goto_line && j + 1 < lines.len() && lines[j + 1].trim_end() == close_line {
                end = Some(j);
                break;
            }
        }
        let j = end?;
        let inside: String = lines[k + 2..j].concat();
        if inside.contains(&format!("goto {label};")) || has_word(&inside, "break") || has_word(&inside, "continue") {
            continue;
        }
        let rest_mentions = lines[..k].concat().contains(&format!("goto {label};"))
            || lines[j + 2..].concat().contains(&format!("goto {label};"));
        if rest_mentions { continue }
        let mut out = String::new();
        out.push_str(&src[..bs]);
        out.push_str(&lines[..k].concat());
        out.push_str(&format!("{ind}while (1) {{\n{ind}    if ({i} >= {lhs}) break;\n"));
        out.push_str(&inside);
        out.push_str(lines[j + 1]);
        out.push_str(&lines[j + 2..].concat());
        out.push_str(&src[be..]);
        return Some(out);
    }
    None
}

fn has_word(s: &str, w: &str) -> bool {
    let b = s.as_bytes();
    let mut from = 0;
    while let Some(off) = s[from..].find(w) {
        let at = from + off;
        let before = at == 0 || !is_ident_char(b[at - 1] as char);
        let after = at + w.len() >= b.len() || !is_ident_char(b[at + w.len()] as char);
        if before && after { return true }
        from = at + w.len();
    }
    false
}

const NARROW: [&str; 7] = ["u16", "s16", "u8", "s8", "unsigned short", "short", "unsigned char"];

/// `ACC = ACC + M2C_FIELD(E, s32 *, K);` (or `+=`) for a narrow `ACC`: the word read staged in an `s32` temporary.
fn stage_word_addend(src: &str, name: &str) -> Option<String> {
    let (bs, be) = body_range(src, name)?;
    let body = &src[bs..be];
    let mut out_body = String::new();
    let mut changed = false;
    let mut decl_after: Option<String> = None;
    let mut temp = String::from("temp_word");
    while body.contains(&temp) { temp.push('_') }
    for line in body.split_inclusive('\n') {
        let ind: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let t = line.trim();
        let parsed = if let Some((acc, rhs)) = t.split_once(" += ") {
            Some((acc.trim().to_string(), rhs.trim_end_matches(';').trim().to_string()))
        } else if let Some((acc, rhs)) = t.split_once(" = ") {
            let acc = acc.trim();
            rhs.trim_end_matches(';').trim().strip_prefix(&format!("{acc} + ")).map(|r| (acc.to_string(), r.trim().to_string()))
        } else { None };
        if let Some((acc, addend)) = parsed {
            let word = addend.starts_with("M2C_FIELD(")
                && (addend.contains(", s32 *, ") || addend.contains(", u32 *, "))
                && addend.ends_with(')')
                && matching(&addend, 9, '(', ')') == Some(addend.len() - 1);
            if word && is_ident(&acc) && t.ends_with(';') {
                if narrow_decl(body, &acc).is_some() {
                    out_body.push_str(&format!("{ind}{temp} = {addend};\n{ind}{acc} = {acc} + {temp};\n"));
                    changed = true;
                    decl_after.get_or_insert(acc.clone());
                    continue;
                }
            }
        }
        out_body.push_str(line);
    }
    if !changed { return None }
    // Declare the temporary right after the accumulator's declaration.
    let acc = decl_after.unwrap();
    let mut done = false;
    let mut with_decl = String::new();
    for line in out_body.split_inclusive('\n') {
        with_decl.push_str(line);
        if !done && is_decl_of(line.trim(), &acc) {
            let ind: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
            with_decl.push_str(&format!("{ind}s32 {temp};\n"));
            done = true;
        }
    }
    if !done { return None }
    Some(format!("{}{}{}", &src[..bs], with_decl, &src[be..]))
}

fn is_decl_of(t: &str, var: &str) -> bool {
    NARROW.iter().any(|ty| t == format!("{ty} {var};"))
}

fn narrow_decl(body: &str, var: &str) -> Option<&'static str> {
    body.lines().map(str::trim).find_map(|t| NARROW.iter().find(|ty| t == format!("{ty} {var};")).copied())
}

/// `ALIAS = &SYM;` followed (blank lines aside) by a run of `X = 0;`: the alias set after the run.
fn alias_after_zero_inits(src: &str, name: &str) -> Option<String> {
    let (bs, be) = body_range(src, name)?;
    let body = &src[bs..be];
    let lines: Vec<&str> = body.split_inclusive('\n').collect();
    for (k, line) in lines.iter().enumerate() {
        let t = line.trim();
        let Some((alias, rhs)) = t.split_once(" = &") else { continue };
        if !is_ident(alias) || !rhs.ends_with(';') || !is_ident(rhs.trim_end_matches(';')) { continue }
        let mut j = k + 1;
        while j < lines.len() && lines[j].trim().is_empty() { j += 1 }
        let first = j;
        while j < lines.len() && {
            let z = lines[j].trim();
            z.strip_suffix(" = 0;").map(is_ident).unwrap_or(false)
        } { j += 1 }
        if j == first { continue }
        let mut out = String::new();
        out.push_str(&lines[..k].concat());
        out.push_str(&lines[first..j].concat());
        out.push_str(line);
        out.push_str(&lines[j..].concat());
        return Some(format!("{}{}{}", &src[..bs], out, &src[be..]));
    }
    None
}

fn bases(source: &[char], name: &[char]) -> Vec<Text> {
    let mut out: Vec<Text> = vec![source.to_vec()];
    let n: String = name.iter().collect();
    let src: String = source.iter().collect();
    if params(&src, &n).iter().any(|p| p == "unused_parameter") {
        for (_, child) in super::unused_parameter_drop::variants(source, name) {
            let c: String = child.iter().collect();
            if !params(&c, &n).iter().any(|p| p == "unused_parameter") {
                out.push(child);
                break;
            }
        }
    }
    let mut typed = vec![];
    for b in &out {
        if b.iter().collect::<String>().contains("M2C_FIELD(") {
            if let Some(children) = super::struct_retype_raw_offsets::variants(b, name) {
                if let Some((_, c)) = children.into_iter().next() { typed.push(c) }
            }
        }
    }
    out.extend(typed);
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let n: String = name.iter().collect();
    let mut out: Vec<(String, Text)> = vec![];
    let mut push = |s: String, out: &mut Vec<(String, Text)>| {
        let c = cs(&s);
        if c != source && !out.iter().any(|(_, x)| *x == c) { out.push((FAMILY.to_string(), c)) }
    };
    // Most-combined children first: the edits pay off together.
    let all_bases = bases(source, name);
    for base in all_bases.iter().rev() {
        let b: String = base.iter().collect();
        let Some(looped) = loop_readback(&b, &n) else { continue };
        let staged = stage_word_addend(&looped, &n);
        let full = staged.clone().unwrap_or(looped.clone());
        if let Some(ordered) = alias_after_zero_inits(&full, &n) { push(ordered, &mut out) }
        push(full, &mut out);
        if let Some(ordered) = alias_after_zero_inits(&looped, &n) { push(ordered, &mut out) }
        push(looped, &mut out);
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stored_bound_while_readback.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, x)| tuple(&[s(&cs(f)), s(x)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "extern M2C_UNK D_8008CEEC;\n\nvoid func_800298C0(void *arg0, s16 arg1, s32 arg4, f32 unused_parameter, s32 arg8, s32 arg9) {\n    u16 var_t0;\n    s32 var_t1;\n    void *temp_v1;\n    M2C_UNK *__base_D_8008CEEC;\n\n    __base_D_8008CEEC = &D_8008CEEC;\n\n    var_t0 = 0;\n    var_t1 = 0;\n    M2C_FIELD(arg0, s16 *, 0) = arg1;\n    M2C_FIELD(arg0, u16 *, 6) = (u16) arg4;\n    M2C_FIELD(arg0, s32 *, 0xC) = arg8;\n    M2C_FIELD(arg0, s32 *, 0x10) = arg9;\nloop_1:\n    if (var_t1 < arg9) {\n        temp_v1 = M2C_FIELD(((var_t1 * 0x10) + M2C_FIELD(arg0, s32 *, 0xC)), void **, 8);\n        if (temp_v1 != NULL) {\n            var_t0 = var_t0 + M2C_FIELD(temp_v1, s32 *, 8);\n            if (temp_v1 == __base_D_8008CEEC) {\n                var_t0 = var_t0 - 3;\n            }\n        } else {\n            var_t0 += 4;\n        }\n        var_t1 += 1;\n        goto loop_1;\n    }\n    M2C_FIELD(arg0, s16 *, 0x14) = (s16) var_t0;\n}\n";

    fn first() -> String {
        let v = variants(&cs(SRC), &cs("func_800298C0"));
        assert!(!v.is_empty(), "no child");
        v[0].1.iter().collect()
    }

    #[test]
    fn the_first_child_combines_all_edits() {
        let c = first();
        assert!(!c.contains("unused_parameter"), "{c}");
        assert!(c.contains("typedef struct {"), "{c}");
        assert!(c.contains("    while (1) {\n        if (var_t1 >= ((PtrRec_arg0 *) arg0)->f10) break;\n"), "{c}");
        assert!(!c.contains("goto loop_1;"), "{c}");
        assert!(!c.contains("loop_1:"), "{c}");
        assert!(c.contains("temp_word = M2C_FIELD(temp_v1, s32 *, 8);\n            var_t0 = var_t0 + temp_word;"), "{c}");
        assert!(c.contains("    u16 var_t0;\n    s32 temp_word;\n"), "{c}");
        assert!(c.contains("    var_t0 = 0;\n    var_t1 = 0;\n    __base_D_8008CEEC = &D_8008CEEC;\n"), "{c}");
        assert!(c.contains("        var_t1 += 1;\n    }\n"), "{c}");
    }

    #[test]
    fn partial_children_are_offered_too() {
        let v = variants(&cs(SRC), &cs("func_800298C0"));
        assert!(v.len() >= 4, "{}", v.len());
        assert!(v.iter().all(|(f, _)| f == FAMILY));
        // The source as written gets the loop alone (no retype, parameter kept).
        assert!(v.iter().any(|(_, x)| {
            let s: String = x.iter().collect();
            s.contains("unused_parameter") && s.contains("if (var_t1 >= M2C_FIELD(arg0, s32 *, 0x10)) break;")
        }));
    }

    #[test]
    fn a_bound_never_stored_or_a_loop_with_break_is_left_alone() {
        let unstored = SRC.replace("    M2C_FIELD(arg0, s32 *, 0x10) = arg9;\n", "");
        assert!(variants(&cs(&unstored), &cs("func_800298C0")).is_empty());
        let broken = SRC.replace("            var_t0 += 4;\n", "            break;\n");
        assert!(variants(&cs(&broken), &cs("func_800298C0")).is_empty());
        let local = SRC.replace("if (var_t1 < arg9)", "if (var_t1 < var_t0)");
        assert!(variants(&cs(&local), &cs("func_800298C0")).is_empty());
    }
}
