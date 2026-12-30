//! A call declared `void` whose result the function reads: the callee's result, not a register nobody set.
//!
//! ```c
//! void probe(s32, s32); /* matched callee */      s32 probe(s32, s32); /* matched callee */
//! ..                                              ..
//! probe(0x8000, i);                          ->   i += 1;
//! i += 1;                                         unset_v0 = probe(0x8000, i);   (or, read once: if (probe(0x8000, i) & 0xFF))
//! if (unset_v0 & 0xFF) {                          if (unset_v0 & 0xFF) {
//! ```
//!
//! A callee matched as `void`, or drafted from a prototype that says so, leaves m2c with a `$v0` (or `$f0`) that
//! nothing set, and the draft reads a local that is never assigned: a wrong program, whatever it scores. The register
//! holds what the last call before the read returned. That call is looked for back along the statements that lead to
//! the read: past plain assignments, out of the arm or block the read is in, into a one-shot loop's end; not past a
//! label, a loop or a call that returns something. All the reads whose call is found change in one child.
//!
//! Two children: every result assigned to the unset local, and the results read once, by the next statement, written
//! there. The prototype becomes `s32` (`f32` for `$f0`). One the header has as `void` is left alone: the source can't
//! declare it again.
//!
//! `void_call_unset_v0_capture` takes only `f(..); x = unset_v0;`, first place only, and `void_alloc_return_unset_v0`
//! a tested pointer. No JSON rule: the way back from a read to its call goes through any number of statements and
//! blocks, and every read has to agree on the prototype.
use super::c_tree::*;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{re, Edit};
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "void_callee_results",
    families: &["void_callee_results"],
    needs: &["source", "name", "header"],
    order: 40,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const REGISTERS: &[(&str, &str)] = &[("unset_v0", "s32"), ("unset_f0", "f32")];

enum Back {
    Call(String),
    /// Nothing here says: look further up.
    On,
    Stop,
}

fn calls(e: &E) -> bool {
    let mut y = false;
    walk(e, &mut |x| y |= matches!(x, E::Call(..)));
    y
}

/// What a statement passed on the way back says.
fn passed(s: &S, unset: &str, void: &dyn Fn(&str) -> bool) -> Back {
    match s {
        S::Expr(E::Call(f, args)) => match &**f {
            E::Id(n) if void(n) && !args.iter().any(calls) => Back::Call(n.clone()),
            _ => Back::Stop,
        },
        S::Expr(E::Asg(_, to, _)) if matches!(&**to, E::Id(n) if n == unset) => Back::Stop,
        S::Expr(e) => if calls(e) { Back::Stop } else { Back::On },
        S::Decl(v) => if v.iter().any(|v| v.init.as_ref().is_some_and(calls)) { Back::Stop } else { Back::On },
        // `do { f(); } while (0);` and a block end with their last statement
        S::Do(b, E::Num(0, _)) | S::Block(b) => {
            for s in b.iter().rev() {
                match passed(s, unset, void) {
                    Back::On => {}
                    found => return found,
                }
            }
            Back::On
        }
        S::If(e, a, b) => {
            let mut quiet = !calls(e);
            for b in [a, b] {
                each(b, &mut |s| quiet &= !own(s).into_iter().any(calls) && !matches!(s, S::Label(_)));
            }
            if quiet { Back::On } else { Back::Stop }
        }
        _ => Back::Stop,
    }
}

/// Every read of `unset` in the text's order: the call it reads, and whether that is the statement just above it.
fn reads(body: &[S], unset: &str, void: &dyn Fn(&str) -> bool, above: &dyn Fn() -> Back, out: &mut Vec<Option<(String, bool)>>) {
    for (i, s) in body.iter().enumerate() {
        let back = || {
            for s in body[..i].iter().rev() {
                match passed(s, unset, void) {
                    Back::On => {}
                    found => return found,
                }
            }
            above()
        };
        let mut here = 0;
        own(s).into_iter().for_each(|e| walk(e, &mut |x| here += usize::from(matches!(x, E::Id(n) if n == unset))));
        let set = matches!(s, S::Expr(E::Asg(_, to, _)) if matches!(&**to, E::Id(n) if n == unset));
        let looped = matches!(s, S::For(..) | S::While(..) | S::Do(..) | S::Loop(_));
        let mut add = |out: &mut Vec<Option<(String, bool)>>| {
            for k in 0..here {
                let found = match back() {
                    Back::Call(f) if !looped && !(set && k == 0) => Some(f),
                    _ => None,
                };
                let next = i > 0 && matches!(&body[i - 1], S::Expr(E::Call(f, _)) if matches!(&**f, E::Id(n) if Some(n) == found.as_ref()));
                // read once, where nothing else is called before it
                let alone = here == 1 && !matches!(s, S::Expr(E::Asg(_, to, _)) if calls(to));
                out.push(found.map(|f| (f, next && alone)));
            }
        };
        let last = matches!(s, S::Do(..));
        if !last {
            add(out);
        }
        let inside = || if looped || matches!(s, S::Switch(..)) || own(s).into_iter().any(calls) { Back::Stop } else { back() };
        for b in bodies(s) {
            reads(b, unset, void, &inside, out);
        }
        if last {
            add(out);
        }
    }
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let text: String = source.iter().collect();
    if !REGISTERS.iter().any(|r| text.contains(r.0)) {
        return vec![];
    }
    let name: String = name.iter().collect();
    let Some((unit, func)) = read(source, header, &name) else { return vec![] };
    let Some(part) = view(source, &cs(&name)) else { return vec![] };
    let blank: String = part.clean[..].iter().collect();
    let head: Vec<char> = part.clean[..part.opening].to_vec();
    let mut children: [Vec<Edit>; 2] = [vec![], vec![]];
    let mut results: BTreeSet<String> = BTreeSet::new();
    for (unset, ty) in REGISTERS {
        if !blank.contains(unset) {
            continue;
        }
        let prototype = |f: &str| re(&format!(r"(?<!\w)void(?=\s+{f}\s*\()")).find_all(&head);
        let void = |f: &str| unit.globals.get(f).is_some_and(|t| t.func.is_some() && t.base == "void" && t.ptr == 0) && prototype(f).len() == 1;
        let mut found = vec![];
        reads(&func.body, unset, &void, &|| Back::Stop, &mut found);
        // the reads in the text, without the declaration
        let all = re(&format!(r"(?<![\w.>]){unset}(?!\w)")).find_all(&part.clean[part.opening..part.end]);
        let uses: Vec<(usize, usize)> = all.iter().map(|m| (part.opening + m[0].unwrap(), part.opening + m[1].unwrap())).collect();
        let uses: Vec<(usize, usize)> = uses.into_iter().filter(|&(a, _)| re(r"[ \t]*(?:[A-Za-z_]\w*[ \t]+)+\**$").search(&part.clean[line_start(&part.clean, a)..a], 0).is_none_or(|m| m[0] != Some(0) || re(r"\breturn\b").search(&part.clean[line_start(&part.clean, a)..a], 0).is_some())).collect();
        if uses.len() != found.len() {
            continue;
        }
        let mut done: Vec<usize> = vec![];
        for (k, (read, at)) in found.iter().zip(&uses).enumerate() {
            let Some((f, once)) = read else { continue };
            let Some(call) = re(&format!(r"(?<![\w.>]){f}\s*\(")).find_all(&part.clean[part.opening..at.0]).last().map(|m| part.opening + m[0].unwrap()) else { continue };
            let before = part.clean[..call].iter().rposition(|c| !c.is_whitespace()).map(|i| part.clean[i]);
            let Some(end) = part.clean[call..].iter().position(|&c| c == ';').map(|i| call + i) else { continue };
            // the call is a statement of its own; another result was read since only when it isn't
            if !matches!(before, Some(';' | '{' | '}' | ':')) || end > at.0 {
                continue;
            }
            if results.contains(f) && *ty == "f32" {
                continue;
            }
            if results.insert(f.clone()) {
                let p = prototype(f)[0].clone();
                children.iter_mut().for_each(|c| c.push((p[0].unwrap(), p[1].unwrap(), cs(ty))));
            }
            if done.contains(&call) {
                continue;
            }
            done.push(call);
            children[0].push((call, call, cs(&format!("{unset} = "))));
            let shared = found.iter().enumerate().any(|(j, r)| j != k && r.is_some() && re(&format!(r"(?<![\w.>]){f}\s*\(")).find_all(&part.clean[part.opening..uses[j].0]).last().map(|m| part.opening + m[0].unwrap()) == Some(call));
            // behind `&&`, `||` or `?` the call would only sometimes be made
            let opens = part.clean[..at.0].iter().rposition(|&c| matches!(c, ';' | '{' | '}')).map_or(0, |i| i + 1);
            let before_read: String = part.clean[opens..at.0].iter().collect();
            if *once && !shared && !before_read.contains("&&") && !before_read.contains("||") && !before_read.contains('?') {
                // the call goes to the read, its line away
                let start = line_start(&part.clean, call);
                let alone = part.clean[start..call].iter().all(|c| c.is_whitespace()) && part.clean.get(end + 1) == Some(&'\n');
                let away = if alone { (start, end + 2, vec![]) } else { (call, end + 1, vec![]) };
                children[1].push(away);
                children[1].push((at.0, at.1, source[call..end].to_vec()));
            } else {
                children[1].push((call, call, cs(&format!("{unset} = "))));
            }
        }
    }
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for mut edits in children.into_iter().rev() {
        edits.sort_by_key(|e| (e.0, e.1));
        let child = edit(source, &edits);
        if !edits.is_empty() && out.iter().all(|c| c.1 != child) {
            out.push((cs("void_callee_results"), child));
        }
    }
    out
}

fn line_start(clean: &[char], at: usize) -> usize {
    clean[..at].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "void_callee_results.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &[]).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    const FILE: &str = "\
void probe(s32, s32); /* matched callee */
void draw(s32);
s32 count(void);
s32 f(s32 n) {
    s32 unset_v0;
    s32 i;
    i = 0;
    probe(0x8000, i);
    if (unset_v0 & 0xFF) {
        return 1;
    }
    probe(3, i);
    i += 1;
    if (n) {
        draw(unset_v0);
    }
    return i;
}
";

    #[test]
    fn a_result_read_next_is_written_there_and_a_later_one_kept() {
        let out = made(FILE);
        assert_eq!(out.len(), 2, "{out:#?}");
        assert!(out[0].contains("s32 probe(s32, s32); /* matched callee */\nvoid draw"), "{}", out[0]);
        assert!(out[0].contains("    i = 0;\n    if (probe(0x8000, i) & 0xFF) {\n"), "{}", out[0]);
        assert!(out[0].contains("    unset_v0 = probe(3, i);\n    i += 1;\n    if (n) {\n        draw(unset_v0);"), "{}", out[0]);
        assert!(out[1].contains("    unset_v0 = probe(0x8000, i);\n    if (unset_v0 & 0xFF) {"), "{}", out[1]);
    }

    #[test]
    fn a_result_another_call_took_the_register_of_is_left_alone() {
        // what `count` returned is known, so the read is of something else
        assert!(made(&FILE.replace("    i = 0;\n    probe(0x8000, i);", "    probe(1, 1);\n    i = count();").replace("    probe(3, i);\n    i += 1;", "    i = count();")).is_empty());
        // a value carried round a loop, and one a jump may come in at
        let looped = "void probe(s32);\nvoid f(s32 n) {\n    s32 unset_v0;\n    while (n) {\n        n = unset_v0;\n        probe(n);\n    }\n}\n";
        assert!(made(looped).is_empty(), "{:#?}", made(looped));
        let label = "void probe(s32);\ns32 f(s32 n) {\n    s32 unset_v0;\n    probe(n);\nagain:\n    n = unset_v0;\n    if (n) {\n        goto again;\n    }\n    return n;\n}\n";
        assert!(made(label).is_empty(), "{:#?}", made(label));
    }

    #[test]
    fn a_float_result_is_a_float() {
        let out = made("void angle(s32);\nextern f32 k;\nvoid f(s32 n) {\n    f32 unset_f0;\n    do { angle(n); } while (0);\n    k = unset_f0 * 2.0f;\n}\n");
        assert!(out.iter().any(|t| t.contains("f32 angle(s32);") && t.contains("do { unset_f0 = angle(n); } while (0);")), "{out:#?}");
    }

    #[test]
    fn a_call_is_not_moved_behind_a_short_circuit() {
        let out = made("void g(s32);\nvoid h(void);\nvoid f(s32 a) {\n    g(1);\n    if ((a == 2) && (unset_v0 != 0)) {\n        h();\n    }\n}\n");
        assert!(out.iter().all(|c| !c.contains("&& (g(1)")), "{out:?}");
    }
}
