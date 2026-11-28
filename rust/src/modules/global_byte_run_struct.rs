//! global_byte_run_struct.py: consecutive byte or halfword globals copied one by one into locals, written as a struct
//! copy. Complete for every argument.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, re_m, slice, Edit};
use super::wave3_m_util::{grp, strip};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "global_byte_run_struct";
const TYPE: &str = r"(?:(?:signed|unsigned)\s+)?(?:char|short)|[su](?:8|16)";

fn type_size(kind: &str) -> Option<u64> {
    match kind {
        "s8" | "u8" | "char" | "signed char" | "unsigned char" => Some(1),
        "s16" | "u16" | "short" | "signed short" | "unsigned short" => Some(2),
        _ => None,
    }
}

/// `(start, end, normalised type, type start, type end)` of the one declaration, or `None`.
type Declaration = (usize, usize, String, usize, usize);

fn declaration(clean: &[char], begin: usize, end: usize, name: &[char], prefix: &str) -> Option<Declaration> {
    let region = slice(clean, begin, end);
    let nm: String = name.iter().collect();
    let found = finditer(&re_m(&format!(r"^[ \t]*{prefix}({TYPE})[ \t]+{nm}[ \t]*;[ \t]*\n?")), region, 0, region.len());
    if found.len() != 1 {
        return None;
    }
    let hit = &found[0];
    let ty: Text = region[hit[2].unwrap()..hit[3].unwrap()].to_vec();
    let kind = ty.split(|&c| crate::scan::py_isspace(c)).filter(|p| !p.is_empty()).map(|p| p.iter().collect::<String>()).collect::<Vec<_>>().join(" ");
    Some((begin + hit[0].unwrap(), begin + hit[1].unwrap(), kind, begin + hit[2].unwrap(), begin + hit[3].unwrap()))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let copy = re(&format!(r"(?<![\w.>])({IDENT})\s*=\s*(D_([0-9A-Fa-f]{{8}}))\s*;"));
    // _runs
    let mut runs: Vec<Vec<Vec<Option<usize>>>> = vec![];
    let mut run: Vec<Vec<Option<usize>>> = vec![];
    for hit in finditer(&copy, clean, part.opening, part.end) {
        if let Some(last) = run.last() {
            if strip(slice(clean, last[1].unwrap(), hit[0].unwrap())).is_empty() {
                run.push(hit);
                continue;
            }
        }
        if run.len() > 1 {
            runs.push(std::mem::take(&mut run));
        }
        run = vec![hit];
    }
    if run.len() > 1 {
        runs.push(run);
    }
    let mut result = vec![];
    for mut run in runs {
        let mut locals: Vec<Option<Declaration>> = run
            .iter()
            .map(|h| declaration(clean, part.opening, part.end, grp(clean, h, 1).unwrap(), ""))
            .collect();
        while matches!(locals.last(), Some(None)) {
            run.pop();
            locals.pop();
        }
        if !(1 < run.len() && run.len() <= 8) {
            continue;
        }
        let externs: Vec<Option<Declaration>> = run
            .iter()
            .map(|h| declaration(clean, 0, part.opening, grp(clean, h, 2).unwrap(), r"extern[ \t]+"))
            .collect();
        if locals.iter().any(|l| l.is_none()) || externs.iter().any(|l| l.is_none()) {
            continue;
        }
        let locals: Vec<Declaration> = locals.into_iter().flatten().collect();
        let externs: Vec<Declaration> = externs.into_iter().flatten().collect();
        let kind = locals[0].2.clone();
        let size = type_size(&kind);
        let addresses: Vec<u64> = run
            .iter()
            .map(|h| u64::from_str_radix(&grp(clean, h, 3).unwrap().iter().collect::<String>(), 16).unwrap())
            .collect();
        let Some(size) = size else { continue };
        if locals.iter().any(|d| d.2 != kind)
            || externs.iter().any(|d| type_size(&d.2) != Some(size))
            || addresses != (0..run.len() as u64).map(|i| addresses[0] + i * size).collect::<Vec<_>>()
        {
            continue;
        }
        let body = slice(clean, part.opening, part.end);
        let count = |word: &[char]| -> usize {
            let w: String = word.iter().collect();
            let r = re(&format!(r"\b{w}\b"));
            finditer(&r, body, 0, body.len()).len()
        };
        if run.iter().any(|h| count(grp(clean, h, 2).unwrap()) != 1) {
            continue;
        }
        if run[1..].iter().any(|h| count(grp(clean, h, 1).unwrap()) != 2) {
            continue;
        }
        let first = grp(clean, &run[0], 1).unwrap().to_vec();
        let f: String = first.iter().collect();
        let addr_taken = finditer(&re(&format!(r"(?<!&)&\s*{f}\b(?!\s*\[)")), body, 0, body.len()).len();
        if count(&first) != 2 + addr_taken {
            continue;
        }
        let mut record = format!("__repair_run{}", run.len());
        loop {
            if re(&format!(r"\b{record}\b")).search(clean, 0).is_none() {
                break;
            }
            record.push('b');
        }
        let members: Vec<String> = (0..run.len()).map(|i| format!("{kind} f{i};")).collect();
        let ext = &externs[0];
        let mut edits: Vec<Edit> = vec![
            (ext.0, ext.0, cs(&format!("typedef struct {{ {} }} {record};\n", members.join(" ")))),
            (ext.3, ext.4, cs(&record)),
            (locals[0].3, locals[0].4, cs(&record)),
            (
                run[0][0].unwrap(),
                run[run.len() - 1][1].unwrap(),
                cs(&format!("{f} = {};", grp(clean, &run[0], 2).unwrap().iter().collect::<String>())),
            ),
        ];
        for d in &locals[1..] {
            edits.push((d.0, d.1, vec![]));
        }
        result.push((FAMILY.to_string(), edit(source, &edits)));
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "global_byte_run_struct.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
