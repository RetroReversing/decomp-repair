//! Rust-only repair: a local that holds a pointer member (`song = p->song;`) is read from the record again, loop by loop.
//!
//! `song = p->song; for (i = 0; i < song->count; i++) use(song->part[i]);` is `for (i = 0; i < p->song->count; i++)
//! use(p->song->part[i]);`: with the local, GCC's loop pass steps a pointer through `song->part`, which it can't do for what it
//! must load again. Which loops read the record and which the local is the source's choice, so every loop is tried alone, all of
//! them together, and all but one.
//!
//! A rule replaces reads at a site; it can't say "the reads in this loop, and not those after it", nor that nothing between the
//! load and a read changes the member. Every child is run against the source on made-up memories before it is proposed.
use super::c_tree::*;
use super::draft_tree::*;
use super::loop_tree::*;
use super::typed_record_loops::Checked;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "member_pointer_regions",
    families: &["member_pointer_regions"],
    needs: &["source", "name", "header", "asm"],
    order: 192,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const MOST: usize = 12;

fn count(b: &[S], n: &str) -> usize {
    let mut k = 0;
    each_expr(b, &mut |e| k += (*e == id(n)) as usize);
    k
}

fn is_loop(s: &S) -> bool {
    matches!(s, S::Loop(_) | S::While(..) | S::Do(..) | S::For(..))
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let name: String = name.iter().collect();
    let asm: String = asm.iter().collect();
    let mut out: Vec<(Text, Text)> = vec![];
    let Some(d) = load_plain(source, header, &name) else { return out };
    // `n = p->m;`, set once at the top, where the member is a pointer
    let mut sets: Vec<(usize, String, E)> = vec![];
    for (k, s) in d.body.iter().enumerate() {
        let S::Expr(E::Asg("=", a, v)) = s else { continue };
        let (E::Id(n), E::Mem(b, _, true)) = (&**a, &**v) else { continue };
        let mut writes = 0;
        each_expr(&d.body, &mut |e| writes += matches!(e, E::Asg(_, a, _) | E::Post(_, a) | E::Un("++" | "--" | "&", a) if **a == id(n)) as usize);
        let pointer = d.cx.vars.get(n).map_or(false, |t| t.ptr == 1 && t.quals.is_empty());
        if d.cx.is_local(n) && !d.cx.func_params.contains(n) && pointer && writes == 1 && matches!(&**b, E::Id(_)) {
            sets.push((k, n.clone(), (**v).clone()));
        }
    }
    if sets.is_empty() || !d.body.iter().any(is_loop) {
        return out;
    }
    let Some(on) = Checked::new(source, header, &name, &asm) else { return out };
    for (at, n, member) in sets.into_iter().take(3) {
        let regions: Vec<usize> = (at + 1..d.body.len()).filter(|&k| count(&d.body[k..=k], &n) > 0).collect();
        let loops: Vec<usize> = regions.iter().copied().filter(|&k| {
            let mut any = false;
            each(&d.body[k..=k], &mut |s| any |= is_loop(s));
            any
        }).collect();
        if loops.is_empty() {
            continue;
        }
        let mut picks: Vec<Vec<usize>> = vec![regions.clone(), loops.clone()];
        picks.extend(loops.iter().map(|k| vec![*k]));
        if regions.len() < 6 {
            picks.extend(regions.iter().map(|k| regions.iter().copied().filter(|j| j != k).collect()));
        }
        let mut done: Vec<Vec<usize>> = vec![];
        for pick in picks {
            if pick.is_empty() || done.contains(&pick) || out.len() >= MOST {
                continue;
            }
            done.push(pick.clone());
            let mut new = load_plain(source, header, &name).unwrap();
            for k in &pick {
                let mut one = vec![new.body[*k].clone()];
                map_body(&mut one, &mut |e| subst(e, &n, &member));
                new.body[*k] = one.remove(0);
            }
            if count(&new.body, &n) == 1 {
                new.body.remove(at);
            }
            let text = render(source, &new);
            if on.agrees(&text, header, &asm) && !out.iter().any(|x| x.1 == text) {
                out.push((cs("member_pointer_regions"), text));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "member_pointer_regions.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "typedef unsigned char u8; typedef unsigned short u16; typedef unsigned int u32; typedef int s32; typedef short s16; typedef signed char s8;\ntypedef struct { s32 count; s32 part[4]; } List;\ntypedef struct { s32 a; List *list; s32 sum; } Owner;\n";

    fn children(body: &str) -> Vec<String> {
        let source = format!("{HEAD}void f(Owner *p) {{\nList *l;\ns32 i;\ns32 n;\n{body}\n}}\n");
        variants(&cs(&source), &cs("f"), &cs(""), &cs("")).into_iter().map(|x| x.1.into_iter().collect()).collect()
    }

    const TWO: &str = "l = p->list;\nn = 0;\nfor (i = 0; i < l->count; i++) { n += l->part[0]; }\nfor (i = 0; i < l->count; i++) { n += l->part[1]; }\np->sum = n;";

    #[test]
    fn each_loop_alone_and_all_together() {
        let all = children(TWO);
        assert!(all.iter().any(|t| !t.contains("l = ") && t.matches("p->list->count").count() == 2), "{all:?}");
        assert!(all.iter().any(|t| t.contains("i < l->count") && t.matches("p->list->count").count() == 1 && t.contains("+= l->part[1]")), "{all:?}");
        assert!(all.len() <= MOST);
    }

    #[test]
    fn a_member_set_in_between_is_not_read_again() {
        let all = children("l = p->list;\nn = 0;\np->list = 0;\nfor (i = 0; i < l->count; i++) { n += l->part[0]; }\np->sum = n;");
        assert!(all.is_empty(), "{all:?}");
    }

    #[test]
    fn without_a_loop_there_is_nothing_to_choose() {
        assert!(children("l = p->list;\nn = l->count;\ni = 0;\np->sum = n;").is_empty());
    }
}
