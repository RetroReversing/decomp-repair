//! likely_branch_cursor.py: recover a KMC list loop whose branch-likely and call advance the same cursor.
//! `None` from a function: `abi_register_names` refused the assembly (a non-ASCII digit after `$`); keep the Python.
use super::integer_repair_support::{edit, view, IDENT};
use super::mips::abi_register_names;
use super::pattern_repairs::{close, group, re, re_m, slice, slice_from, span};
use super::wave3_m_util::finditer;
use super::escape;

const ROW: &str = r"^[ \t]*(?:/\*[^\n]*?\*/[ \t]*)?";
const SAVED: &str = r"\$s[0-7]";
const LABEL: &str = r"\.L\w+";
const SKIP: &str = ".Ldecomp_cursor_active";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn likely() -> crate::pyre::Regex {
    re_m(&r"@ROW@beql[ \t]+(?P<test>\$\w+),[ \t]*\$zero,[ \t]*(?P<join>@LABEL@)[ \t]*\n(?P<slot>@ROW@addu[ \t]+(?P<cursor>@SAVED@),[ \t]*(?P<next>@SAVED@),[ \t]*\$zero)[ \t]*\n"
        .replace("@ROW@", ROW)
        .replace("@LABEL@", LABEL)
        .replace("@SAVED@", SAVED))
}

fn contains(t: &[char], needle: &str) -> bool {
    let n: Vec<char> = needle.chars().collect();
    t.windows(n.len()).any(|w| w == &n[..])
}

struct Evidence {
    asm: Vec<char>,
    branch: Vec<Option<usize>>,
    names: std::collections::HashMap<String, usize>,
    release: Vec<char>,
}

impl Evidence {
    fn g(&self, key: &str) -> &[char] {
        group(&self.asm, &self.branch, self.names[key])
    }
}

/// `_evidence(asm)`: `Ok(None)` is Python's `None`, `Err(())` a refusal to keep the Python.
fn evidence(asm: &[char]) -> Result<Option<Evidence>, ()> {
    if !contains(asm, "beql") || contains(asm, SKIP) {
        return Ok(None);
    }
    let asm = abi_register_names(asm).ok_or(())?;
    let rx = likely();
    let candidates = finditer(&rx, &asm, 0, asm.len());
    if candidates.len() != 1 {
        return Ok(None);
    }
    let branch = candidates[0].clone();
    let gi = |k: &str| group(&asm, &branch, rx.names[k]).to_vec();
    let (cursor_t, next_t, test_t, join_t) = (gi("cursor"), gi("next"), gi("test"), gi("join"));
    let (cursor, successor) = (esc(&cursor_t), esc(&next_t));
    if cursor_t == next_t || test_t == "$zero".chars().collect::<Vec<_>>() || test_t == cursor_t || test_t == next_t {
        return Ok(None);
    }
    let tail_rx = re_m(
        &r"@ROW@jal[ \t]+(?P<release>@IDENT@)[ \t]*\n@ROW@addu[ \t]+@C@,[ \t]*@S@,[ \t]*\$zero[ \t]*\n^@J@:[ \t]*\n@ROW@bnez[ \t]+@C@,[ \t]*(?P<loop>@LABEL@)[ \t]*\n@ROW@nop[ \t]*$"
            .replace("@ROW@", ROW)
            .replace("@IDENT@", IDENT)
            .replace("@LABEL@", LABEL)
            .replace("@C@", &cursor)
            .replace("@S@", &successor)
            .replace("@J@", &esc(&join_t)),
    );
    let Some(tail) = tail_rx.search(&asm, 0) else { return Ok(None) };
    if branch[1].unwrap() >= tail[0].unwrap() {
        return Ok(None);
    }
    let load_rx = re_m(
        &r"@ROW@lw[ \t]+@S@,[ \t]*(?:0|0x0)?\(@C@\)[ \t]*\n\Z".replace("@ROW@", ROW).replace("@S@", &successor).replace("@C@", &cursor),
    );
    let Some(load) = load_rx.search(slice(&asm, 0, branch[0].unwrap()), 0) else { return Ok(None) };
    let loop_label = group(&asm, &tail, tail_rx.names["loop"]).to_vec();
    let loop_rx = re_m(&format!(r"^{}:[ \t]*\n", esc(&loop_label)));
    if loop_rx.search(slice(&asm, 0, load[0].unwrap()), 0).is_none() {
        return Ok(None);
    }
    let release = group(&asm, &tail, tail_rx.names["release"]).to_vec();
    Ok(Some(Evidence { asm: asm.clone(), branch, names: rx.names.clone(), release }))
}

pub fn applies(asm: &[char]) -> Option<bool> {
    evidence(asm).ok().map(|e| e.is_some())
}

pub fn draft_asm(asm: &[char]) -> Option<Vec<char>> {
    let Some(ev) = evidence(asm).ok()? else { return Some(asm.to_vec()) };
    let text = |k: &str| ev.g(k).iter().collect::<String>();
    let replacement = format!(
        "    bnez {}, {SKIP}\n    nop\n    addu {}, {}, $zero\n    b {}\n    nop\n{SKIP}:\n",
        text("test"),
        text("cursor"),
        text("next"),
        text("join")
    );
    let (a, b) = span(&ev.branch, 0);
    Some(edit(&ev.asm, &[(a, b, replacement.chars().collect())]))
}

/// `rewrite(source, name, asm, header='')`: `Ok(None)` is Python's `None`.
pub fn rewrite(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Result<Option<Vec<char>>, ()> {
    if !contains(source, "M2C_FIELD") {
        return Ok(None);
    }
    let Some(ev) = evidence(asm)? else { return Ok(None) };
    let release = ev.release.clone();
    let Some(part) = view(source, name) else { return Ok(None) };
    if re(r"\b(?:asm|__asm__|goto)\b").search(part.body(), 0).is_some() {
        return Ok(None);
    }
    let draft = re_m(&r"^(?P<indent>[ \t]+)(?P<next>temp_s[0-7]) = M2C_FIELD\((?P<cursor>var_s[0-7]), void \*\*, (?:0|0x0)\);\n(?P=indent)if \((?P<active>@IDENT@) == 0\) \{\n(?P=indent)[ \t]+(?P=cursor) = (?P=next);\n(?P=indent)\} else \{".replace("@IDENT@", IDENT));
    let clean = &part.clean;
    let hits = finditer(&draft, clean, part.opening + 1, part.end - 1);
    if hits.len() != 1 {
        return Ok(None);
    }
    let head = &hits[0];
    let hg = |k: &str| group(clean, head, draft.names[k]).to_vec();
    let (cursor, successor, indent, active) = (hg("cursor"), hg("next"), hg("indent"), hg("active"));
    let strip1 = |t: &[char]| -> Vec<char> { t[1..].to_vec() };
    let mut want_cursor: Vec<char> = "var_".chars().collect();
    want_cursor.extend(strip1(ev.g("cursor")));
    let mut want_next: Vec<char> = "temp_".chars().collect();
    want_next.extend(strip1(ev.g("next")));
    if cursor != want_cursor || successor != want_next {
        return Ok(None);
    }
    let (cs_, ss_, rs_) = (esc(&cursor), esc(&successor), esc(&release));
    let body = part.body();
    if re(&format!(r"&[ \t\n]*(?:\([ \t\n]*)*\b{cs_}\b")).search(body, 0).is_some() {
        return Ok(None);
    }
    for local in [&cs_, &ss_] {
        let decl = re_m(&format!(r"^[ \t]*{IDENT}[ \t*]+{local}[ \t]*(?=[;=,\[])"));
        if decl.find_all(body).len() != 1 {
            return Ok(None);
        }
    }
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    if re_m(&format!(r"^\s*#\s*define\s+(?:{cs_}|{ss_}|{rs_})\b")).search(&both, 0).is_some() {
        return Ok(None);
    }
    let head_end = head[1].unwrap();
    let end = match close(clean, head_end - 1, '{', '}') {
        Some(e) if e != 0 => e,
        _ => return Ok(None),
    };
    let ind = esc(&indent);
    let tail_rx = re_m(&format!(r"^[ \t]+{cs_} = {ss_};\n[ \t]+{rs_}\(\);\n{ind}\}}\Z"));
    let Some(tail) = tail_rx.search(slice(clean, head_end, end), 0) else { return Ok(None) };
    let loop_test = re(&format!(r"\n[ \t]*\}} while \({cs_} != (?:NULL|0)\);"));
    if loop_test.match_at(slice_from(clean, end), 0).is_none() {
        return Ok(None);
    }
    let head_start = head[0].unwrap();
    let nl = |from: usize| source[from..].iter().position(|c| *c == '\n').map(|p| from + p + 1);
    let if_start = nl(head_start).ok_or(())?;
    let tail_start = head_end + tail[0].unwrap();
    let advance_end = nl(tail_start).ok_or(())?;
    let t = |v: &[char]| v.iter().collect::<String>();
    let first: Vec<char> = format!("{}if ({} != 0) {{", t(&indent), t(&active)).chars().collect();
    let last: Vec<char> = format!("\n{}{} = {};", t(&indent), t(&cursor), t(&successor)).chars().collect();
    Ok(Some(edit(source, &[(if_start, head_end, first), (tail_start, advance_end, vec![]), (end, end, last)])))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "likely_branch_cursor.applies" => Some(applies(&text(a[0])).map_or("ni".into(), b)),
        "likely_branch_cursor.draft_asm" => Some(draft_asm(&text(a[0])).map_or("ni".into(), |t| s(&t))),
        "likely_branch_cursor.rewrite" => {
            let header = if a.len() < 4 || a[3] == "none" { vec![] } else { text(a[3]) };
            Some(match rewrite(&text(a[0]), &text(a[1]), &text(a[2]), &header) {
                Ok(r) => opt(r, |t| s(&t)),
                Err(()) => "ni".into(),
            })
        }
        _ => None,
    }
}
