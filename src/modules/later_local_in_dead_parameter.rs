//! later_local_in_dead_parameter: a local first used after a parameter's last use is that parameter.
//!
//! ```text
//! head(p, q->next);                      head(p, q->next);
//! if (q->count == 32) {            ->    if (q->count == 32) {
//!     tail = q->list;                        p = q->list;
//!     while (tail->next) tail = ..;          while (p->next) p = ..;
//! ```
//!
//! GCC keeps the walk in the register the parameter arrived in; a local of its own gets another. Both have one type, the
//! parameter is named nowhere at or after the local's first mention (in the order written, with no loop around both and no
//! jump back past one), neither has its address taken, and the local is written before it is read. So no value the function
//! still needs is lost.
//!
//! The target must show the reuse: the parameter's register (its argument register, or the saved register the prologue
//! copies it to) is given another value, which a pointer parameter's register is then read through, or an integer
//! one's stepped from itself. Without that the value stayed where it was, or nowhere, and nothing is offered.
//!
//! Why no rule: a rule's site cannot ask where else in the function two names stand.
use super::c_tree::{bodies, each_expr, kids, map_body, own, subst, E, S};
use super::draft_tree::{load_plain, render};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "later_local_in_dead_parameter";
const LIMIT: usize = 12;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header", "asm"],
    order: 193,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

/// Where each statement naming something stands, and the loops around it.
#[derive(Default)]
struct Order {
    at: usize,
    loops: Vec<usize>,
    /// Statement number, its loops, whether its first mention writes the name before reading it.
    local: Vec<(usize, Vec<usize>, bool)>,
    parameter: Vec<(usize, Vec<usize>)>,
    labels: Vec<(String, usize)>,
    jumps: Vec<(String, usize)>,
}

/// The instructions of a splat listing as (mnemonic, operands).
fn listing(asm: &str) -> Vec<(&str, Vec<&str>)> {
    asm.lines()
        .filter_map(|line| {
            let rest = line.trim_start().strip_prefix("/*")?.split_once("*/")?.1.trim();
            let (op, args) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
            Some((op, args.split(',').map(str::trim).filter(|a| !a.is_empty()).collect()))
        })
        .collect()
}

const STORES: &[&str] = &["sb", "sh", "sw", "swl", "swr", "sd", "sdl", "sdr", "sc", "scd", "swc1", "sdc1"];

/// The register an instruction writes.
fn written<'a>((op, args): &(&str, Vec<&'a str>)) -> Option<&'a str> {
    let none = STORES.contains(op) || op.starts_with('b') || op.starts_with('j') || matches!(*op, "mtc1" | "dmtc1" | "ctc1" | "mtlo" | "mthi");
    args.first().copied().filter(|_| !none)
}

fn reads((op, args): &(&str, Vec<&str>), r: &str) -> bool {
    let skip = usize::from(written(&(*op, args.clone())).is_some());
    args.iter().skip(skip).any(|a| *a == r || a.strip_suffix(')').and_then(|a| a.rsplit_once('(')).is_some_and(|x| x.1 == r))
}

/// Whether the register holding argument `index` gets a value of the function's own, which is then an address read
/// through (`pointer`) or a number stepped from itself.
fn register_reused(asm: &str, index: usize, pointer: bool) -> bool {
    let code = listing(asm);
    let argument = format!("$a{index}");
    let copies = |i: &(&str, Vec<&str>)| {
        matches!((i.0, i.1.as_slice()), ("move", [_, from]) if *from == argument) || matches!((i.0, i.1.as_slice()), ("addu" | "or" | "daddu", [_, from, "$zero"]) if *from == argument)
    };
    let saved = code.iter().filter(|i| copies(i)).filter_map(written).find(|r| r.starts_with("$s") && *r != "$sp");
    let homes: Vec<(&str, usize)> = std::iter::once((argument.as_str(), 0))
        .chain(saved.map(|r| (r, code.iter().position(|i| copies(i) && written(i) == Some(r)).unwrap_or(0) + 1)))
        .collect();
    homes.into_iter().any(|(r, from)| {
        (from..code.len()).any(|k| {
            // A restore from the frame is no value of the body's, nor is what a call's delay slot sets for it.
            let frame = code[k].1.get(1).is_some_and(|a| a.ends_with("($sp)"));
            if written(&code[k]) != Some(r) || frame || k > 0 && code[k - 1].0.starts_with("jal") {
                return false;
            }
            let base = format!("({r})");
            for next in &code[k + 1..] {
                if next.0.starts_with("jal") || next.0 == "jr" {
                    return false;
                }
                if pointer && next.1.iter().any(|a| a.ends_with(&base)) || !pointer && written(next) == Some(r) && reads(next, r) {
                    return true;
                }
                if written(next) == Some(r) {
                    return false;
                }
            }
            false
        })
    })
}

fn names(e: &E, n: &str) -> bool {
    matches!(e, E::Id(x) if x == n) || kids(e).into_iter().any(|k| names(k, n))
}

impl Order {
    fn walk(&mut self, body: &[S], p: &str, v: &str) {
        for s in body {
            self.at += 1;
            let here = self.at;
            let looped = matches!(s, S::Loop(_) | S::While(..) | S::Do(..) | S::For(..));
            if looped {
                self.loops.push(here);
            }
            match s {
                S::Label(l) => self.labels.push((l.clone(), here)),
                S::Goto(l) => self.jumps.push((l.clone(), here)),
                _ => {}
            }
            let writes = matches!(s, S::Expr(E::Asg("=", a, value)) if matches!(&**a, E::Id(x) if x == v) && !names(value, v));
            if own(s).into_iter().any(|e| names(e, v)) {
                self.local.push((here, self.loops.clone(), writes));
            }
            if own(s).into_iter().any(|e| names(e, p)) {
                self.parameter.push((here, self.loops.clone()));
            }
            for b in bodies(s) {
                self.walk(b, p, v);
            }
            if looped {
                self.loops.pop();
            }
        }
    }

    fn apart(&self) -> bool {
        let (Some(first), Some(last)) = (self.local.first(), self.parameter.iter().map(|x| x.0).max()) else { return false };
        // the write that opens the local's life may still read the parameter
        if !first.2 || last > first.0 {
            return false;
        }
        if self.parameter.iter().any(|x| x.1.iter().any(|l| self.local.iter().any(|y| y.1.contains(l)))) {
            return false;
        }
        // a jump back to before the parameter's last use would read it again
        self.jumps.iter().all(|(l, from)| self.labels.iter().all(|(m, to)| l != m || to > from || *to > last))
    }
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let asm: String = asm.iter().collect();
    let n: String = name.iter().collect();
    let Some(mut d) = load_plain(source, header, &n) else { return vec![] };
    let mut taken = vec![];
    each_expr(&d.body, &mut |e| {
        if let E::Un("&", x) = e {
            if let E::Id(n) = &**x {
                taken.push(n.clone());
            }
        }
    });
    let params = d.func.params.clone();
    let locals = d.locals.clone();
    let mut out: Vec<(Text, Text)> = vec![];
    for (index, p) in params.iter().enumerate() {
        // Past a float or a wider argument the registers shift, and past the fourth there is none.
        let before = params[..index].iter().all(|q| !q.ty.is_float() && (q.ty.ptr > 0 || d.cx.unit.size(&q.ty).is_some_and(|s| s <= 4)));
        if index >= 4 || !before || !register_reused(&asm, index, p.ty.ptr > 0) {
            continue;
        }
        for v in &locals {
            if out.len() >= LIMIT || v.ty != p.ty || v.init.is_some() || !v.storage.is_empty() || !v.ty.dims.is_empty() {
                continue;
            }
            if v.ty.ptr == 0 && d.cx.unit.size(&v.ty) != Some(4) || v.ty.is_float() || taken.contains(&v.name) || taken.contains(&p.name) {
                continue;
            }
            let mut order = Order::default();
            order.walk(&d.body, &p.name, &v.name);
            if !order.apart() {
                continue;
            }
            let (body, kept) = (d.body.clone(), d.locals.clone());
            let to = E::Id(p.name.clone());
            map_body(&mut d.body, &mut |e| subst(e, &v.name, &to));
            d.locals.retain(|x| x.name != v.name);
            out.push((cs(FAMILY), render(source, &d)));
            d.body = body;
            d.locals = kept;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "later_local_in_dead_parameter.variants" {
        return None;
    }
    if a.len() < 4 {
        return Some("ni".into());
    }
    let v = variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]));
    Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRAFT: &str = "void step(s32 *p, s32 *q) {\n    s32 *tail;\n\n    *p = *q;\n    if (*q == 32) {\n        tail = (s32 *) q[1];\n        while (*tail != 0) {\n            tail = (s32 *) *tail;\n        }\n        *tail = 0;\n    }\n}\n";

    /// An invented listing: `p`'s register then walks what `q` holds.
    const ASM: &str = "/* 0 80000000 00000000 */  sw $v0, 0x0($a0)\n/* 4 80000004 00000000 */  lw $a0, 0x4($a1)\n/* 8 80000008 00000000 */  lw $v0, 0x0($a0)\n/* C 8000000C 00000000 */  jr $ra\n";

    #[test]
    fn the_register_must_be_reused() {
        assert!(register_reused(ASM, 0, true) && !register_reused(ASM, 1, true) && !register_reused("", 0, true));
        // A number is not stepped there.
        assert!(!register_reused(ASM, 0, false));
        // Set for a call only.
        assert!(!register_reused(&ASM.replace("lw $v0, 0x0($a0)", "jal g"), 0, true));
        let saved = "/* 0 0 0 */  move $s1, $a0\n/* 4 4 0 */  jal g\n/* 8 8 0 */  nop\n/* C C 0 */  lw $s1, 0x4($v0)\n/* 10 10 0 */  addiu $s1, $s1, 0x1\n/* 14 14 0 */  lw $s1, 0x14($sp)\n";
        let saved = saved.replace("/* 0 0 0 */", "/* 0 80000000 00000000 */");
        assert!(register_reused(&saved, 0, false));
        assert!(!register_reused(&saved.replace("lw $s1, 0x4($v0)", "nop"), 0, false));
        assert!(variants(&cs(DRAFT), &cs("step"), &[], &[]).is_empty());
    }

    fn all(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("step"), &[], &cs(ASM)).into_iter().map(|v| v.1.into_iter().collect()).collect()
    }

    #[test]
    fn a_dead_parameter_takes_the_local() {
        let out = all(DRAFT);
        assert!(out.iter().any(|o| o.contains("p = (s32 *) q[1];") && !o.contains("tail")), "{out:?}");
    }

    #[test]
    fn a_parameter_read_later_or_in_the_loop_stays() {
        let later = DRAFT.replace("        *tail = 0;\n", "        *tail = *p;\n");
        assert!(!all(&later).iter().any(|o| o.contains("p = (s32 *)")));
        let looped = DRAFT.replace("tail = (s32 *) *tail;", "*p = 1;\n            tail = (s32 *) *tail;");
        assert!(!all(&looped).iter().any(|o| o.contains("p = (s32 *)")));
    }
}
