//! copied_original_overwritten: a resolved handle copied into a typed local, with its first members read through the
//! original and the original then overwritten, before and after the copy's uses.
//!
//! ```text
//! o += base;                                   o += base;
//! c = (T *)o;                                  do { c = (T *)o; } while (0);
//! c->a = 1;                                    ((T *)o)->a = 1;
//! c->s->b = 2;                          ->     ((T *)o)->s->b = 2;
//! c->n = 0;                                    o = (u32)self; c->n = 0;
//! *slot = 0;                                   o = (u32)self; *slot = 0;
//! ```
//!
//! Why (GCC): while both hold the same value, cse writes the older register in place of the copy, so a target that uses
//! two registers for one pointer needs the original to change before the copy is used. The stores are dead and flow
//! deletes them, but they end the equality (the first) and keep the copy from being the original's last word (the
//! second). Either alone is thousands worse. What is overwritten with has to be a live value: a constant would get a
//! register of its own. A 174-instruction GBA actor routine, old_agbcc -mthumb-interwork -O2: 15 -> 95, with only two
//! registers exchanged, and 0 with loop weights after it (docs of the app's fence_solver.py).
//!
//! No JSON rule can carry this: which reads go through the original, up to a place between two statements, is a choice
//! over every use of the copy, and a rule names no use by its position.
use super::csource::{blank, find};
use super::statement_spans::{closed, declaration, statement_end, statement_start, uses, word};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "copied_original_overwritten";
/// How many of the copy's first uses may go through the original.
const MAX_SPLIT: usize = 4;
const MAX_VALUES: usize = 2;
const MAX_CHILDREN: usize = 12;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 643,
    lanes: &["beam", "local"],
    archs: &["arm"],
    directives: false,
    sdk: false,
};

type Edit = (usize, usize, String);

fn edited(text: &str, mut edits: Vec<Edit>) -> String {
    edits.sort_by_key(|e| (e.0, e.1));
    let (mut out, mut seen) = (String::with_capacity(text.len() + 200), 0);
    for (a, z, new) in edits {
        // a use inside a statement that goes
        if a < seen {
            continue;
        }
        out.push_str(&text[seen..a]);
        out.push_str(&new);
        seen = z;
    }
    out + &text[seen..]
}

/// `name = (T *)from;` or `name = from;` at `at`: `(end, the cast, from)`.
fn copy_at<'a>(clean: &'a str, at: usize, name: &str) -> Option<(usize, &'a str, &'a str)> {
    let rest = clean[at + name.len()..].trim_start().strip_prefix('=')?;
    let stop = rest.find(';')?;
    let mut value = rest[..stop].trim();
    let mut cast = "";
    if value.starts_with('(') {
        let z = closed(value.as_bytes(), 0)?;
        cast = value[1..z - 1].trim();
        value = value[z..].trim();
        if !cast.bytes().all(|c| word(c) || c == b' ' || c == b'*') || !cast.contains('*') {
            return None;
        }
    }
    let plain = !value.is_empty() && value.bytes().all(word) && !value.as_bytes()[0].is_ascii_digit();
    plain.then(|| (clean.len() - rest.len() + stop + 1, cast, value))
}

fn declared(clean: &str, open: usize, end: usize) -> Vec<(String, String)> {
    let (b, mut at, mut out) = (clean.as_bytes(), open + 1, vec![]);
    while let Some(stop) = b[at..end].iter().position(|&c| c == b';').map(|p| at + p + 1) {
        if let Some((kind, name)) = declaration(&clean[at..stop]) {
            out.push((kind.to_string(), name.to_string()));
        } else if !clean[at..stop].contains('=') && !clean[at..stop].contains('[') {
            break;
        }
        at = stop;
    }
    out
}

/// Is every loop keyword of the span one of a one-shot loop?
fn straight(clean: &str) -> bool {
    let b = format!(" {clean} ");
    let b = b.as_bytes();
    let has = |w: &str| uses(b, w, 1, b.len());
    let once = |&u: &usize| std::str::from_utf8(&b[u + 5..]).is_ok_and(|s| s.trim_start().starts_with("(0)"));
    has("for").is_empty() && has("goto").is_empty() && has("while").iter().all(once)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((start, end)) = find(source, name) else { return vec![] };
    if !source.iter().all(char::is_ascii) {
        return vec![];
    }
    let text: String = source.iter().collect();
    let clean: String = blank(source).iter().collect();
    let b = clean.as_bytes();
    let Some(open) = (start..end).find(|&i| b[i] == b'{') else { return vec![] };
    if clean[open..end].contains('#') {
        return vec![];
    }
    let locals = declared(&clean, open, end);
    let kind_of = |n: &str| locals.iter().find(|l| l.1 == n).map(|l| l.0.clone());
    let signature = &clean[start..open];
    let params: Vec<String> = signature[signature.find('(').map_or(0, |p| p + 1)..signature.rfind(')').unwrap_or(signature.len())]
        .split(',')
        .filter_map(|p| p.trim().rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '_').next().map(str::to_string))
        .filter(|p| !p.is_empty() && p != "void")
        .collect();
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for (kind, copy) in locals.iter().filter(|l| l.0.ends_with('*')) {
        let all = uses(b, copy, open, end);
        for &at in &all {
            if statement_start(b, at) != at {
                continue;
            }
            let Some((stop, _, mut original)) = copy_at(&clean, at, copy) else { continue };
            // set once, and only read as a pointer after that
            let later: Vec<usize> = all.iter().copied().filter(|&u| u >= stop).collect();
            let through = |u: usize, n: &str| clean[u + n.len()..].trim_start().starts_with("->");
            if later.is_empty() || !later.iter().all(|&u| through(u, copy)) {
                continue;
            }
            let mut edits: Vec<Edit> = vec![];
            let mut splits: Vec<usize> = (1..later.len().min(MAX_SPLIT + 1)).collect();
            // `a = (T *)o; c = a;`: a is the original's own typed name
            let mut from = stop;
            if kind_of(original).is_some_and(|k| k.ends_with('*')) {
                let alias = original;
                let of = uses(b, alias, open, at);
                let Some((astop, _, o)) = of.last().filter(|&&u| statement_start(b, u) == u).and_then(|&u| copy_at(&clean, u, alias)) else { continue };
                let u = *of.last().unwrap();
                if !clean[astop..at].trim().is_empty() || kind_of(alias).as_ref() != Some(kind) {
                    continue;
                }
                let mut fine = true;
                for r in uses(b, alias, stop, end) {
                    let s = statement_start(b, r);
                    if through(r, alias) {
                        edits.push((r, r + alias.len(), format!("(({kind}){o})")));
                    } else if let Some(e) = never_true(&clean, s, alias) {
                        // scaffolding on the alias: it goes with it
                        edits.push((s, e, String::new()));
                    } else {
                        fine = false;
                    }
                }
                if !fine {
                    continue;
                }
                edits.push((u, astop, String::new()));
                original = o;
                splits = vec![0];
                from = astop;
            }
            let Some(word_kind) = kind_of(original).filter(|k| ["u32", "s32", "int"].contains(&k.as_str())) else { continue };
            let last = *later.last().unwrap();
            let Some(done) = statement_end(b, statement_start(b, last)) else { continue };
            if !uses(b, original, from, end).iter().all(|&u| u >= at && u < stop) || !straight(&clean[stop..done]) {
                continue;
            }
            // what it is overwritten with: a pointer or word still read after the copy's last use
            let live = |n: &String| n != original && n != copy && !uses(b, n, done, end).is_empty();
            let set = |n: &str| uses(b, n, open, at).iter().any(|&u| clean[u + n.len()..].trim_start().starts_with('='));
            let mut values: Vec<String> = locals.iter().filter(|l| (l.0.ends_with('*') || l.0 == "u32" || l.0 == "s32") && live(&l.1) && set(&l.1)).map(|l| l.1.clone()).collect();
            values.extend(params.iter().filter(|p| live(p)).cloned());
            values.truncate(MAX_VALUES);
            for value in &values {
                for &k in &splits {
                    let mut e = edits.clone();
                    e.push((at, stop, format!("do {{ {copy} = ({kind}){original}; }} while (0);")));
                    e.extend(later[..k].iter().map(|&u| (u, u + copy.len(), format!("(({kind}){original})"))));
                    let first = statement_start(b, later[k]);
                    // every read through the original has to be behind the first store
                    if k > 0 && later[k - 1] >= first {
                        continue;
                    }
                    let store = format!("{original} = ({word_kind}){value};");
                    e.push((first, first, format!("{store} ")));
                    e.push((done, done, format!(" {store}")));
                    let child = edited(&text, e);
                    out.push((cs(FAMILY), cs(&child)));
                    if out.len() == MAX_CHILDREN {
                        return out;
                    }
                }
            }
        }
    }
    out
}

/// `if ((u16)(u32)name & 0x10000) name++;` at `at`, which never runs: its end.
fn never_true(clean: &str, at: usize, name: &str) -> Option<usize> {
    let e = statement_end(clean.as_bytes(), at)?;
    let s: String = clean[at..e].chars().filter(|c| !c.is_whitespace()).collect();
    (s == format!("if((u16)(u32){name}&0x10000){name}++;") || s == format!("if((u16)(u32){name}&0x10000){name}=0;")).then_some(e)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "copied_original_overwritten.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(c: &str) -> Vec<String> {
        variants(&cs(c), &cs("f")).into_iter().map(|(_, b)| b.iter().collect()).collect()
    }

    const BEFORE: &str = "void f(Obj *obj) {\n    u32 o;\n    Obj *c;\n    o = g();\n    c = (Obj *)o;\n    c->a = 1;\n    c->b = 2;\n    c->n = 0;\n    h(obj);\n}\n";

    #[test]
    fn first_reads_go_through_the_original_and_it_is_overwritten_twice() {
        let got = children(BEFORE);
        assert_eq!(got.len(), 2);
        assert!(got[1].contains("    do { c = (Obj *)o; } while (0);\n    ((Obj *)o)->a = 1;\n    ((Obj *)o)->b = 2;\n    o = (u32)obj; c->n = 0; o = (u32)obj;\n    h(obj);"), "{}", got[1]);
    }

    #[test]
    fn a_typed_alias_is_the_original() {
        let c = BEFORE.replace("    Obj *c;\n", "    Obj *c;\n    Obj *a;\n").replace("    c = (Obj *)o;\n    c->a = 1;", "    a = (Obj *)o;\n    c = a;\n    a->a = 1;\n    if ((u16)(u32)a & 0x10000) a++;");
        let got = children(&c);
        assert_eq!(got.len(), 1);
        assert!(got[0].contains("    do { c = (Obj *)o; } while (0);\n    ((Obj *)o)->a = 1;\n    \n    o = (u32)obj; c->b = 2;\n    c->n = 0; o = (u32)obj;\n"), "{}", got[0]);
    }

    #[test]
    fn an_original_read_later_or_a_loop_refuses() {
        assert!(children(&BEFORE.replace("h(obj);", "h(obj, o);")).is_empty());
        assert!(children(&BEFORE.replace("    c->b = 2;", "    while (k()) c->b = 2;")).is_empty());
        assert!(children(&BEFORE.replace("h(obj);", "h();")).is_empty());
    }
}
