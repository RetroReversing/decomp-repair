//! record_call_inline: a local record filled member by member and passed to a call, as a `static inline` helper that owns
//! the record.
//!
//! ```text
//!                                     static inline void f_send(s32 i) { Event ev; ev.type = 4; ev.port = i; post(&ev); }
//! ev.type = 4;                        f_send(i);
//! ev.port = i;
//! post(&ev);
//! ```
//!
//! An inlined body has a frame slot and pseudo registers of its own: GCC 2.x then keeps the record's address in a saved
//! register, and a parameter's value is worked out at the call and stored later. Offered only with a sign of that:
//! - the target keeps a frame address in a saved register and passes it to a call: the runs' locals become parameters and
//!   the globals they read are read inside;
//! - the source fills the same members for the same call at two or more places: one helper whose parameters are the
//!   values, called at each.
//!
//! What keeps the meaning: the record is named only in the runs, so nothing else reads it; the values call nothing, assign
//! nothing and do not read the record; the stores and the call keep their order. A local passed by value is one the
//! function never takes the address of.
//!
//! Why no rule: a rule cannot move statements into a new function or count the places alike.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, span, Edit};
use super::{cs, escape, RustRepairMeta};
use std::collections::BTreeMap;

const FAMILY: &str = "record_call_inline";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "asm"],
    order: 196,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn found(pattern: &str, text: &str) -> bool {
    re(pattern).search(&cs(text), 0).is_some()
}

fn word(name: &str) -> String {
    format!(r"(?<![\w.])(?<!->){}\b", st(&escape(&cs(name))))
}

/// Whether the listing keeps a frame address in a saved register and hands it to a call.
fn holds_frame_address(asm: &str) -> bool {
    let code: Vec<String> = asm
        .lines()
        .filter_map(|l| Some(l.trim_start().strip_prefix("/*")?.split_once("*/")?.1.split_whitespace().collect::<Vec<_>>().join(" ")))
        .collect();
    let held = re(r"^addiu (\$s[0-7]), \$sp, (?:0x)?[0-9A-Fa-f]+$");
    code.iter().any(|line| {
        let line = cs(line);
        let Some(m) = held.match_at(&line, 0) else { return false };
        let r = st(group(&line, &m, 1));
        let passed = [format!(", {r}, $zero"), format!(", {r}")];
        code.iter().any(|l| (l.starts_with("addu $a") || l.starts_with("move $a")) && passed.iter().any(|p| l.ends_with(p.as_str())))
    })
}

/// One run: its statements' span, what it stores (member place, value span) and the call that ends it.
struct Run {
    start: usize,
    end: usize,
    record: String,
    stores: Vec<(String, (usize, usize))>,
    callee: String,
    arguments: String,
}

impl Run {
    fn shape(&self) -> (String, Vec<String>, String) {
        let text = cs(&self.arguments);
        let edits: Vec<Edit> = finditer(&re(&word(&self.record)), &text, 0, text.len()).iter().map(|m| (span(m, 0).0, span(m, 0).1, vec!['@'])).collect();
        (self.callee.clone(), self.stores.iter().map(|s| s.0.clone()).collect(), st(&edit(&text, &edits)))
    }
}

fn pure(value: &str) -> bool {
    !found(r"[A-Za-z_]\w*\s*\(|\+\+|--|(?<![=<>!])=(?!=)|(?:<<|>>)=|\]\s*\(|\{", value)
}

fn runs(c: &[char], from: usize, to: usize) -> Vec<Run> {
    let store = re(&format!(r"(?<=[;{{}}])\s*({IDENT})\s*\.\s*({IDENT}(?:\s*\[\s*(?:0[xX][0-9a-fA-F]+|[0-9]+)\s*\])?)\s*=(?!=)\s*([^;{{}}]+);"));
    let call = re(&format!(r"\s*({IDENT})\s*\("));
    let mut out: Vec<Run> = vec![];
    let mut at = from;
    while let Some(m) = store.search(&c[..to], at) {
        let (start, mut end) = (m[0].unwrap(), m[1].unwrap());
        let record = st(group(c, &m, 1));
        let mut stores = vec![(st(group(c, &m, 2)).split_whitespace().collect::<String>(), (m[6].unwrap(), m[7].unwrap()))];
        while let Some(n) = store.match_at(&c[..to], end) {
            if st(group(c, &n, 1)) != record {
                break;
            }
            stores.push((st(group(c, &n, 2)).split_whitespace().collect(), (n[6].unwrap(), n[7].unwrap())));
            end = n[1].unwrap();
        }
        at = end;
        let Some(k) = call.match_at(&c[..to], end) else { continue };
        let open = k[1].unwrap() - 1;
        let Some(closed) = close(c, open, '(', ')') else { continue };
        let mut semi = closed;
        while semi < to && c[semi].is_whitespace() {
            semi += 1;
        }
        let callee = st(group(c, &k, 1));
        let arguments = st(&c[open + 1..closed - 1]);
        if semi >= to || c[semi] != ';' || ["if", "while", "switch", "for"].contains(&callee.as_str()) || stores.len() < 2 {
            continue;
        }
        if !found(&format!(r"(?&)\s*{}(?![\w.\[])", st(&escape(&cs(&record)))), &arguments) || !pure(&arguments) {
            continue;
        }
        let leading = start + c[start..].iter().take_while(|ch| ch.is_whitespace()).count();
        out.push(Run { start: leading, end: semi + 1, record, stores, callee, arguments });
        at = semi + 1;
    }
    out
}

/// The members of `typedef struct { ... } T;` as name -> type, stars included.
fn members(c: &[char], ty: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let end = re(&format!(r"\}}\s*{}\s*;", st(&escape(&cs(ty)))));
    let Some(m) = end.search(c, 0) else { return out };
    let close_brace = m[0].unwrap();
    let Some(open) = (0..close_brace).rev().find(|&i| c[i] == '{') else { return out };
    let one = re(&format!(r"^\s*((?:(?:const|volatile|unsigned|signed|struct)\s+)*{IDENT})\s*(\**)\s*({IDENT})\s*(?:\[[^\]]*\])?\s*$"));
    for member in st(&c[open + 1..close_brace]).split(';') {
        let text = cs(member);
        if let Some(k) = one.match_at(&text, 0) {
            let stars = st(group(&text, &k, 2));
            let ty = st(group(&text, &k, 1));
            out.insert(st(group(&text, &k, 3)), if stars.is_empty() { ty } else { format!("{ty} {stars}") });
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let c = &part.clean;
    let all = runs(c, part.opening, part.end);
    if all.is_empty() {
        return vec![];
    }
    let held = holds_frame_address(&st(asm));
    // The function's head: back from the body to the end of what comes before it, past preprocessor lines.
    let Some(mut head) = (0..part.opening).rev().find(|&i| matches!(c[i], ';' | '}')).map(|i| i + 1) else { return vec![] };
    while head < part.opening && c[head].is_whitespace() {
        head += 1;
    }
    while c[head] == '#' {
        let Some(line) = (head..part.opening).find(|&i| c[i] == '\n') else { return vec![] };
        head = line + 1;
        while head < part.opening && c[head].is_whitespace() {
            head += 1;
        }
    }
    let records: std::collections::BTreeSet<&str> = all.iter().map(|r| r.record.as_str()).collect();
    let mut out = vec![];
    for record in records {
        let sites: Vec<&Run> = all.iter().filter(|r| r.record == record).collect();
        let r = st(&escape(&cs(record)));
        let declaration = re(&format!(r"(?<=[;{{}}])[ \t]*\n?[ \t]*((?:struct\s+)?{IDENT})\s+{r}\s*;[ \t]*\n?"));
        let Some(declared) = declaration.search(&c[..part.end], part.opening) else { continue };
        let ty = st(group(c, &declared, 1));
        let (da, db) = (declared[0].unwrap(), declared[1].unwrap());
        // The record is named nowhere but in its declaration and the runs.
        if finditer(&re(&word(record)), c, part.opening, part.end).iter().any(|m| {
            let at = span(m, 0).0;
            !(at >= da && at < db) && !sites.iter().any(|s| at >= s.start && at < s.end)
        }) {
            continue;
        }
        let taken = |v: &str| found(&format!(r"(?&)\s*{}\b(?!\s*(?:->|\.|\[))", st(&escape(&cs(v)))), &st(&c[part.opening..part.end]));
        if sites.iter().any(|s| s.stores.iter().any(|x| {
            let value = st(&c[x.1 .0..x.1 .1]);
            !pure(&value) || found(&word(record), &value)
        })) {
            continue;
        }
        let Some(helper) = (1..10).map(|n| format!("{}_send{n}", st(name))).find(|h| !st(c).contains(h.as_str())) else { continue };
        // The function's scalar locals and parameters, with their types.
        let signature = st(&c[head..part.opening]);
        let declared_type = |v: &str| -> Option<String> {
            let v = st(&escape(&cs(v)));
            let local = re(&format!(r"(?:(?<=[;{{}}])|(?<=[(,]))\s*((?:(?:const|unsigned|signed|struct)\s+)*{IDENT})(\s*\*+\s*|\s+){v}\s*(?=[;,)=])"));
            let text = cs(&format!("{signature}{}", st(&c[part.opening..part.end])));
            let m = local.search(&text, 0)?;
            let (ty, stars) = (st(group(&text, &m, 1)), st(group(&text, &m, 2)).trim().to_string());
            (ty != "return").then(|| if stars.is_empty() { ty } else { format!("{ty} {stars}") })
        };
        let child = |definition: String, calls: Vec<String>| {
            let mut edits: Vec<Edit> = vec![(head, head, cs(&definition)), (da, db, cs("\n"))];
            edits.extend(sites.iter().zip(calls).map(|(s, call)| (s.start, s.end, cs(&call))));
            edits.sort();
            (cs(FAMILY), edit(source, &edits))
        };
        let first = sites[0];
        let body = |values: Option<&[String]>| {
            let mut text = format!("    {ty} {record};\n");
            for (i, (place, at)) in first.stores.iter().enumerate() {
                let value = values.map_or_else(|| st(&source[at.0..at.1]).trim().to_string(), |v| v[i].clone());
                text.push_str(&format!("    {record}.{place} = {value};\n"));
            }
            text
        };
        let alike = sites.iter().all(|s| s.shape() == first.shape());
        // The same stores and call at two places: the values are the parameters.
        if alike && sites.len() > 1 {
            let types = members(c, &ty);
            let mut params = vec![];
            let mut names = vec![];
            for (i, (place, _)) in first.stores.iter().enumerate() {
                let member = place.split('[').next().unwrap_or("");
                let Some(t) = types.get(member) else { break };
                let t = if ["s8", "u8", "s16", "u16", "char", "short"].contains(&t.as_str()) { "s32" } else { t.as_str() };
                names.push(format!("v{i}"));
                params.push(format!("{t} v{i}"));
            }
            // Anything else the call takes must be the same at every place.
            let rest = sites.iter().all(|s| s.arguments == first.arguments);
            if names.len() == first.stores.len() && rest {
                let definition = format!("static inline void {helper}({}) {{\n{}    {}({});\n}}\n\n", params.join(", "), body(Some(&names)), first.callee, first.arguments);
                let calls = sites.iter().map(|s| {
                    let values: Vec<String> = s.stores.iter().map(|x| st(&source[x.1 .0..x.1 .1]).trim().to_string()).collect();
                    format!("{helper}({});", values.join(", "))
                });
                out.push(child(definition, calls.collect()));
            }
        }
        // The record's address is held in the target: the helper reads what it can and takes the locals.
        let same = alike && sites.iter().all(|s| s.arguments == first.arguments && s.stores.iter().zip(&first.stores).all(|(x, y)| st(&source[x.1 .0..x.1 .1]) == st(&source[y.1 .0..y.1 .1])));
        if held && same {
            let used = st(&c[first.start..first.end]);
            let mut seen = std::collections::BTreeSet::new();
            let mut params = vec![];
            let mut args = vec![];
            let mut fine = true;
            for m in finditer(&re(&format!(r"(?<![\w.])(?<!->){IDENT}")), &cs(&used), 0, used.chars().count()) {
                let (a, b) = span(&m, 0);
                let v: String = used.chars().skip(a).take(b - a).collect();
                if v == record || !seen.insert(v.clone()) {
                    continue;
                }
                let Some(t) = declared_type(&v) else { continue };
                if found(&format!(r"\b{}\s*\[", st(&escape(&cs(&v)))), &used) && !t.ends_with('*') || taken(&v) {
                    fine = false;
                    break;
                }
                params.push(format!("{t} {v}"));
                args.push(v);
            }
            if fine {
                let params = if params.is_empty() { "void".to_string() } else { params.join(", ") };
                let definition = format!("static inline void {helper}({params}) {{\n{}    {}({});\n}}\n\n", body(None), first.callee, first.arguments);
                let calls = sites.iter().map(|_| format!("{helper}({});", args.join(", ")));
                out.push(child(definition, calls.collect()));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "record_call_inline.variants" {
        return None;
    }
    if a.len() < 3 {
        return Some("ni".into());
    }
    Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELD: &str = "/* 0 80000000 00000000 */  addiu      $s5, $sp, 0x18\n/* 4 80000004 00000000 */  addu       $a0, $s5, $zero\n";
    const LOOP: &str = "typedef struct { s16 a[2]; s32 value; } Ev;\nvoid post(void *);\nextern s32 gTime;\n\nvoid f(void) {\n    Ev ev;\n    s32 i;\n\n    for (i = 0; i < 4; i++) {\n        ev.a[0] = 4;\n        ev.a[1] = i;\n        ev.value = gTime;\n        post(&ev);\n    }\n}\n";
    const TWICE: &str = "typedef struct { s16 type; s32 time; } Ev;\nvoid post(void *);\nextern s32 gTime;\n\nvoid f(s32 n) {\n    Ev ev;\n\n    if (n) {\n        ev.type = 1;\n        ev.time = gTime;\n        post(&ev);\n    }\n    ev.type = 3;\n    ev.time = n * 100;\n    post(&ev);\n}\n";

    fn all(source: &str, asm: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &cs(asm)).into_iter().map(|v| st(&v.1)).collect()
    }

    #[test]
    fn a_held_record_address() {
        assert!(holds_frame_address(HELD) && !holds_frame_address(""));
        let out = all(LOOP, HELD);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("static inline void f_send1(s32 i) {\n    Ev ev;\n    ev.a[0] = 4;\n    ev.a[1] = i;\n    ev.value = gTime;\n    post(&ev);\n}\n\nvoid f(void) {") && out[0].contains("        f_send1(i);\n") && !out[0].contains("    Ev ev;\n    s32 i;"), "{}", out[0]);
        assert!(all(LOOP, "").is_empty());
    }

    #[test]
    fn two_places_alike() {
        let out = all(TWICE, "");
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("static inline void f_send1(s32 v0, s32 v1) {\n    Ev ev;\n    ev.type = v0;\n    ev.time = v1;\n    post(&ev);\n}") && out[0].contains("f_send1(1, gTime);") && out[0].contains("f_send1(3, n * 100);"), "{}", out[0]);
    }

    #[test]
    fn a_record_read_elsewhere_stays() {
        assert!(all(&LOOP.replace("        post(&ev);\n    }\n", "        post(&ev);\n    }\n    post(&ev);\n"), HELD).is_empty());
        assert!(all(&LOOP.replace("ev.value = gTime;", "ev.value = clock();"), HELD).is_empty());
        assert!(all(&LOOP.replace("ev.value = gTime;", "ev.value = ev.a[0];"), HELD).is_empty());
        assert!(all(&LOOP.replace("    s32 i;\n", "    s32 i;\n    use(&i);\n"), HELD).is_empty());
    }
}
