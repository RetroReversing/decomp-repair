//! Rust-only repair: a pointer parameter the body never assigns copied into a second local at the top of the body,
//! with one of its uses reading the copy, `T *p_2 = p;` and `p_2` there.
//!
//! agbcc (GCC 2.9) gives the copy a pseudo of its own, so the one use reads another register than the rest and the
//! prologue's `mov` of the argument, or the registers the two live ranges get, follow the target's. A Python prototype
//! of this rewrite improved seven functions of a GBA game. `entry_parameter_copy` renames the parameter for all its
//! uses and leaves dereferenced pointers alone; `arm_pointer_parameter_copy` copies inside the arms of a test.
//! Families:
//! * `parameter_second_copy`: one child per use, at most 3 parameters and 8 uses of each.
//! * `parameter_second_copy_more`: where the function already has such a copy, one more use after it reads the copy,
//!   and the copy's assignment gets one more `do { } while (0)` around it. The second reader changes both pseudos'
//!   weights, so alone it is worse; a 74-instruction GBA function (old_agbcc -mthumb-interwork -O2) went 5 -> 65
//!   with the use, and 0 with the fence too. Both steps are one child, then the use alone.
//!
//! Past the first 8 uses only the member stores are offered (`p->m = ..;`), each alone, and a run of them on
//! consecutive lines as one child: the original wrote the last fields of an object through its second name. In a
//! 92-instruction GBA function (old_agbcc -mthumb-interwork -O2) it was the 16th use: 380 -> 0. A copy the function already has
//! counts whatever its name is, and there the last stores are offered in pairs too: a 102-instruction object setup went
//! 615 -> 0 with the store of a switch's default arm and the one after the switch, where the best single use (25) led
//! away from it.
//!
//! Same program: the parameter is never assigned, stepped or has its address taken, and no inner declaration reuses
//! its name, so the copy holds its value everywhere.
use super::integer_repair_support::{dominates, edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice, Edit};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "parameter_second_copy",
    families: &["parameter_second_copy", "parameter_second_copy_more"],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const PARAMETERS: usize = 3;
const USES: usize = 8;
/// Member stores past those, and runs of them, offered per parameter.
const LATE: usize = 16;
/// The last member stores tried two at a time where the function already has its copy.
const PAIRED: usize = 6;

/// `(name, type)` of each pointer parameter of the definition whose `{` is at `opening`.
fn pointers(clean: &[char], opening: usize) -> Vec<(Text, Text)> {
    let head = slice(clean, 0, opening);
    let Some(signature) = re(r"\(([^()]*)\)\s*\Z").search(head, 0) else { return vec![] };
    let piece = re(&format!(r"\s*((?:[A-Za-z_]\w*\s+)*[A-Za-z_]\w*\s*\*[\s*]*)({IDENT})\s*\Z"));
    head[signature[2].unwrap()..signature[3].unwrap()]
        .split(|&c| c == ',')
        .filter_map(|part| {
            let m = piece.match_at(part, 0)?;
            let kind: String = group(part, &m, 1).iter().collect();
            Some((group(part, &m, 2).to_vec(), cs(kind.trim())))
        })
        .collect()
}

/// Whether the `p` at `at` is stored through (`*p = 1`, `*(u8 *)p = 1`), which leaves `p` itself alone.
fn through(body: &[char], at: usize) -> bool {
    body[..at].iter().rev().find(|c| !c.is_whitespace()).is_some_and(|&c| c == '*')
        || re(r"\*\s*\)\s*\Z").search(&body[at.saturating_sub(12)..at], 0).is_some()
}

/// Whether the body assigns, steps, takes the address of or declares `p` again.
fn changed(body: &[char], p: &str) -> bool {
    let word = format!(r"(?<![\w.])(?<!->){p}\b");
    let assigned = re(&format!(r"{word}\s*(?:=(?!=)|\+\+|--|(?:[+\-*/%&|^]|<<|>>)=)"));
    let stored = finditer(&assigned, body, 0, body.len()).iter().any(|m| !through(body, m[0].unwrap()));
    let stepped = re(&format!(r"(?:\+\+|--|(?<!&)&)\s*(?:\(\s*)?{p}\b(?!\s*(?:->|\[|\.))")).search(body, 0).is_some();
    let declared = re_m(&format!(
        r"(?:^|[;{{])[ \t]*(?!(?:return|else|do|case|goto)\b)(?:[A-Za-z_]\w*[ \t]+)*[A-Za-z_]\w*[ \t*]+(?<=[ \t*]){p}[ \t]*(?:[;,=\[]|\))"
    ))
    .search(body, 0)
    .is_some();
    stored || stepped || declared
}

/// One more use of `p` read through the copy the body already makes of it, `copy = p;`.
fn more(source: &[char], clean: &[char], base: usize, body: &[char], p: &str, copy: &str) -> Vec<Text> {
    let word = format!(r"(?<![\w.])(?<!->){copy}\b");
    let set = re(&format!(r"(?<![\w.>*])((?:[A-Za-z_]\w*\s+)*[A-Za-z_]\w*\s*\*[\s*]*)?{copy}\s*=\s*{p}\s*;"));
    let sets = finditer(&set, body, 0, body.len());
    let [at] = &sets[..] else { return vec![] };
    // The copy holds the parameter from there on: that is its one write, and nothing takes its address.
    let assigned = re(&format!(r"{word}\s*(?:=(?!=)|\+\+|--|(?:[+\-*/%&|^]|<<|>>)=)"));
    let own = |i: usize| at[0].unwrap() <= i && i < at[1].unwrap();
    let again = finditer(&assigned, body, 0, body.len()).iter().any(|m| !own(m[0].unwrap()) && !through(body, m[0].unwrap()));
    if again || re(&format!(r"(?:\+\+|--|(?<!&)&)\s*(?:\(\s*)?{copy}\b(?!\s*(?:->|\[|\.))")).search(body, 0).is_some() {
        return vec![];
    }
    let (start, end) = (at[0].unwrap(), at[1].unwrap());
    // Out of the one-shot loops around it: they run the statement once whatever follows.
    let (mut from, mut to) = (start, end);
    let (open, shut) = (re(r"\bdo\s*\{\s*\Z"), re(r"\s*\}\s*while\s*\(\s*0\s*\)\s*;"));
    while let (Some(o), Some(c)) = (open.search(&body[..from], 0), shut.match_at(body, to)) {
        (from, to) = (o[0].unwrap(), c[1].unwrap());
    }
    // A declaration can't go into a loop of its own.
    let fence: Option<[Edit; 2]> = at[2].is_none().then(|| [(base + from, base + from, cs("do { ")), (base + to, base + to, cs(" } while (0);"))]);
    let uses = re(&format!(r"(?<![\w.])(?<!->){p}\b"));
    let found: Vec<(usize, usize)> = finditer(&uses, body, to, body.len())
        .iter()
        .filter(|m| dominates(clean, base + from, base + to, base + m[0].unwrap()))
        .map(|m| (m[0].unwrap(), m[1].unwrap()))
        .collect();
    let mut out = vec![];
    for &(start, end) in found.iter().take(USES) {
        let one: Edit = (base + start, base + end, cs(copy));
        if let Some([a, b]) = &fence {
            out.push(edit(source, &[a.clone(), b.clone(), one.clone()]));
        }
        out.push(edit(source, &[one.clone()]));
    }
    let late = late_stores(body, &found, USES);
    let last: Vec<(usize, usize)> = late.iter().filter(|s| s.len() == 1).map(|s| s[0]).take(PAIRED).collect();
    let pairs = last.iter().enumerate().flat_map(|(i, &a)| last[i + 1..].iter().map(move |&b| vec![b, a]));
    for stores in late.iter().cloned().chain(pairs.filter(|pair| !late.contains(pair))) {
        let edits: Vec<Edit> = stores.iter().map(|&(a, b)| (base + a, base + b, cs(copy))).collect();
        out.push(edit(source, &edits));
    }
    out
}

/// The local the body copies `p` into with a plain `q = p;` or `T *q = p;`, when there is one: `p_2` first.
fn existing(body: &[char], p: &str) -> Option<String> {
    let set = re(&format!(r"(?<![\w.>*])(?:(?:[A-Za-z_]\w*\s+)*[A-Za-z_]\w*\s*\*[\s*]*)?({IDENT})\s*=\s*{p}\s*;"));
    let own = format!("{p}_2");
    // A word that holds the pointer (m2c's `s32 q = p;`) can't stand where the parameter is dereferenced.
    let pointer = |q: &String| re(&format!(r"[A-Za-z_]\w*\s*\*[\s*]*{q}\s*[;,=]")).search(body, 0).is_some();
    let names: Vec<String> =
        finditer(&set, body, 0, body.len()).iter().map(|m| group(body, m, 1).iter().collect()).filter(pointer).collect();
    names.iter().find(|n| **n == own).or(names.first()).cloned()
}

/// The uses that are member stores after the first `skip` uses, as groups of uses that read the copy together: each
/// store alone, then every run of two or more on consecutive lines.
fn late_stores(body: &[char], found: &[(usize, usize)], skip: usize) -> Vec<Vec<(usize, usize)>> {
    let store = re(r"\s*->[^;{}=]*?(?:[+\-*/|&^]|<<|>>)?=(?!=)[^;{}]*;");
    let mut runs: Vec<(Vec<(usize, usize)>, usize)> = vec![];
    for &(start, end) in found {
        let begins = body[..start].iter().rev().find(|c| !c.is_whitespace()).is_none_or(|c| matches!(c, ';' | '{' | '}'));
        let Some(m) = store.match_at(body, end).filter(|_| begins) else { continue };
        match runs.last_mut() {
            Some((run, stop)) if body[*stop..start].iter().all(|c| c.is_whitespace()) => {
                run.push((start, end));
                *stop = m[1].unwrap();
            }
            _ => runs.push((vec![(start, end)], m[1].unwrap())),
        }
    }
    let early = &found[..skip.min(found.len())];
    let mut out: Vec<Vec<(usize, usize)>> =
        runs.iter().flat_map(|(run, _)| run).filter(|u| !early.contains(u)).map(|&u| vec![u]).collect();
    // The last stores of the function are the ones the second name was kept for.
    out.reverse();
    out.extend(runs.into_iter().rev().map(|(run, _)| run).filter(|run| run.len() > 1));
    out.truncate(LATE);
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let body = part.body();
    let base = part.opening + 1;
    let mut per: Vec<Vec<Text>> = vec![];
    let mut further: Vec<(Text, Text)> = vec![];
    for (parameter, kind) in pointers(&part.clean, part.opening) {
        if per.len() >= PARAMETERS {
            break;
        }
        let p: String = parameter.iter().collect();
        let copy = format!("{p}_2");
        if changed(body, &p) {
            continue;
        }
        if let Some(held) = existing(body, &p).filter(|_| further.is_empty()) {
            further = more(source, &part.clean, base, body, &p, &held).into_iter().map(|t| (cs("parameter_second_copy_more"), t)).collect();
        }
        if re(&format!(r"\b{copy}\b")).search(&part.clean, 0).is_some() {
            continue;
        }
        let uses = re(&format!(r"(?<![\w.])(?<!->){p}\b"));
        let found = finditer(&uses, body, 0, body.len());
        // a lone use would only rename the parameter
        if found.len() < 2 {
            continue;
        }
        let kind: String = kind.iter().collect();
        let gap = if kind.ends_with('*') { "" } else { " " };
        let declaration = cs(&format!("\n    {kind}{gap}{copy} = {p};"));
        let found: Vec<(usize, usize)> = found.iter().map(|m| (m[0].unwrap(), m[1].unwrap())).collect();
        let children = found
            .iter()
            .take(USES)
            .map(|&one| vec![one])
            .chain(late_stores(body, &found, USES))
            .map(|uses| {
                let mut edits: Vec<Edit> = vec![(base, base, declaration.clone())];
                edits.extend(uses.iter().map(|&(a, b)| (base + a, base + b, cs(&copy))));
                edit(source, &edits)
            })
            .collect();
        per.push(children);
    }
    let longest = per.iter().map(Vec::len).max().unwrap_or(0);
    (0..longest)
        .flat_map(|i| per.iter().filter_map(move |children| children.get(i)))
        .map(|child| (cs("parameter_second_copy"), child.clone()))
        .chain(further)
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "parameter_second_copy.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const TWO: &str = "void f(Obj *obj, s32 n) {\n    obj->a = n;\n    g(obj);\n}\n";

    #[test]
    fn one_child_per_use() {
        assert_eq!(
            run(TWO),
            vec![
                "void f(Obj *obj, s32 n) {\n    Obj *obj_2 = obj;\n    obj_2->a = n;\n    g(obj);\n}\n".to_string(),
                "void f(Obj *obj, s32 n) {\n    Obj *obj_2 = obj;\n    obj->a = n;\n    g(obj_2);\n}\n".to_string(),
            ]
        );
    }

    #[test]
    fn stores_through_it_leave_it_unchanged() {
        assert_eq!(run("void f(u8 *p) {\n    *p = 1;\n    *(u16 *)p = 2;\n}\n").len(), 2);
    }

    #[test]
    fn a_double_pointer_keeps_its_stars() {
        assert!(run("void f(struct A **p) {\n    g(p);\n    h(p);\n}\n")[0].contains("\n    struct A **p_2 = p;\n    g(p_2);"));
    }

    #[test]
    fn an_assigned_parameter_is_left() {
        for change in ["p = 0;", "p++;", "--p;", "p += 2;", "g(&p);", "if (x) p = q;", "{ u8 *p; }", "{ s32 p = 1; }"] {
            let src = format!("void f(u8 *p) {{\n    g(p);\n    {change}\n    g(p);\n}}\n");
            assert!(run(&src).is_empty(), "{change}");
        }
    }

    #[test]
    fn members_of_the_same_name_are_not_uses() {
        assert!(run("void f(u8 *p, S *s) {\n    s->p = 1;\n    s.p = p;\n}\n").iter().all(|c| !c.contains("->p_2")));
    }

    #[test]
    fn three_parameters_and_eight_uses() {
        let calls = "    g(a, b, c, d);\n".repeat(10);
        let src = format!("void f(u8 *a, u8 *b, u8 *c, u8 *d) {{\n{calls}}}\n");
        let out = run(&src);
        assert_eq!(out.len(), 24);
        assert!(out.iter().all(|c| !c.contains("d_2")));
    }

    #[test]
    fn a_second_use_goes_through_the_copy_there_is() {
        let src = "void f(Obj *obj) {\n    Obj *obj_2;\n    do { obj_2 = obj; } while (0);\n    if (g()) {\n        h(obj_2);\n    }\n    obj->a = 1;\n}\n";
        assert_eq!(
            run(src),
            vec![
                src.replace("do { obj_2 = obj; } while (0);", "do { do { obj_2 = obj; } while (0); } while (0);").replace("obj->a", "obj_2->a"),
                src.replace("obj->a", "obj_2->a"),
            ]
        );
        // a declaration's copy keeps its place
        let set = src.replace("    Obj *obj_2;\n    do { obj_2 = obj; } while (0);\n", "    Obj *obj_2 = obj;\n");
        assert_eq!(run(&set), vec![set.replace("obj->a", "obj_2->a")]);
        // made in one arm, or written again: it is not the parameter at the use
        assert!(run(&src.replace("do { obj_2 = obj; } while (0);\n    if (g()) {", "if (g()) {\n        obj_2 = obj;")).is_empty());
        assert!(run(&src.replace("h(obj_2);", "obj_2 = h();")).is_empty());
    }

    #[test]
    fn late_member_stores_and_runs_of_them_read_the_copy() {
        let reads = "    g(o->a);\n".repeat(9);
        let src = format!("void f(Obj *o) {{\n{reads}    if (g(0)) {{\n        o->b = 1;\n        o->c |= 2;\n    }}\n    h(o->d == 1);\n    o->e = 3;\n}}\n");
        let late: Vec<String> = run(&src).split_off(8);
        let copy = |uses: &[&str]| {
            let mut out = src.replacen("{\n", "{\n    Obj *o_2 = o;\n", 1);
            for u in uses {
                out = out.replace(&format!(" o->{u}"), &format!(" o_2->{u}"));
            }
            out
        };
        assert_eq!(late, vec![copy(&["e"]), copy(&["c"]), copy(&["b"]), copy(&["b", "c"])]);
    }

    #[test]
    fn a_copy_of_another_name_takes_one_more_use() {
        let src = "void f(Obj *arg0) {\n    Obj *obj = arg0;\n    arg0->a = 1;\n    g(arg0);\n}\n";
        let out = run(src);
        assert!(out.contains(&src.replace("arg0->a", "obj->a")), "{out:?}");
        assert!(out.contains(&src.replace("g(arg0)", "g(obj)")));
        // two late stores at once
        let reads = "    g(arg0->r);\n".repeat(8);
        let long = src.replace("    g(arg0);\n", &format!("{reads}    if (g(0)) {{\n        arg0->b = 0;\n    }}\n    g(1);\n    arg0->c = 0;\n"));
        assert!(run(&long).contains(&long.replace("arg0->b", "obj->b").replace("arg0->c", "obj->c")));
        // a word is not a pointer
        assert!(run(&src.replace("Obj *obj", "s32 obj")).iter().all(|c| !c.contains("obj->a") && !c.contains("g(obj)")));
    }

    #[test]
    fn a_scalar_is_left() {
        assert!(run("void f(s32 n) {\n    g(n);\n    g(n);\n}\n").is_empty());
    }
}
