//! A scalar global declared and read as the first element of an array (`extern u8 g[];` and `g[0]`), one global per
//! child.
//!
//! Why (a hypothesis read from GCC 2.7.2's alias test, not traced line by line): `true_dependence` treats a
//! `MEM_IN_STRUCT_P` access through a varying address (an array element `a[i][j]`, a struct field through a pointer)
//! as unable to alias a scalar at a fixed address. A plain global is such a scalar, so loop.c hoists its load out of a
//! loop that stores into an array, and the schedulers move an array load above its store. The game's own source often
//! had the "scalar" inside an array or a record (the byte after it is another table), and its access is in-struct too:
//! the load stays in the loop (`lbu ($a2)` re-read each pass, the address held in a register) and the array load stays
//! below the store. Written as `g[0]` with an array declaration, the access is in-struct and the target's code follows.
//!
//! Case: a 338-instruction KMC GCC 2.7.2 -O2 -g N64 menu handler. `extern u8 gNumPlayers;` as `gNumPlayers[0]` made
//! its player-count loop re-read the count as the target does (715 -> 355), and `gMenuChoice[0] = 0;` kept a table
//! load below that store (300 -> 0). Each was one step, so a child per global lets a greedy chain take both.
use super::csource::{blank, find};
use super::pattern_repairs::{finditer, group, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "scalar_global_array_view",
    families: &["scalar_global_array_view"],
    needs: &["source", "name"],
    order: 180,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "scalar_global_array_view";
const MAX_CHILDREN: usize = 16;

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Every whole-word occurrence of `name` in `text` (already blanked), from `from`.
fn occurrences(text: &[char], name: &[char], from: usize) -> Vec<usize> {
    let mut out = Vec::new();
    let n = name.len();
    let mut i = from;
    while i + n <= text.len() {
        if text[i..i + n] == *name
            && (i == 0 || !is_ident(text[i - 1]))
            && (i + n == text.len() || !is_ident(text[i + n]))
        {
            out.push(i);
            i += n;
        } else {
            i += 1;
        }
    }
    out
}

fn prev_non_space(text: &[char], at: usize) -> Option<char> {
    text[..at].iter().rev().copied().find(|c| !c.is_whitespace())
}

fn next_non_space(text: &[char], at: usize) -> Option<char> {
    text[at..].iter().copied().find(|c| !c.is_whitespace())
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((fs, fe)) = find(source, name) else {
        return vec![];
    };
    let masked = blank(source);
    let decl_rx = re_m(
        r"^extern\s+((?:(?:unsigned|signed|volatile)\s+)*(?:u8|s8|u16|s16|u32|s32|f32|f64|int|short|char|long|float|double))\s+([A-Za-z_][A-Za-z0-9_]*)\s*;",
    );
    // A pointer global is a scalar too: a store through it, declared plainly, leaves the loaded pointer cached where
    // the game loads it again (a 904-instruction KMC GCC 2.7.2 N64 menu handler: 4133 -> 0 with `extern T *G[];`).
    let pointer_rx = re_m(
        r"^extern\s+((?:(?:const|unsigned|signed|volatile|struct|union)\s+)*[A-Za-z_][A-Za-z0-9_]*\s*\*[\s*]*)\b([A-Za-z_][A-Za-z0-9_]*)\s*;",
    );
    // The pointer globals first, those stored through ahead of the rest: only MAX_CHILDREN are offered.
    let mut pointers: Vec<(bool, usize, Vec<Option<usize>>)> = finditer(&pointer_rx, &masked, 0, fs)
        .into_iter()
        .map(|m| {
            let sym = group(source, &m, 2).to_vec();
            let uses = occurrences(&masked, &sym, m[1].unwrap());
            let stored = uses.iter().any(|&u| {
                masked[u + sym.len()..].iter().collect::<String>().trim_start().starts_with("->")
            });
            (!stored, usize::MAX - uses.len(), m)
        })
        .collect();
    pointers.sort_by_key(|p| (p.0, p.1));
    let declarations = pointers.into_iter().map(|p| (true, p.2)).chain(finditer(&decl_rx, &masked, 0, fs).into_iter().map(|m| (false, m)));
    let mut out = Vec::new();
    for (pointer, m) in declarations {
        if out.len() >= MAX_CHILDREN {
            break;
        }
        let (ds, de) = (m[0].unwrap(), m[1].unwrap());
        let ty: String = group(source, &m, 1).iter().collect();
        let ty = ty.trim_end();
        let sym: Vec<char> = group(source, &m, 2).to_vec();
        let uses = occurrences(&masked, &sym, de);
        if !uses.iter().any(|&u| u >= fs && u < fe) {
            continue;
        }
        // A member name, a call or an indexed use is not a plain read of this global: leave it alone.
        let plain = uses.iter().all(|&u| {
            let p = prev_non_space(&masked, u);
            let q = next_non_space(&masked, u + sym.len());
            let arrow = masked[..u].iter().rposition(|c| !c.is_whitespace()).is_some_and(|k| k >= 1 && masked[k] == '>' && masked[k - 1] == '-');
            // A pointer's address taken is the variable itself, which `G[0]` under `&` would not change: leave it.
            let before: String = masked[..u].iter().rev().filter(|c| !c.is_whitespace()).take(2).collect();
            let taken = before.starts_with('&') && before != "&&" && q != Some('-');
            p != Some('.') && !arrow && q != Some('(') && q != Some('[') && !(pointer && taken)
        });
        if !plain {
            continue;
        }
        let symbol: String = sym.iter().collect();
        let mut next: Vec<char> = source[..ds].to_vec();
        let gap = if ty.ends_with('*') { "" } else { " " };
        next.extend(format!("extern {ty}{gap}{symbol}[];").chars());
        let mut at = de;
        for &u in &uses {
            next.extend_from_slice(&source[at..u + sym.len()]);
            next.extend("[0]".chars());
            at = u + sym.len();
        }
        next.extend_from_slice(&source[at..]);
        out.push((cs(FAMILY), next));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "scalar_global_array_view.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod pointer_tests {
    use super::*;

    #[test]
    fn views_a_pointer_global_as_an_array_of_one() {
        let src = "extern Save *gSave;\nvoid func(void) {\n    gSave->coins = 1;\n    use(gSave, gSave->coins);\n    keep(&gSave->coins);\n}\n";
        let got: Vec<String> = variants(&cs(src), &cs("func")).into_iter().map(|(_, t)| t.into_iter().collect()).collect();
        assert_eq!(got.len(), 1, "{got:?}");
        assert!(got[0].contains("extern Save *gSave[];"), "{}", got[0]);
        assert!(got[0].contains("gSave[0]->coins = 1;\n    use(gSave[0], gSave[0]->coins);"), "{}", got[0]);
        let taken = src.replace("use(gSave, ", "use(&gSave, ");
        assert!(variants(&cs(&taken), &cs("func")).is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "extern u8 gNumPlayers;\nextern s16 gMenuChoices[][4];\nextern s16 gMenuChoice;\nextern s32 gOther;\n\
void f(void) {\n    u32 i;\n    u32 j;\n    for (j = 0; j < gNumPlayers; j++) {\n        for (i = 0; i < 4; i++) {\n            gMenuChoices[i][j] = 0;\n        }\n    }\n    gMenuChoice = 0; /* gMenuChoice */\n}\n";

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn one_child_per_scalar_global_the_function_reads() {
        let out = texts(SRC);
        assert_eq!(out.len(), 2, "{out:?}");
        assert!(out[0].contains("extern u8 gNumPlayers[];"));
        assert!(out[0].contains("j < gNumPlayers[0]; j++"));
        assert!(out[0].contains("gMenuChoice = 0;"));
        assert!(out[1].contains("extern s16 gMenuChoice[];"));
        assert!(out[1].contains("gMenuChoice[0] = 0; /* gMenuChoice */"));
        assert!(out[1].contains("j < gNumPlayers;"));
    }

    #[test]
    fn leaves_arrays_calls_and_members_alone() {
        let src = "extern s32 gFn;\nextern s32 gArr;\nextern s32 n;\nstruct S { s32 n; };\n\
void f(struct S *p) {\n    gFn(1);\n    gArr[2] = 0;\n    p->n = 1;\n    n = 2;\n}\n";
        let out = texts(src);
        assert!(out.is_empty(), "{out:?}");
    }
}
