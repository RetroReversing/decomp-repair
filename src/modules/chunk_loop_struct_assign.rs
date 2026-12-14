//! Rust-only repair: GCC's block-move loop, as a search left it (16-byte record chunks, fenced steps, a tail read
//! into argument-register temporaries), written back as the one struct assignment the game made.
//!
//! In an N64 game built with SN GCC 2.8.1 `-O2`, a function copied a 0x1C4-byte record and a 0x5C-byte record out of
//! two globals. GCC expands each struct assignment into `movstrsi`: a loop moving 16 bytes per turn through
//! `$a1`/`$a2`/`$a3`/`$t0`, then the 4- or 12-byte rest. m2c writes that loop back, and a search had rewritten it into
//! `M2C_FIELD(d, __repair_words4 *, 0) = *(__repair_words4 *) ((s8 *) s + 0)` chunks with fenced cursor steps, and
//! the tail as `var_a1 = M2C_FIELD(s, s32 *, 0); ...` followed by the stores. Its loop compiled to the target's
//! instructions in other registers (`$t0..$t3`, 390), and m2c had also passed the three tail temporaries to a later
//! call as phantom arguments (they were `$a1..$a3` still holding a value), initialised from the parameters at entry.
//!
//! The steps only pay off together (the struct copies alone scored 420 from 390), so the family offers:
//! 1. each loop and its tail as `*(__repair_blockN *) DST = *(__repair_blockN *) SRC;` (N the byte count),
//! 2. all of them, with the tail temporaries dropped from every call that passed them as trailing arguments, and the
//!    entry copies `t = argK;` and declarations that then have no use removed,
//! 3. with the target assembly: 2 plus each `((__repair_viewK_T *)&X)->field` view pointed at the symbol the target
//!    addresses as `%lo(Y)` and reads at offset K, when Y is named nowhere in the body (the search had moved the view
//!    onto the copied record's symbol).
//!
//! Child 3 matched that function (390 -> 0). m2c's plain word loop is `block_move_struct_assign`'s.
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "chunk_loop_struct_assign",
    families: &["chunk_loop_struct_assign"],
    needs: &["source", "name", "asm"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "chunk_loop_struct_assign";

type Text = Vec<char>;

fn is_ident(s: &str) -> bool {
    let mut c = s.chars();
    matches!(c.next(), Some(ch) if ch.is_ascii_alphabetic() || ch == '_') && c.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

fn parse_num(s: &str) -> Option<usize> {
    let s = s.trim();
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        usize::from_str_radix(h, 16).ok()
    } else {
        s.parse().ok()
    }
}

fn squash(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

/// A line's statement with search scaffolding peeled: comments, `do { ... } while (0);` and `{ ... }` wrappers.
fn peel(line: &str) -> String {
    let mut s = line.trim().to_string();
    while let (Some(a), Some(b)) = (s.find("/*"), s.find("*/")) {
        if b < a {
            break;
        }
        s.replace_range(a..b + 2, "");
        s = s.trim().to_string();
    }
    loop {
        let t = s.trim();
        if let Some(rest) = t.strip_prefix("do {") {
            let r = rest.trim_end();
            if let Some(inner) = r.strip_suffix("} while (0);") {
                s = inner.trim().to_string();
                continue;
            }
        }
        if t.starts_with('{') && t.ends_with('}') && t.len() >= 2 {
            s = t[1..t.len() - 1].trim().to_string();
            continue;
        }
        return t.to_string();
    }
}

/// `NAME = EXPR;` -> (NAME, EXPR).
fn assign(stmt: &str) -> Option<(String, String)> {
    let stmt = stmt.strip_suffix(';')?;
    let (l, r) = stmt.split_once('=')?;
    let (l, r) = (l.trim(), r.trim());
    if !is_ident(l) || r.starts_with('=') || l.ends_with(['!', '<', '>', '+', '-']) {
        return None;
    }
    Some((l.to_string(), r.to_string()))
}

/// `M2C_FIELD(D, __repair_wordsN *, 0x0) = *(__repair_wordsN *) ((s8 *) S + 0x0);` -> (D, S, N).
fn chunk(stmt: &str) -> Option<(String, String, usize)> {
    let q = squash(stmt);
    let rest = q.strip_prefix("M2C_FIELD(")?;
    let (d, rest) = rest.split_once(",__repair_words")?;
    let (n, rest) = rest.split_once("*,")?;
    let rest = rest.strip_prefix("0x0)=").or_else(|| rest.strip_prefix("0)="))?;
    let rest = rest.strip_prefix(&format!("*(__repair_words{n}*)"))?;
    let rest = rest.strip_prefix("((s8*)").or_else(|| rest.strip_prefix("((char*)"))?;
    let s = rest.strip_suffix("+0x0);").or_else(|| rest.strip_suffix("+0);"))?;
    (is_ident(d) && is_ident(s)).then(|| (d.to_string(), s.to_string(), parse_num(n).unwrap_or(0)))
}

/// `V += K;` -> V.
fn step(stmt: &str) -> Option<String> {
    let q = squash(stmt);
    let (v, k) = q.strip_suffix(';')?.split_once("+=")?;
    (is_ident(v) && parse_num(k).is_some()).then(|| v.to_string())
}

/// `} while (S != BOUND + K);` -> K (bytes from the source's start).
fn bound(stmt: &str, s: &str) -> Option<usize> {
    let q = squash(stmt);
    let rest = q.strip_prefix(&format!("}}while({s}!="))?;
    let inner = rest.strip_suffix(");")?;
    let k = inner.trim_end_matches(')').rsplit_once('+')?.1;
    parse_num(k)
}

/// `M2C_FIELD(V, s32 *, K)` -> (V, K).
fn field(expr: &str) -> Option<(String, usize)> {
    let q = squash(expr);
    let rest = q.strip_prefix("M2C_FIELD(")?.strip_suffix(')')?;
    let mut parts = rest.split(',');
    let (v, t, k) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || !is_ident(v) || !(t == "s32*" || t == "u32*" || t == "int*") {
        return None;
    }
    Some((v.to_string(), parse_num(k)?))
}

struct Loop {
    start: usize,
    stop: usize,
    dst: String,
    src: String,
    size: usize,
    temps: Vec<String>,
    cursors: Vec<String>,
}

fn find_loop(lines: &[String], at: usize) -> Option<Loop> {
    let (d, dexpr) = assign(&peel(&lines[at]))?;
    let (s, sexpr) = assign(&peel(lines.get(at + 1)?))?;
    if peel(lines.get(at + 2)?) != "do {" {
        return None;
    }
    let mut i = at + 3;
    let (cd, cs_, n) = chunk(&peel(lines.get(i)?))?;
    if cd != d || cs_ != s || n == 0 {
        return None;
    }
    i += 1;
    let mut stepped = vec![];
    while let Some(v) = lines.get(i).and_then(|l| step(&peel(l))) {
        stepped.push(v);
        i += 1;
    }
    stepped.sort();
    let mut want = vec![d.clone(), s.clone()];
    want.sort();
    if stepped != want {
        return None;
    }
    let body = bound(&peel(lines.get(i)?), &s)?;
    if body % (4 * n) != 0 || body == 0 {
        return None;
    }
    i += 1;
    let tail;
    let mut temps = vec![];
    if squash(&peel(lines.get(i)?)) == format!("*(s32*){d}=*(s32*){s};") {
        tail = 4;
        i += 1;
    } else {
        let mut loads = vec![];
        while let Some((t, e)) = lines.get(i).and_then(|l| assign(&peel(l))) {
            match field(&e) {
                Some((v, k)) if v == s && k == 4 * loads.len() => loads.push(t),
                _ => break,
            }
            i += 1;
        }
        for (k, t) in loads.iter().enumerate() {
            let st = squash(&peel(lines.get(i)?));
            if st != format!("M2C_FIELD({d},s32*,{})={t};", 4 * k) && st != format!("M2C_FIELD({d},s32*,0x{:X})={t};", 4 * k) {
                return None;
            }
            i += 1;
        }
        tail = 4 * loads.len();
        temps = loads;
    }
    Some(Loop { start: at, stop: i, dst: dexpr, src: sexpr, size: body + tail, temps, cursors: vec![d, s] })
}

fn uses(body: &[String], name: &str) -> usize {
    body.iter()
        .map(|l| {
            let b = l.as_bytes();
            l.match_indices(name)
                .filter(|(p, _)| {
                    let before = *p == 0 || !(b[p - 1].is_ascii_alphanumeric() || b[p - 1] == b'_');
                    let e = p + name.len();
                    let after = e >= b.len() || !(b[e].is_ascii_alphanumeric() || b[e] == b'_');
                    before && after
                })
                .count()
        })
        .sum()
}

/// Drops the names in `temps` from the end of every call's argument list that ends with them.
fn drop_trailing_args(line: &str, temps: &[String]) -> String {
    let mut out = line.to_string();
    let Some(close) = out.rfind(')') else { return out };
    let Some(open) = (0..close).rev().find(|&p| out.as_bytes()[p] == b'(') else { return out };
    let args: Vec<String> = out[open + 1..close].split(',').map(|a| a.trim().to_string()).collect();
    let mut keep = args.len();
    while keep > 1 && temps.contains(&args[keep - 1]) {
        keep -= 1;
    }
    if keep < args.len() {
        out.replace_range(open + 1..close, &args[..keep].join(", "));
    }
    out
}

/// The views `((__repair_viewK_T *)&X)->field` the target reads from another symbol: (X, K, Y).
fn retargets(body: &[String], asm: &str) -> Vec<(String, String)> {
    let mut found = vec![];
    let text = body.join("\n");
    let mut pos = 0;
    while let Some(p) = text[pos..].find("((__repair_view") {
        let at = pos + p;
        pos = at + 1;
        let rest = &text[at + "((__repair_view".len()..];
        let k: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        let Some(amp) = rest.find("*)&") else { continue };
        let sym: String = rest[amp + 3..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
        let Ok(k) = k.parse::<usize>() else { continue };
        let lines: Vec<&str> = asm.lines().collect();
        let mut cands: Vec<String> = vec![];
        for (n, l) in lines.iter().enumerate() {
            let Some(lo) = l.find("%lo(") else { continue };
            if !l.trim_start().starts_with("addiu") {
                continue;
            }
            let y: String = l[lo + 4..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
            let reg = l.trim_start()["addiu".len()..].trim().split(',').next().unwrap_or("").trim().to_string();
            let hit = lines[n + 1..].iter().take(8).any(|x| squash(x).contains(&format!(",{k}({reg})")) || squash(x).contains(&format!(",0x{k:x}({reg})")));
            if hit && y != sym && uses(body, &y) == 0 && !cands.contains(&y) {
                cands.push(y);
            }
        }
        if cands.len() == 1 && !found.iter().any(|(x, _): &(String, String)| *x == sym) {
            found.push((sym, cands.remove(0)));
        }
    }
    found
}

fn retarget(text: &str, from: &str, to: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(p) = rest.find("((__repair_view") {
        let seg_end = rest[p..].find("->").map(|e| p + e).unwrap_or(rest.len());
        out.push_str(&rest[..p]);
        out.push_str(&rest[p..seg_end].replace(&format!("&{from})"), &format!("&{to})")));
        rest = &rest[seg_end..];
    }
    out.push_str(rest);
    out
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let src: String = source.iter().collect();
    let name: String = name.iter().collect();
    let asm: String = asm.iter().collect();
    let lines: Vec<String> = src.split('\n').map(String::from).collect();
    let Some(head) = lines.iter().position(|l| l.contains(&format!("{name}(")) && l.trim_end().ends_with('{') && !l.trim_start().starts_with("return")) else {
        return vec![];
    };
    let Some(end) = (head + 1..lines.len()).find(|&i| lines[i] == "}") else { return vec![] };
    let mut loops = vec![];
    let mut i = head + 1;
    while i < end {
        if let Some(l) = find_loop(&lines, i) {
            i = l.stop;
            loops.push(l);
        } else {
            i += 1;
        }
    }
    if loops.is_empty() {
        return vec![];
    }
    let build = |chosen: &[&Loop], drop_args: bool, views: bool| -> Option<Text> {
        let mut body: Vec<String> = vec![];
        let mut sizes = vec![];
        let mut k = head + 1;
        while k < end {
            if let Some(l) = chosen.iter().find(|l| l.start == k) {
                let indent: String = lines[k].chars().take_while(|c| c.is_whitespace()).collect();
                let rec = format!("__repair_block{:X}", l.size);
                let dst = if is_ident(&l.dst) { l.dst.clone() } else { format!("({})", l.dst) };
                let s = if is_ident(&l.src) { l.src.clone() } else { format!("({})", l.src) };
                body.push(format!("{indent}*({rec} *) {dst} = *({rec} *) {s};"));
                if !sizes.contains(&l.size) {
                    sizes.push(l.size);
                }
                k = l.stop;
            } else {
                body.push(lines[k].clone());
                k += 1;
            }
        }
        if drop_args {
            let temps: Vec<String> = chosen.iter().flat_map(|l| l.temps.clone()).collect();
            if temps.is_empty() {
                return None;
            }
            body = body.iter().map(|l| drop_trailing_args(l, &temps)).collect();
            for t in &temps {
                // `t = argK;` entry copies and the declaration, once nothing reads `t`.
                let reads = body.iter().filter(|x| uses(std::slice::from_ref(*x), t) > 0)
                    .filter(|x| !matches!(assign(&peel(x)), Some((v, _)) if v == *t))
                    .filter(|x| !is_decl(x, t)).count();
                if reads == 0 {
                    body.retain(|x| uses(std::slice::from_ref(x), t) == 0);
                }
            }
        }
        let mut out: Vec<String> = lines[..head].to_vec();
        for size in &sizes {
            let rec = format!("__repair_block{size:X}");
            if !src.contains(&format!("}} {rec};")) {
                out.push(format!("typedef struct {{ s32 w[0x{size:X} / 4]; }} {rec};"));
            }
        }
        out.push(lines[head].clone());
        out.extend(body.clone());
        out.extend(lines[end..].iter().cloned());
        let mut text = out.join("\n");
        if views {
            let found = retargets(&body, &asm);
            if found.is_empty() {
                return None;
            }
            for (from, to) in found {
                if !src.contains(&format!(" {to}[]")) && !src.contains(&format!(" {to};")) {
                    text = text.replacen(&lines[head], &format!("extern char {to}[];\n{}", lines[head]), 1);
                }
                text = retarget(&text, &from, &to);
            }
        }
        Some(cs(&text))
    };
    let mut out: Vec<(Text, Text)> = vec![];
    let mut push = |t: Option<Text>| {
        if let Some(t) = t {
            if !out.iter().any(|(_, x)| *x == t) && t != source {
                out.push((cs(FAMILY), t));
            }
        }
    };
    let all: Vec<&Loop> = loops.iter().collect();
    for l in &loops {
        push(build(&[l], false, false));
    }
    if loops.len() > 1 {
        push(build(&all, false, false));
    }
    push(build(&all, true, false));
    if !asm.is_empty() {
        push(build(&all, true, true));
        push(build(&all, false, true));
    }
    out
}

/// `T NAME;` declares `name`.
fn is_decl(line: &str, name: &str) -> bool {
    let q = line.trim();
    q.ends_with(&format!(" {name};")) && !q.contains('=') && !q.contains('(')
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "chunk_loop_struct_assign.variants" => {
            let asm = if a.len() > 2 { text(a[2]) } else { vec![] };
            let v = variants(&text(a[0]), &text(a[1]), &asm);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        n if n.starts_with("chunk_loop_struct_assign.") => Some("ni".into()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "typedef struct { s32 w[4]; } __repair_words4;
typedef struct { unsigned char head[0x4]; int field; } __repair_view4_s32;
void f(void *arg0, s32 arg1, s32 arg2, s32 arg3) {
    s32 *var_v0_2;
    char *var_v0;
    char *var_v1;
    s32 var_a1;
    s32 var_a2;
    s32 var_a3;
    void *var_v1_2;

    var_a1 = arg1;
    var_a2 = arg2;
    var_a3 = arg3;
    if (D_A > 0) {
        do { var_v1 = arg0 + 0x18; } while (0);
        var_v0 = &D_B;
        do {
            M2C_FIELD(var_v1, __repair_words4 *, 0x0) = *(__repair_words4 *) ((s8 *) var_v0 + 0x0);
            /*__repair_loop_weight*/do { var_v0 += 0x10; } while (0);
            do { do { var_v1 += 0x10; } while (0); } while (0);
        } while (var_v0 != ((char *)&D_B + 0x1C0));
        *(s32 *)var_v1 = *(s32 *)var_v0;
        do { var_v1_2 = arg0 + 0x1DC; } while (0);
        var_v0_2 = D_C;
        do {
            do { M2C_FIELD(var_v1_2, __repair_words4 *, 0x0) = *(__repair_words4 *) ((s8 *) var_v0_2 + 0x0); } while (0);
            var_v0_2 += 4;
            { var_v1_2 += 0x10; }
        } while (var_v0_2 != (D_C + 0x50));
        var_a1 = M2C_FIELD(var_v0_2, s32 *, 0);
        var_a2 = M2C_FIELD(var_v0_2, s32 *, 4);
        var_a3 = M2C_FIELD(var_v0_2, s32 *, 8);
        do { M2C_FIELD(var_v1_2, s32 *, 0) = var_a1; } while (0);
        M2C_FIELD(var_v1_2, s32 *, 4) = var_a2;
        M2C_FIELD(var_v1_2, s32 *, 8) = var_a3;
    }
    (((__repair_view4_s32 *)&D_B)->field) = g(0xF, var_a1, var_a2, var_a3);
}
";
    const ASM: &str = "lui $s0, %hi(D_D)\naddiu $s0, $s0, %lo(D_D)\nlw $v0, 4($s0)\n";

    #[test]
    fn combined_child_copies_drops_phantoms_and_retargets() {
        let v = variants(&cs(SRC), &cs("f"), &cs(ASM));
        let texts: Vec<String> = v.iter().map(|(_, t)| t.iter().collect()).collect();
        let last = texts.iter().find(|t| t.contains("&D_D)->field")).expect("retargeted child");
        assert!(last.contains("*(__repair_block1C4 *) (arg0 + 0x18) = *(__repair_block1C4 *) (&D_B);"));
        assert!(last.contains("*(__repair_block5C *) (arg0 + 0x1DC) = *(__repair_block5C *) D_C;"));
        assert!(last.contains("typedef struct { s32 w[0x1C4 / 4]; } __repair_block1C4;"));
        assert!(last.contains("= g(0xF);"));
        assert!(!last.contains("var_a1"));
        assert!(!last.contains("do {\n"));
        assert!(last.contains("extern char D_D[];"));
    }

    #[test]
    fn single_loop_children_without_asm() {
        let v = variants(&cs(SRC), &cs("f"), &[]);
        assert!(v.len() >= 3);
        assert!(v.iter().all(|(f, _)| f.iter().collect::<String>() == FAMILY));
    }

    #[test]
    fn nothing_without_a_chunk_loop() {
        assert!(variants(&cs("void f(void) {\n    g();\n}\n"), &cs("f"), &[]).is_empty());
    }
}
