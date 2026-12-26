//! A run of stores to globals named by their address, `D_80001002 = 0; D_80001000 = p->b;`, in the order of the addresses.
//!
//! m2c writes the stores in the order the scheduler left them, and a search moves them further. A program that fills
//! neighbouring globals does it in the order it declares them, most often one record's members, and the constants and the
//! reads' registers follow the statements' order. Each run is sorted by itself; one child sorts them all, and with several
//! runs one more for each. A run is stores of constants, or of reads that no store of the run can change, and one that sits
//! in an empty loop's fence or goes through a block's own temporary is taken out of it first.
//!
//! `member_store_declaration_order` does the stores to one declared record. Not a JSON rule: a rule can't sort a run of any
//! length, and no swap of two neighbours pays alone.
use super::c_tree::{bodies_mut, each, map_body, read, rewritten, subst, walk, E, S};
use super::loop_tree::pure;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "address_named_stores_ascending";
/// The shortest run whose order says anything, and the widest hole between two of its addresses: two globals that happen
/// to be near each other are written in any order.
const SHORTEST: usize = 3;
const HOLE: u32 = 8;
pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 125,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

fn address(name: &str) -> Option<u32> {
    let hex = name.rsplit_once('_')?.1;
    (hex.len() == 8).then(|| u32::from_str_radix(hex, 16).ok())?
}

/// The address a statement stores to, and what it stores.
fn store(s: &S) -> Option<(u32, &str, &E)> {
    let S::Expr(E::Asg("=", a, v)) = s else { return None };
    let E::Id(n) = &**a else { return None };
    Some((address(n)?, n, v))
}

/// Fences and one-use temporaries of stores opened: `do { A = b; } while (0);`, `{ s32 t = b; A = c; B = t; }`.
fn open_up(list: &mut Vec<S>) {
    let mut k = 0;
    while k < list.len() {
        for b in bodies_mut(&mut list[k]) {
            open_up(b);
        }
        let inner = match &list[k] {
            S::Do(b, E::Num(0, _)) => Some(b.clone()),
            S::Block(b) => match b.first() {
                Some(S::Decl(vars)) if vars.iter().all(|v| v.init.as_ref().is_some_and(pure)) => {
                    let mut rest = b[1..].to_vec();
                    for v in vars {
                        let value = v.init.clone().unwrap_or(E::Num(0, String::new()));
                        map_body(&mut rest, &mut |e| subst(e, &v.name, &value));
                    }
                    Some(rest)
                }
                _ => None,
            },
            _ => None,
        };
        match inner.filter(|b| !b.is_empty() && b.iter().all(|s| store(s).is_some_and(|s| pure(s.2)))) {
            Some(b) => {
                let n = b.len();
                list.splice(k..=k, b);
                k += n;
            }
            None => k += 1,
        }
    }
}

/// The runs of a list in order of address: `only` for one of them. `n` counts those out of order that are long enough to
/// say something; without one there is no child, and with one the short runs are sorted beside it.
fn sorted(list: &mut [S], only: Option<usize>, n: &mut usize) {
    let mut at = 0;
    while at < list.len() {
        if store(&list[at]).is_none_or(|s| !pure(s.2)) {
            for b in bodies_mut(&mut list[at]) {
                sorted(b, only, n);
            }
            at += 1;
            continue;
        }
        // neighbours: the first six digits are the same
        let page = store(&list[at]).map(|s| s.0 >> 8);
        let end = (at..list.len()).find(|&k| store(&list[k]).is_none_or(|s| Some(s.0 >> 8) != page || !pure(s.2))).unwrap_or(list.len());
        let run = &list[at..end];
        let names: Vec<&str> = run.iter().filter_map(store).map(|s| s.1).collect();
        let once = names.iter().enumerate().all(|(k, n)| !names[..k].contains(n));
        let mut free = true;
        for (_, _, v) in run.iter().filter_map(store) {
            walk(v, &mut |e| free &= !matches!(e, E::Id(n) if names.contains(&n.as_str())));
        }
        let mut places: Vec<u32> = run.iter().filter_map(store).map(|s| s.0).collect();
        places.sort_unstable();
        let near = places.len() >= SHORTEST && places.windows(2).all(|w| w[1] - w[0] <= HOLE);
        if once && free && !run.is_sorted_by_key(|s| store(s).map(|s| s.0)) {
            if only.is_none_or(|o| near && o == *n) {
                list[at..end].sort_by_key(|s| store(s).map(|s| s.0));
            }
            *n += usize::from(near);
        }
        at = end;
    }
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let name: String = name.iter().collect();
    let Some((unit, func)) = read(source, header, &name) else { return vec![] };
    let mut raw = false;
    each(&func.body, &mut |s| raw |= matches!(s, S::Raw(_)));
    if raw {
        return vec![];
    }
    let mut plain = func.body.clone();
    open_up(&mut plain);
    let mut all = plain.clone();
    let mut runs = 0;
    sorted(&mut all, None, &mut runs);
    if runs == 0 {
        return vec![];
    }
    let mut out = vec![(cs(FAMILY), rewritten(source, &unit, &func, &all))];
    for k in (0..runs).filter(|_| runs > 1).take(8) {
        let mut one = plain.clone();
        sorted(&mut one, Some(k), &mut 0);
        out.push((cs(FAMILY), rewritten(source, &unit, &func, &one)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "address_named_stores_ascending.variants" {
        return None;
    }
    if a.len() < 2 {
        return Some("ni".into());
    }
    let v = variants(&text(a[0]), &text(a[1]), &text(a.get(2).copied().unwrap_or("")));
    Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(body: &str) -> Vec<String> {
        let source = format!("typedef struct {{ u8 a, b; }} P;\nextern u8 D_80001000, D_80001001, D_80001002, D_80002000, D_80002001, D_80002002, D_80002020;\nvoid f(P *p) {{\n{body}}}\n");
        variants(&cs(&source), &cs("f"), &[]).into_iter().map(|v| v.1.into_iter().collect::<String>().split_once("*p) {\n").unwrap().1.to_string()).collect()
    }

    #[test]
    fn a_run_is_sorted_with_its_fences_opened() {
        let out = all("    D_80001001 = 0;\n    do {\n        D_80001002 = p->b;\n    } while (0);\n    D_80001000 = p->a;\n    g();\n    D_80002002 = 3;\n    D_80002001 = 1;\n    D_80002000 = 2;\n");
        assert_eq!(out.len(), 3);
        assert_eq!(out[0], "    D_80001000 = p->a;\n    D_80001001 = 0;\n    D_80001002 = p->b;\n    g();\n    D_80002000 = 2;\n    D_80002001 = 1;\n    D_80002002 = 3;\n}\n");
        assert!(out[1].contains("D_80002001 = 1;\n    D_80002000 = 2;") && out[2].contains("D_80001001 = 0;\n    D_80001002 = p->b;\n    D_80001000"), "{out:?}");
    }

    #[test]
    fn two_stores_or_globals_far_apart_stay() {
        assert!(all("    D_80001001 = 0;\n    D_80001000 = 1;\n").is_empty());
        assert!(all("    D_80002020 = 0;\n    D_80002001 = 1;\n    D_80002000 = 1;\n").is_empty());
    }

    #[test]
    fn a_run_whose_stores_are_read_or_repeated_stays() {
        assert!(all("    D_80001002 = 0;\n    D_80001001 = 0;\n    D_80001000 = D_80001001;\n").is_empty());
        assert!(all("    D_80001002 = 0;\n    D_80001001 = 0;\n    D_80001000 = h();\n").is_empty());
        assert!(all("    D_80001001 = 0;\n    D_80001000 = 1;\n    D_80001001 = 2;\n").is_empty());
        assert!(all("    D_80001000 = 0;\n    D_80001001 = 1;\n    D_80001002 = 1;\n").is_empty());
    }
}
