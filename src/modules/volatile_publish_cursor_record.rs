//! Rust-only repair: a display-list cursor written as word pointers and volatile publishes, written back as the
//! game's one-command-at-a-time post-increment of a global record pointer.
//!
//! An earlier search kept every store of the global cursor by publishing it through a volatile lvalue
//! (`*(void * volatile *)&G = next;`) and wrote each command through `s32 *` word pointers placed by hand
//! (`render = next + 2; render[0] = ...`). GCC 2.x needs neither: it has no dead-store pass, so every `G++` is stored
//! anyway, and a store through a *record* member cannot alias the scalar global (MEM_IN_STRUCT_P), so cse keeps the
//! cursor in a register instead of reloading it. The family reads the run's word offsets, keeps each word's value and
//! writes `c = G++; c->w0 = ...; c->w1 = ...;` per command, with `G` declared as a pointer to a two-word record when
//! the source declares it (and a cast-and-advance form when it does not). An N64 HUD routine (615 instructions, SN GCC
//! 2.8.1) went from 160 to 0 with this rewrite alone (hypothesis on the aliasing rule, measured on that function).
use super::csource::blank;
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "volatile_publish_cursor_record",
    families: &["volatile_publish_cursor_record"],
    needs: &["source", "name"],
    order: 94,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "volatile_publish_cursor_record";
const RECORD: &str = "CursorWords";

fn is_ident(s: &str) -> bool {
    let mut it = s.chars();
    matches!(it.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && it.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn word_type(s: &str) -> bool {
    matches!(s, "s32" | "u32" | "int" | "unsigned int" | "u32 volatile" | "Gfx")
}

/// `NAME`, `NAME + K` or `NAME - K` as (name, K).
fn offset_expr(e: &str) -> Option<(String, i64)> {
    let e = e.trim();
    if is_ident(e) {
        return Some((e.to_string(), 0));
    }
    for (op, sign) in [('+', 1), ('-', -1)] {
        if let Some((a, b)) = e.split_once(op) {
            let (a, b) = (a.trim(), b.trim());
            if is_ident(a) {
                if let Ok(k) = b.parse::<i64>() {
                    return Some((a.to_string(), sign * k));
                }
            }
        }
    }
    None
}

/// The publish lvalue `*(void * volatile *)&G` (spaces free) as `G`.
fn publish_target(lhs: &str) -> Option<String> {
    let squeezed: String = lhs.chars().filter(|c| !c.is_whitespace()).collect();
    let rest = squeezed.strip_prefix("*(void*volatile*)&")?;
    is_ident(rest).then(|| rest.to_string())
}

struct Run {
    start: usize,
    end: usize,
    global: String,
    words: BTreeMap<i64, String>,
}

/// Parse one run starting at the statement `T *X = G;` at `start` of `body`.
fn parse_run(body: &str, start: usize) -> Option<Run> {
    let mut off: BTreeMap<String, i64> = BTreeMap::new();
    let mut words: BTreeMap<i64, String> = BTreeMap::new();
    let mut global: Option<String> = None;
    let mut publishes = 0;
    let mut pos = start;
    let mut end = start;
    loop {
        let rest = &body[pos..];
        let Some(semi) = rest.find(';') else { break };
        let stmt = rest[..semi].trim();
        if stmt.contains('{') || stmt.contains('}') || stmt.contains('\n') && stmt.contains("//") {
            break;
        }
        let mut ok = false;
        if let Some((lhs, rhs)) = stmt.split_once('=').filter(|(l, r)| !l.ends_with(['+', '-', '!', '<', '>']) && !r.starts_with('=')) {
            let (lhs, rhs) = (lhs.trim(), rhs.trim());
            if let Some(g) = publish_target(lhs) {
                if global.as_deref() == Some(g.as_str()) && offset_expr(rhs).map_or(false, |(n, _)| off.contains_key(&n)) {
                    publishes += 1;
                    ok = true;
                }
            } else if let Some((ty, name)) = lhs.rsplit_once('*') {
                // `T *X = G` or `T *X = Y + k`
                let (ty, name) = (ty.trim(), name.trim());
                if word_type(ty) && is_ident(name) {
                    if global.is_none() {
                        if is_ident(rhs) {
                            global = Some(rhs.to_string());
                            off.insert(name.to_string(), 0);
                            ok = true;
                        }
                    } else if let Some((n, k)) = offset_expr(rhs).filter(|(n, _)| off.contains_key(n)) {
                        off.insert(name.to_string(), off[&n] + k);
                        ok = true;
                    }
                }
            } else if let Some((p, idx)) = lhs.strip_suffix(']').and_then(|l| l.split_once('[')) {
                if let (Some(base), Ok(i)) = (off.get(p.trim()), idx.trim().parse::<i64>()) {
                    if !words.contains_key(&(base + i)) && !rhs.contains(&*global.clone().unwrap_or_default()) {
                        words.insert(base + i, rhs.to_string());
                        ok = true;
                    }
                }
            } else if is_ident(lhs) && global.is_some() {
                if let Some((n, k)) = offset_expr(rhs).filter(|(n, _)| off.contains_key(n)) {
                    off.insert(lhs.to_string(), off[&n] + k);
                    ok = true;
                }
            }
        } else if let Some((lhs, k)) = stmt.split_once("+=") {
            if let (Some(v), Ok(k)) = (off.get(lhs.trim()).copied(), k.trim().parse::<i64>()) {
                off.insert(lhs.trim().to_string(), v + k);
                ok = true;
            }
        } else if global.is_some() && stmt.split(',').all(|d| {
            let d = d.trim().trim_start_matches(|c: char| c.is_ascii_alphanumeric() || c == '_' || c == ' ').trim();
            d.starts_with('*') && is_ident(d.trim_start_matches('*').trim())
        }) && word_type(stmt.split_whitespace().next().unwrap_or("")) {
            ok = true; // `s32 *a, *b;`
        }
        if !ok {
            break;
        }
        pos += semi + 1;
        end = pos;
    }
    let global = global?;
    let n = words.len() as i64;
    if publishes == 0 || n < 4 || n % 2 != 0 || words.keys().copied().ne(0..n) {
        return None;
    }
    Some(Run { start, end, global, words })
}

/// The `{` of `name`'s definition and the offset just past its closing brace.
fn locate(clean: &str, name: &str) -> Option<(usize, usize)> {
    let mut from = 0;
    while let Some(rel) = clean[from..].find(name) {
        let at = from + rel;
        from = at + name.len();
        let before_ok = at == 0 || !clean[..at].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_');
        let after = clean[from..].trim_start();
        if !before_ok || !after.starts_with('(') {
            continue;
        }
        let close_paren = from + clean[from..].find(')')?;
        let rest = &clean[close_paren + 1..];
        if !rest.trim_start().starts_with('{') {
            continue;
        }
        let open = close_paren + 1 + rest.find('{')?;
        let mut depth = 0i32;
        for (i, c) in clean[open..].char_indices() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some((open, open + i + 1));
                    }
                }
                _ => {}
            }
        }
        return None;
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let text: String = source.iter().collect();
    // Offsets below are byte offsets: only ASCII sources (the usual case) are read.
    if !text.is_ascii() {
        return vec![];
    }
    let clean: String = blank(source).iter().collect();
    // The definition is located by hand, not with `view`: saved bests often hold `#define` lines in the body.
    let name: String = name.iter().collect();
    let Some((open, close)) = locate(&clean, &name) else {
        return vec![];
    };
    let body = &clean[..close];
    if !body[open..].contains("volatile *)&") {
        return vec![];
    }
    let mut out = vec![];
    let mut at = open;
    while let Some(rel) = body[at..].find('*') {
        let star = at + rel;
        at = star + 1;
        // statement start: just after the previous `;`, `{` or `}`
        let stmt_start = body[..star].rfind([';', '{', '}']).map_or(open, |i| i + 1);
        if body[stmt_start..star].trim().is_empty() || !word_type(body[stmt_start..star].trim()) {
            continue;
        }
        let Some(run) = parse_run(body, stmt_start) else { continue };
        let g = &run.global;
        let lead: String = body[run.start..].chars().take_while(|c| c.is_whitespace()).collect();
        let indent = lead.rsplit('\n').next().unwrap_or("    ").to_string();
        let cmds: Vec<(&String, &String)> = run.words.values().collect::<Vec<_>>().chunks(2).map(|p| (p[0], p[1])).collect();
        let typedef = format!("typedef struct {{ u32 w0; u32 w1; }} {RECORD};\n");
        let extern_decl = ["void", "s32", "u32", "Gfx", "int"]
            .iter()
            .map(|t| format!("extern {t} *{g};"))
            .find_map(|d| text.find(&d).map(|i| (i, d.len())));
        let mut forms = vec![];
        if let Some((di, dl)) = extern_decl {
            let mut block = format!("{lead}{RECORD} *__cmd;");
            for (w0, w1) in &cmds {
                block += &format!("\n{indent}__cmd = {g}++;\n{indent}__cmd->w0 = {w0};\n{indent}__cmd->w1 = {w1};");
            }
            let mut s = String::new();
            s += &text[..di];
            s += &typedef;
            s += &format!("extern {RECORD} *{g};");
            s += &text[di + dl..run.start];
            s += &block;
            s += &text[run.end..];
            forms.push(s);
        }
        let mut block = format!("{lead}{RECORD} *__cmd;");
        for (w0, w1) in &cmds {
            block += &format!(
                "\n{indent}__cmd = ({RECORD} *){g};\n{indent}{g} = __cmd + 1;\n{indent}__cmd->w0 = {w0};\n{indent}__cmd->w1 = {w1};"
            );
        }
        let fn_line = text[..open].rfind('\n').map_or(0, |i| i + 1);
        let fn_line = text[..fn_line.saturating_sub(1)].rfind("\n\n").map_or(fn_line, |i| i + 2).min(fn_line);
        let mut s = String::new();
        s += &text[..fn_line];
        s += &typedef;
        s += &text[fn_line..run.start];
        s += &block;
        s += &text[run.end..];
        forms.push(s);
        for f in forms {
            let cand = cs(&f);
            if cand != source && !out.iter().any(|(_, c)| *c == cand) {
                out.push((cs(FAMILY), cand));
            }
        }
        at = run.end;
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "volatile_publish_cursor_record.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "extern void *gDisplayListPtr;\nextern s32 flag;\n\nvoid hud(void) {\n    if (flag != 0) {\n        s32 *next = gDisplayListPtr;\n        s32 *packet = next;\n        s32 *render, *prim;\n        next += 2;\n        packet[0] = 0xD9C0F9FB;\n        packet[1] = 0;\n        render = next + 2;\n        prim = next + 4;\n        *(void * volatile *)&gDisplayListPtr = next;\n        next[0] = 0xFCFFFFFF;\n        next[1] = 0xFFFDF6FB;\n        *(void * volatile *)&gDisplayListPtr = render;\n        render[0] = 0xE200001C;\n        render[1] = 0x507248;\n        *(void * volatile *)&gDisplayListPtr = prim;\n        *(void * volatile *)&gDisplayListPtr = next + 6;\n        prim[0] = 0xFA000000;\n        prim[1] = 0x505050FF;\n        flag = 0;\n    }\n}\n";

    #[test]
    fn writes_the_published_run_as_record_post_increments() {
        let res = variants(&cs(SRC), &cs("hud"));
        assert_eq!(res.len(), 2);
        let typed: String = res[0].1.iter().collect();
        assert!(typed.contains("extern CursorWords *gDisplayListPtr;"), "{typed}");
        assert!(typed.contains("__cmd = gDisplayListPtr++;\n        __cmd->w0 = 0xD9C0F9FB;\n        __cmd->w1 = 0;"), "{typed}");
        assert!(typed.contains("__cmd->w0 = 0xFA000000;\n        __cmd->w1 = 0x505050FF;\n        flag = 0;"), "{typed}");
        assert!(!typed.contains("volatile"), "{typed}");
        assert_eq!(typed.matches("gDisplayListPtr++").count(), 4);
        let cast: String = res[1].1.iter().collect();
        assert!(cast.contains("typedef struct { u32 w0; u32 w1; } CursorWords;\nvoid hud(void)"), "{cast}");
        assert!(cast.contains("__cmd = (CursorWords *)gDisplayListPtr;\n        gDisplayListPtr = __cmd + 1;"), "{cast}");
    }

    #[test]
    fn leaves_runs_with_gaps_alone() {
        let src = SRC.replace("        packet[1] = 0;\n", "");
        assert!(variants(&cs(&src), &cs("hud")).is_empty());
    }
}
