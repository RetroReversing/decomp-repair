//! narrowed_call_arguments: a callee declared `T f();` gets the narrow parameters its calls in the target cut arguments to.
//!
//! ```text
//! s32 draw();                                     s32 draw(void *, s32, s16, s16);
//! void f(R *r, s16 x, s16 y) {                    void f(R *r, s32 x, s32 y) {
//!     s16 at;                                ->       draw(r->text, 1, x, y);
//!     at = x;                                         ..
//!     draw(r->text, 1, at, (s32) y);                  x += 7;
//!     ..                                              draw(r->text, 1, x, y);
//!     at += 7;                                    }
//!     draw(r->text, 1, at, (s32) y);
//! ```
//!
//! With no parameter list an argument is passed as it is, so a draft puts the narrowing on its own variables: `s16`
//! parameters, which GCC cuts once where the function starts, and `s16` locals, cut at every step. The target cuts them at
//! the calls instead (`sll $v1, $s3, 16; sra $a3, $v1, 16; jal`), which is what a prototype with an `s16` parameter does,
//! and keeps its own parameters as they came. The prototype and the wide parameters are each no better alone, so they go in
//! one child, and in another also the local that only copied a parameter away.
//!
//! No JSON rule: a callee has any number of arguments, and which of them are cut is read from every call's registers and
//! stack words in the listing.
use super::c_tree::*;
use super::integer_repair_support::edit;
use super::pattern_repairs::{finditer, re, re_m};
use super::{cs, escape, RustRepairMeta};
use std::collections::BTreeSet;

const FAMILY: &str = "narrowed_call_arguments";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header", "asm"],
    order: 61,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

/// What a call's argument is in the target.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Cut {
    To(&'static str),
    /// A constant, or a narrow load: either type gives it.
    Either,
    Word,
}

/// The listing's instructions, a label as an empty one.
fn instructions(asm: &str) -> Vec<Vec<String>> {
    let mut out = vec![];
    for line in asm.lines() {
        let line = line.rsplit("*/").next().unwrap_or("").trim();
        if line.is_empty() || line.starts_with("glabel") || line.starts_with("endlabel") || line.starts_with("nonmatching") || line.starts_with('.') && !line.ends_with(':') {
            continue;
        }
        if line.ends_with(':') {
            out.push(vec![]);
            continue;
        }
        out.push(line.replace([',', '('], " ").replace(')', " ").split_whitespace().map(str::to_string).collect());
    }
    out
}

/// The register an instruction sets.
fn sets(i: &[String]) -> Option<&str> {
    let op = i.first()?.as_str();
    let none = ["sw", "sh", "sb", "sd", "swl", "swr", "nop", "jr", "j", "jal", "mult", "multu", "div", "divu", "mtc1"].contains(&op) || op.starts_with('b') || op.contains("c1") || op.contains('.');
    if none { None } else { i.get(1).map(String::as_str) }
}

/// How the value `reg` holds before instruction `at` was made, `deep` copies back.
fn cut(code: &[Vec<String>], at: usize, reg: &str, deep: usize) -> Cut {
    let Some(k) = (0..at).rev().find(|&k| sets(&code[k]) == Some(reg)) else { return Cut::Word };
    let i = &code[k];
    let word = |n: usize| i.get(n).map_or("", String::as_str);
    match word(0) {
        "sra" | "srl" if word(3) == "16" || word(3) == "24" => {
            let shifted = (0..k).rev().find(|&j| sets(&code[j]) == Some(word(2)));
            if shifted.is_some_and(|j| code[j][0] == "sll" && code[j].get(3).map(String::as_str) == Some(word(3))) {
                return Cut::To(match (word(0), word(3)) {
                    ("sra", "16") => "s16",
                    ("sra", _) => "s8",
                    (_, "16") => "u16",
                    _ => "u8",
                });
            }
            Cut::Word
        }
        "andi" if word(3).eq_ignore_ascii_case("0xffff") => Cut::To("u16"),
        "andi" if word(3).eq_ignore_ascii_case("0xff") => Cut::To("u8"),
        "lh" | "lhu" | "lb" | "lbu" => Cut::Either,
        "addiu" | "ori" if word(2) == "$zero" => Cut::Either,
        "addu" | "or" | "move" => {
            let from = if word(2) == "$zero" { word(3) } else { word(2) };
            if from == "$zero" {
                return Cut::Either;
            }
            let copy = word(0) == "move" || word(2) == "$zero" || word(3) == "$zero";
            if copy && deep > 0 { cut(code, k, from, deep - 1) } else { Cut::Word }
        }
        _ => Cut::Word,
    }
}

/// The arguments of the call at `at`, its delay slot read too.
fn arguments(code: &[Vec<String>], at: usize, count: usize) -> Vec<Cut> {
    // the slot's instruction runs before the callee: put it above the call
    let mut seen = code[..at].to_vec();
    seen.extend(code.get(at + 1).cloned());
    let since = (0..at).rev().find(|&k| code[k].first().is_some_and(|o| o == "jal" || o == "jalr")).map_or(0, |k| k + 2);
    (0..count).map(|n| {
        if n < 4 {
            return cut(&seen, seen.len(), &format!("$a{n}"), 3);
        }
        let place = 16 + 4 * (n as i64 - 4);
        let stored = (since.min(seen.len())..seen.len()).rev().find(|&k| {
            let i = &seen[k];
            i.len() == 4 && i[0] == "sw" && i[3] == "$sp" && number(&i[2]) == Some(place)
        });
        match stored {
            Some(k) if seen[k][1] == "$zero" => Cut::Either,
            Some(k) => cut(&seen, k, &seen[k][1].clone(), 3),
            None => Cut::Word,
        }
    }).collect()
}

/// Every call of the body in the order the text has them, a call in an argument before the one it is for.
fn calls(body: &[S]) -> Vec<(String, Vec<E>)> {
    fn go(e: &E, out: &mut Vec<(String, Vec<E>)>) {
        for k in kids(e) {
            go(k, out);
        }
        if let E::Call(f, a) = e {
            out.push((show(f), a.clone()));
        }
    }
    fn list(b: &[S], out: &mut Vec<(String, Vec<E>)>) {
        for s in b {
            let mut own = own(s);
            // a `do`'s test and a `for`'s step come after the body
            let late = match s {
                S::Do(..) => own.split_off(0),
                S::For(_, _, Some(_), _) => own.split_off(own.len() - 1),
                _ => vec![],
            };
            own.into_iter().for_each(|e| go(e, out));
            bodies(s).into_iter().for_each(|x| list(x, out));
            late.into_iter().for_each(|e| go(e, out));
        }
    }
    let mut out = vec![];
    list(body, &mut out);
    out
}

struct Reader<'a> {
    unit: &'a Unit,
    vars: Vec<Var>,
}

impl Reader<'_> {
    fn of(&self, n: &str) -> Option<&Ty> {
        self.vars.iter().find(|v| v.name == n).map(|v| &v.ty).or_else(|| self.unit.globals.get(n))
    }

    fn pointer(&self, e: &E) -> bool {
        match e {
            E::Un("&", _) | E::Str(_) => true,
            E::Cast(t, _) => t.ptr > 0,
            E::Id(n) => n == "NULL" || self.of(n).is_some_and(|t| t.ptr > 0 || !t.dims.is_empty()),
            E::Bin("+" | "-", a, b) => self.pointer(a) || self.pointer(b),
            _ => false,
        }
    }

    /// A float, or a value whose type the text doesn't say: neither goes in a word parameter.
    fn unclear(&self, e: &E) -> bool {
        match e {
            E::Flt(_) => true,
            E::Id(n) => match self.of(n) {
                Some(t) => t.ptr == 0 && t.dims.is_empty() && (self.unit.plain(t).is_float() || self.unit.record(t).is_some()),
                None => n != "NULL",
            },
            E::Cast(t, _) => t.ptr == 0 && self.unit.plain(t).is_float(),
            E::Bin("+" | "-" | "*" | "/", a, b) => self.unclear(a) || self.unclear(b),
            E::Un("-", a) => self.unclear(a),
            _ => false,
        }
    }
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let name: String = name.iter().collect();
    // the parameter wrapped in a record of one halfword (`struct_by_value_narrow_param`) is the halfword
    let Some((unit, func)) = read(source, header, &name) else { return vec![] };
    let code = instructions(&asm.iter().collect::<String>());
    let jumps: Vec<usize> = (0..code.len()).filter(|&k| code[k].first().is_some_and(|o| o == "jal" || o == "jalr")).collect();
    let made = calls(&func.body);
    if made.is_empty() || made.len() != jumps.len() {
        return vec![];
    }
    let mut vars = func.params.clone();
    let mut raw = false;
    each(&func.body, &mut |s| match s {
        S::Decl(v) => vars.extend(v.iter().cloned()),
        S::Raw(_) => raw = true,
        _ => {}
    });
    if raw {
        return vec![];
    }
    let reader = Reader { unit: &unit, vars };
    let halves: Vec<(&Var, Option<String>)> = func.params.iter().filter_map(|p| {
        if p.ty.ptr > 0 || !p.ty.dims.is_empty() {
            return None;
        }
        match unit.record(&p.ty) {
            Some(r) if r.members.len() == 1 && unit.size(&p.ty) == Some(2) => Some((p, Some(r.members[0].name.clone()))),
            Some(_) => None,
            None if unit.size(&p.ty) == Some(2) => Some((p, None)),
            None => None,
        }
    }).collect();
    let mut edits = vec![];
    // the callees with no parameter list that a call cuts an argument for
    let mut done: BTreeSet<&str> = BTreeSet::new();
    for (f, args) in &made {
        if !done.insert(f) || args.is_empty() || args.len() > 12 {
            continue;
        }
        let uses: Vec<(usize, &Vec<E>)> = made.iter().enumerate().filter(|(_, c)| c.0 == *f).map(|(k, c)| (jumps[k], &c.1)).collect();
        if uses.iter().any(|(_, a)| a.len() != args.len() || a.iter().any(|e| reader.unclear(e))) {
            continue;
        }
        let n: String = escape(&cs(f)).iter().collect();
        let Some(m) = re_m(&format!(r"^[ \t]*(?:extern[ \t]+)?[A-Za-z_][\w \t]*?[ \t*]+{n}[ \t]*(\([ \t]*\))[ \t]*;")).search(source, 0) else { continue };
        let read: Vec<Vec<Cut>> = uses.iter().map(|(at, _)| arguments(&code, *at, args.len())).collect();
        let mut narrow = false;
        let types: Vec<&str> = (0..args.len()).map(|k| {
            if uses.iter().any(|(_, a)| reader.pointer(&a[k])) {
                return "void *";
            }
            let cuts: Vec<Cut> = read.iter().map(|c| c[k]).filter(|c| *c != Cut::Either).collect();
            match cuts.first() {
                Some(Cut::To(t)) if cuts.iter().all(|c| *c == Cut::To(t)) => {
                    narrow = true;
                    t
                }
                _ => "s32",
            }
        }).collect();
        if narrow {
            edits.push((m[2].unwrap(), m[3].unwrap(), cs(&format!("({})", types.join(", ")))));
        }
    }
    if edits.is_empty() {
        return vec![];
    }
    let opening = (func.start..func.end).find(|&k| source[k] == '{').unwrap_or(func.start);
    // the function's own halfword parameters as words
    let mut wide = edits.clone();
    let mut body = func.body.clone();
    for (p, member) in &halves {
        let n: String = escape(&cs(&p.name)).iter().collect();
        let Some(m) = finditer(&re(&format!(r"(?:[(,])\s*([A-Za-z_][\w ]*?)\s+{n}\s*(?=[,)])")), source, func.start, opening).into_iter().next() else { continue };
        wide.push((m[2].unwrap(), m[3].unwrap(), cs("s32")));
        if let Some(member) = member {
            map_body(&mut body, &mut |e| opened(e, &p.name, member));
        }
    }
    let mut out: Vec<(Text, Text)> = vec![];
    let mut give = |edits: &[(usize, usize, Text)], body: &[S]| {
        let same = *body == func.body[..];
        // the body first: what stands before it keeps its place
        let text = if same { source.to_vec() } else { rewritten(source, &unit, &func, body) };
        // records declared inside the function move above it and would shift the signature
        if !same && !unit.local.is_empty() {
            return;
        }
        let mut edits = edits.to_vec();
        edits.sort();
        let text = edit(&text, &edits);
        if text != source && !out.iter().any(|o| o.1 == text) {
            out.push((cs(FAMILY), text));
        }
    };
    if wide.len() > edits.len() {
        if let Some(merged) = uncopied(&body, &halves.iter().map(|h| h.0.name.clone()).collect()) {
            give(&wide, &merged);
        }
        give(&wide, &body);
    }
    give(&edits, &func.body);
    out
}

fn opened(e: E, p: &str, member: &str) -> E {
    match e {
        E::Mem(a, m, false) if *a == id(p) && m == member => id(p),
        e => map_kids(e, &mut |x| opened(x, p, member)),
    }
}

/// `at = x;` at the start, `x` a parameter read nowhere else: the parameter itself, `at` gone.
fn uncopied(body: &[S], params: &BTreeSet<String>) -> Option<Vec<S>> {
    let mut out = body.to_vec();
    let mut any = false;
    loop {
        let start = out.iter().position(|s| !matches!(s, S::Decl(_)))?;
        let found = out[start..].iter().take(8).enumerate().find_map(|(k, s)| match s {
            S::Expr(E::Asg("=", a, b)) => match (&**a, &**b) {
                (E::Id(a), E::Id(b)) if params.contains(b) && !params.contains(a) => Some((start + k, a.clone(), b.clone())),
                _ => None,
            },
            _ => None,
        });
        let Some((at, local, param)) = found else { break };
        let count = |n: &str| {
            let mut c = 0;
            each_expr(&out, &mut |e| c += (*e == id(n)) as usize);
            c
        };
        let halfword = out.iter().any(|s| matches!(s, S::Decl(v) if v.iter().any(|v| v.name == local && v.ty.ptr == 0 && v.ty.dims.is_empty() && v.init.is_none())));
        let before = out[start..at].iter().any(|s| { let mut u = false; each_expr(std::slice::from_ref(s), &mut |e| u |= *e == id(&local)); u });
        if count(&param) != 1 || !halfword || before {
            break;
        }
        out.remove(at);
        for s in out.iter_mut() {
            if let S::Decl(v) = s {
                v.retain(|v| v.name != local);
            }
        }
        out.retain(|s| !matches!(s, S::Decl(v) if v.is_empty()));
        map_body(&mut out, &mut |e| subst(e, &local, &id(&param)));
        any = true;
    }
    any.then_some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrowed_call_arguments.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "s32 draw();\nextern char text[];\ntypedef struct { s16 v; } W;\nvoid f(s32 *r, s16 x, W y) {\n    s16 at;\n\n    at = x;\n    draw(text, 1, 2, at, (s32) y.v);\n    at += 7;\n    draw(text, *r, 2, at, (s32) y.v);\n}\n";
    const ASM: &str = "glabel f\n    /* 0 80000000 00000000 */  addu       $s3, $a1, $zero\n    sll $v0, $a2, 16\n    sra $s6, $v0, 16\n    sll $v1, $s3, 16\n    sra $a3, $v1, 16\n    addiu $a1, $zero, 0x1\n    addiu $a2, $zero, 0x2\n    jal draw\n    sw $s6, 0x10($sp)\n    addiu $s3, $s3, 0x7\n    lw $a1, 0x0($s0)\n    sll $a3, $s3, 16\n    sra $a3, $a3, 16\n    sw $s6, 0x10($sp)\n    jal draw\n    addiu $a2, $zero, 0x2\n    jr $ra\n    nop\nendlabel f\n";

    fn run(source: &str, asm: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &[], &cs(asm)).into_iter().map(|c| c.1.into_iter().collect()).collect()
    }

    #[test]
    fn the_prototype_cuts_and_the_parameters_are_words() {
        let out = run(SOURCE, ASM);
        assert_eq!(out.len(), 3, "{}", out.join("\n---\n"));
        assert!(out.iter().all(|t| t.contains("s32 draw(void *, s32, s32, s16, s16);\n")), "{}", out[0]);
        assert!(out[0].contains("void f(s32 *r, s32 x, s32 y) {\n    draw(text, 1, 2, x, (s32) y);\n    x += 7;\n    draw(text, *r, 2, x, (s32) y);\n}"), "{}", out[0]);
        assert!(out[1].contains("void f(s32 *r, s32 x, s32 y) {") && out[1].contains("at = x;"), "{}", out[1]);
        assert!(out[2].contains("void f(s32 *r, s16 x, W y) {"), "{}", out[2]);
    }

    #[test]
    fn not_without_a_cut_nor_when_the_calls_disagree() {
        assert!(run(SOURCE, &ASM.replace("sra ", "lui ")).is_empty());
        // one call passes the word as it is: only the other argument is a halfword
        let out = run(SOURCE, &ASM.replace("    sll $a3, $s3, 16\n    sra $a3, $a3, 16\n", "    addu $a3, $s3, $zero\n"));
        assert!(out[0].contains("s32 draw(void *, s32, s32, s32, s16);\n"), "{}", out[0]);
    }

    #[test]
    fn not_with_a_float_argument_a_parameter_list_or_another_number_of_calls() {
        assert!(run(&SOURCE.replace("draw(text, 1,", "draw(text, 1.0f,"), ASM).is_empty());
        assert!(run(&SOURCE.replace("draw();", "draw(char *, s32, s32, s32, s32);"), ASM).is_empty());
        assert!(run(&SOURCE.replace("    at += 7;\n", "    at += 7;\n    g();\n"), ASM).is_empty());
    }
}
