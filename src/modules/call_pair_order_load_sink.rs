//! call_pair_order_load_sink.py: reader/writer call swaps and loads sunk past a call to their use.
use super::csource::{blank, find};
use super::wave3_m_util::*;
use super::{cs, RustRepairMeta};
use super::rx;
use crate::pyre::Regex;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "call_pair_order_load_sink",
    families: &["call_pair_order_load_sink", "call_pair_order_load_sink_all"],
    needs: &["source", "name", "asm"],
    order: 1000,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "call_pair_order_load_sink";
const COMBINED: &str = "call_pair_order_load_sink_all";
const I: &str = r"[A-Za-z_]\w*";

type Call = (Vec<char>, Vec<char>, Option<Vec<char>>);

fn call_re() -> Regex {
    rx(&[&cs(&format!(r"^[ \t]*(?:(?P<res>{I})\s*=\s*)?(?P<f>{I})\s*\(\s*(?:\(\s*\w+\s*\*\s*\)\s*)?(?P<a>{I})\s*[,)].*;\s*$"))], 0)
}

fn call(re: &Regex, line: &[char]) -> Option<Call> {
    let m = re.match_at(line, 0)?;
    // groups: 1 res, 2 f, 3 a
    Some((grp(line, &m, 2)?.to_vec(), grp(line, &m, 3)?.to_vec(), grp(line, &m, 1).map(|x| x.to_vec())))
}

fn orders(re: &Regex, lines: &[&[char]]) -> Vec<(Vec<char>, Vec<char>)> {
    let mut seen: Vec<(Vec<char>, Vec<char>)> = vec![];
    for w in lines.windows(2) {
        if let (Some(a), Some(b)) = (call(re, w[0]), call(re, w[1])) {
            if a.1 == b.1 && a.0 != b.0 && a.2.is_none() {
                let p = (a.0, b.0);
                if !seen.contains(&p) { seen.push(p); }
            }
        }
    }
    seen
}

fn swaps(re: &Regex, lines: &[&[char]]) -> Vec<usize> {
    let ord = orders(re, lines);
    let mut out = vec![];
    for i in 0..lines.len().saturating_sub(1) {
        if let (Some(a), Some(b)) = (call(re, lines[i]), call(re, lines[i + 1])) {
            if a.1 == b.1 && ord.contains(&(b.0.clone(), a.0.clone())) && a.2.is_some() && b.2.is_none() {
                out.push(i);
            }
        }
    }
    out
}

fn has_word(line: &[char], w: &[char]) -> bool {
    rx(&[&cs(r"\b"), w, &cs(r"\b")], 0).search(line, 0).is_some()
}

/// What the listing shows after a call: MIPS and PowerPC are read, another processor's listing shows nothing.
struct Listing {
    lines: Vec<Vec<char>>,
}

impl Listing {
    fn new(asm: &[char]) -> Self {
        Listing { lines: asm.split(|&c| c == '\n').map(|l| l.to_vec()).collect() }
    }

    /// The function a line calls; an empty name for a call through a register.
    fn called(line: &[char]) -> Option<Vec<char>> {
        let direct = rx(&[&cs(r"\s(?:jal|bl)\s+(\w+)")], 0);
        if let Some(m) = direct.search(line, 0) {
            return grp(line, &m, 1).map(|x| x.to_vec());
        }
        rx(&[&cs(r"\s(?:jalr|bctrl|blrl)\b")], 0).search(line, 0).map(|_| vec![])
    }

    /// Whether a line matching `what` follows a call of `f` with no other call between: the delay slot counts.
    fn after(&self, f: &[char], what: &Regex) -> bool {
        let mut inside = false;
        for line in &self.lines {
            if inside && what.search(line, 0).is_some() {
                return true;
            }
            if let Some(c) = Self::called(line) {
                inside = c == f;
            }
        }
        false
    }

    /// Whether a line matching `what` follows a store at `offset` from a pointer, with no call between.
    fn after_store(&self, offset: u64, what: &Regex) -> bool {
        let store = rx(&[&cs(&format!(r"\s(?:s[bhwd]|swc1|sdc1|st[bhw]|stfs|stfd)\s+\$?\w+,\s*(?:0x0*{offset:X}|0x0*{offset:x}|{offset})\((?!\$sp\)|r1\))\$?\w+\)"))], 0);
        let mut inside = false;
        for line in &self.lines {
            if inside && what.search(line, 0).is_some() {
                return true;
            }
            inside = Self::called(line).is_none() && (inside || store.search(line, 0).is_some());
        }
        false
    }

    /// Whether the call after one of `first` is one of `second`.
    fn in_order(&self, first: &[char], second: &[char]) -> bool {
        let calls: Vec<Vec<char>> = self.lines.iter().filter_map(|l| Self::called(l)).collect();
        calls.windows(2).any(|w| w[0] == first && w[1] == second)
    }

    fn stored_after(&self, f: &[char], symbol: &[char]) -> bool {
        self.after(f, &Self::store_of(symbol))
    }

    fn store_of(symbol: &[char]) -> Regex {
        rx(&[&cs(r"\s(?:s[bhwd]|swc1|sdc1|st[bhw]|stfs|stfd)\s[^\n]*(?:%lo\(|\s|,)"), symbol, &cs(r"(?:\)|@(?:l|sda21|sda2)\b)")], 0)
    }

    fn symbol_read_after(&self, f: &[char], symbol: &[char]) -> bool {
        self.after(f, &rx(&[&cs(r"\s(?:l[bhwd]u?|lwc1|ldc1|l[bhw]z|lha|lfs|lfd)\s[^\n]*(?:%lo\(|\s|,)"), symbol, &cs(r"(?:\)|@(?:l|sda21|sda2)\b)")], 0))
    }

    /// A load at `offset` from a pointer: not the stack's.
    fn offset_read_after(&self, f: &[char], offset: u64) -> bool {
        let zeroes = if offset == 0 { r"(?:0x0|0)?".to_string() } else { format!(r"(?:0x0*{offset:X}|0x0*{offset:x}|{offset})") };
        self.after(f, &rx(&[&cs(&format!(r"\s(?:l[bhwd]u?|lwc1|ldc1|l[bhw]z|lha|lfs|lfd)\s+\$?\w+,\s*{zeroes}\((?!\$sp\)|r1\))\$?\w+\)"))], 0))
    }
}

/// Whether `v` is declared in the body: a parameter or a local, not a global.
fn local(source: &[char], lines: &[&[char]], v: &[char]) -> bool {
    let declaration = rx(&[&cs(r"^\s*(?!(?:return|goto|else|extern)\b)[A-Za-z_]\w*[\s*]+(?:[^;=()]*,[\s*]*)?"), v, &cs(r"\s*(?:\[\s*\w*\s*\])?\s*[;,=]")], 0);
    let parameter = rx(&[&cs(r"^[A-Za-z_][\w\s*]*[\s*]\w+\s*\([^;{}]*[\s*]"), v, &cs(r"\s*[,)]")], re_m_flag());
    !v.starts_with(&['D', '_']) && (lines.iter().any(|l| declaration.match_at(l, 0).is_some()) || parameter.search(source, 0).is_some())
}

/// Whether the address of `v` is taken, so that a call may read or write it.
fn taken(source: &[char], v: &[char]) -> bool {
    rx(&[&cs(r"(?:^|[=(,{?:;]|\breturn\b)\s*(?:\([^()]*\)\s*)?(?&)\s*\(?\s*"), v, &cs(r"\b")], re_m_flag()).search(source, 0).is_some()
}

/// Whether the listing reads what `e` reads from memory after it calls `f`. False for a read this can't place.
fn read_after(source: &[char], lines: &[&[char]], listing: &Listing, f: &[char], e: &[char]) -> bool {
    let mut offsets = vec![];
    let unk = rx(&[&cs(r"(?:->|\.)unk([0-9A-Fa-f]+)\b")], 0);
    let mut rest = e.to_vec();
    for m in unk.find_all(&rest) {
        let digits: String = grp(&rest, &m, 1).unwrap().iter().collect();
        let Ok(k) = u64::from_str_radix(&digits, 16) else { return false };
        offsets.push(k);
    }
    rest = sub(&unk, &[], &rest, 0);
    // a member or an element this can't give an offset
    if rx(&[&cs(r"->|\[|[A-Za-z_]\w*\.[A-Za-z_]|\bM2C_")], 0).search(&rest, 0).is_some() {
        return false;
    }
    let deref = rx(&[&cs(r"(?:^|[-=(+*/&|^<>,?:!~%])\s*\*")], 0);
    if offsets.is_empty() && deref.search(&rest, 0).is_some() {
        offsets.push(0);
    }
    let symbols: Vec<Vec<char>> = rx(&[&cs(r"(?<![&\w.>])(?:[A-Za-z_]\w*)")], 0)
        .find_all(&rest)
        .iter()
        .map(|c| grp(&rest, c, 0).unwrap().to_vec())
        .filter(|w| !local(source, lines, w) && !is_type(w))
        .collect();
    symbols.iter().all(|g| listing.symbol_read_after(f, g)) && offsets.iter().all(|&k| listing.offset_read_after(f, k))
}

fn number(t: &[char]) -> Option<u64> {
    let t: String = t.iter().collect();
    t.strip_prefix("0x").map_or_else(|| t.parse().ok(), |h| u64::from_str_radix(h, 16).ok())
}

/// Whether `e` reads anything a store through a pointer could change.
fn reads_memory(source: &[char], lines: &[&[char]], e: &[char]) -> bool {
    rx(&[&cs(r"->|\[|[A-Za-z_]\w*\.[A-Za-z_]|\bM2C_|(?:^|[-=(+*/&|^<>,?:!~%])\s*\*")], 0).search(e, 0).is_some()
        || rx(&[&cs(r"(?<![&\w.>])(?:[A-Za-z_]\w*)")], 0).find_all(e).iter().any(|c| {
            let w = grp(e, c, 0).unwrap();
            !is_type(w) && !local(source, lines, w)
        })
}

fn is_type(w: &[char]) -> bool {
    let w: String = w.iter().collect();
    matches!(w.as_str(), "s8" | "u8" | "s16" | "u16" | "s32" | "u32" | "s64" | "u64" | "f32" | "f64" | "int" | "unsigned" | "signed" | "char" | "short" | "long" | "float" | "double" | "void" | "struct" | "sizeof" | "NULL" | "M2C_UNK")
}

fn re_m_flag() -> u32 {
    crate::pyre::MULTILINE
}

fn sinks(re: &Regex, source: &[char], lines: &[&[char]], listing: &Listing) -> Vec<(usize, usize)> {
    let load = rx(&[&cs(&format!(r"^[ \t]*(?P<v>{I})\s*=\s*(?P<e>[^;(]*\([^;]*\)[^;]*|[^;]*);\s*$"))], 0);
    let cast = rx(&[&cs(r"\(\s*\w+\s*\*\s*\)")], 0);
    let callish = rx(&[&cs(I), &cs(r"\s*\(")], 0);
    let brace = rx(&[&cs(r"[{}]")], 0);
    let ident = rx(&[&cs(I)], 0);
    let leaves = rx(&[&cs(r"^\s*[A-Za-z_]\w*\s*:(?!:)|\b(?:goto|return|case|default|break|continue)\b")], 0);
    let field = rx(&[&cs(r"^\s*M2C_FIELD\s*\(.*?,\s*(0x[0-9A-Fa-f]+|\d+)\s*\)\s*=(?!=)")], 0);
    let mut out = vec![];
    for (i, line) in lines.iter().enumerate() {
        let Some(m) = load.match_at(line, 0) else { continue };
        let (v, e) = (grp(line, &m, 1).unwrap(), grp(line, &m, 2).unwrap());
        if callish.search(&sub(&cast, &[], e, 0), 0).is_some() { continue; }
        if has_word(e, v) { continue; }
        let assign_v = rx(&[&cs(r"\s*"), v, &cs(r"\s*=(?!=)")], 0);
        let ws: Vec<Vec<char>> = ident.find_all(e).iter().map(|c| grp(e, c, 0).unwrap().to_vec()).collect();
        let mut crossed: Vec<Vec<char>> = vec![];
        // the offsets of `M2C_FIELD(p, T *, k) = ...;` stores passed
        let mut stores: Vec<Option<u64>> = vec![];
        for j in i + 1..(i + 12).min(lines.len()) {
            // a label or a jump ends the straight run the value can move within
            if brace.search(lines[j], 0).is_some() || leaves.search(lines[j], 0).is_some() { break; }
            if has_word(lines[j], v) {
                // a global's store passes a call only where the listing has it after that call, and so does a read
                // past a store, a global's own store and a read of memory need the listing to have them that way too
                let plain = local(source, lines, v) && !taken(source, v);
                let after_stores = stores.iter().all(|k| (plain || k.is_some_and(|k| listing.after_store(k, &Listing::store_of(v))))
                    && !ws.iter().any(|w| taken(source, w))
                    && !reads_memory(source, lines, e));
                let kept = !(crossed.is_empty() && stores.is_empty()) && after_stores
                    && crossed.iter().all(|f| (local(source, lines, v) && !taken(source, v) || listing.stored_after(f, v))
                        && (!ws.iter().any(|w| taken(source, w)) && read_after(source, lines, listing, f, e)));
                if kept && assign_v.match_at(lines[j], 0).is_none() { out.push((i, j)); }
                break;
            }
            if let Some(c) = call(re, lines[j]) {
                if c.0.iter().collect::<String>() == "M2C_FIELD" {
                    stores.push(field.match_at(lines[j], 0).and_then(|m| number(grp(lines[j], &m, 1).unwrap())));
                } else {
                    crossed.push(c.0);
                }
            } else if ws.iter().any(|w| {
                has_word(lines[j], w) && rx(&[&cs(r"\s*"), w, &cs(r"\s*=(?!=)")], 0).match_at(lines[j], 0).is_some()
            }) {
                break;
            }
        }
    }
    out
}

fn apply(lines: &[&[char]], sw: &[usize], sk: &[(usize, usize)]) -> Vec<Vec<char>> {
    let mut l: Vec<Vec<char>> = lines.iter().map(|x| x.to_vec()).collect();
    for &i in sw { l.swap(i, i + 1); }
    let mut moved = sk.to_vec();
    moved.sort_by(|a, b| b.0.cmp(&a.0)); // stable, descending by i
    for (i, j) in moved {
        let line = l.remove(i);
        l.insert(j - 1, line);
    }
    l
}

pub fn split_nl(t: &[char]) -> Vec<&[char]> {
    t.split(|&c| c == '\n').collect()
}

/// `variants(source, name, asm)`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', sp.0, sp.1) else { return vec![] };
    let lines = split_nl(&source[opening..sp.1]);
    let re = call_re();
    let listing = Listing::new(asm);
    // two calls change places only where the listing has them that way round
    let sw: Vec<usize> = swaps(&re, &lines)
        .into_iter()
        .filter(|&i| match (call(&re, lines[i]), call(&re, lines[i + 1])) {
            (Some(a), Some(b)) => listing.in_order(&b.0, &a.0),
            _ => false,
        })
        .collect();
    let sk: Vec<(usize, usize)> = sinks(&re, &clean, &lines, &listing).into_iter().filter(|s| !sw.iter().any(|&i| s.0 <= i + 1 && i <= s.1)).collect();
    let wrap = |ls: Vec<Vec<char>>| -> Vec<char> {
        let body: Vec<char> = ls.join(&'\n');
        join(&[&source[..opening], &body, &source[sp.1..]])
    };
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    if !sk.is_empty() {
        out.push((cs(COMBINED), wrap(apply(&lines, &[], &sk))));
        for &i in &sw { out.push((cs(COMBINED), wrap(apply(&lines, &[i], &sk)))); }
    }
    if !sw.is_empty() && (sw.len() > 1 || sk.is_empty()) {
        out.push((cs(COMBINED), wrap(apply(&lines, &sw, &sk))));
    }
    for s in sk.iter().take(6) { out.push((cs(FAMILY), wrap(apply(&lines, &[], &[*s])))); }
    for &i in sw.iter().take(6) { out.push((cs(FAMILY), wrap(apply(&lines, &[i], &[])))); }
    out.truncate(16);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_pair_order_load_sink.variants" => {
            let asm = if a.len() > 2 { text(a[2]) } else { vec![] };
            let r = variants(&text(a[0]), &text(a[1]), &asm);
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moved(body: &str, asm: &str) -> Vec<String> {
        let source = cs(&format!("void f(s32 k, s32 *p) {{\n    s32 n;\n{body}}}\n"));
        variants(&source, &cs("f"), &cs(asm)).iter().map(|(_, c)| c.iter().collect()).collect()
    }

    #[test]
    fn a_value_of_locals_moves_without_a_listing() {
        assert!(moved("    n = k + 1;\n    g(k);\n    h(n);\n", "")[0].contains("g(k);\n    n = k + 1;\n    h(n);"));
        // one whose address is taken is the callee's to change
        assert!(moved("    n = k + 1;\n    g(&k);\n    h(n);\n", "").is_empty());
    }

    #[test]
    fn a_global_store_moves_only_where_the_listing_stores_after_the_call() {
        let body = "    D_800 = k + 1;\n    g(k);\n    h(D_800);\n";
        assert!(moved(body, "").is_empty());
        assert!(moved(body, "  sw $v0, %lo(D_800)($at)\n  jal g\n  nop\n").is_empty());
        assert!(!moved(body, "  jal g\n  nop\n  sw $v0, %lo(D_800)($at)\n").is_empty());
        assert!(!moved(body, "  bl g\n  stw r3, D_800@sda21(r0)\n").is_empty());
    }

    #[test]
    fn a_read_moves_only_where_the_listing_loads_after_the_call() {
        let field = "    n = p->unk1C;\n    g(k);\n    h(n);\n";
        assert!(moved(field, "  lw $s0, 0x1C($s1)\n  jal g\n  nop\n").is_empty());
        assert!(!moved(field, "  jal g\n  lw $s0, 0x1C($s1)\n").is_empty());
        let global = "    n = D_800;\n    g(k);\n    h(n);\n";
        assert!(moved(global, "  jal g\n  nop\n").is_empty());
        assert!(!moved(global, "  jal g\n  nop\n  lw $a0, %lo(D_800)($at)\n").is_empty());
        assert!(moved("    n = p[k];\n    g(k);\n    h(n);\n", "  jal g\n  lw $s0, 0x0($s1)\n").is_empty());
    }

    #[test]
    fn a_value_passes_a_field_store_only_where_nothing_can_tell() {
        let field = "    M2C_FIELD(p, s32 *, 4) = 0;\n";
        assert!(!moved(&format!("    n = k + 8;\n{field}    h(n);\n"), "").is_empty());
        assert!(moved(&format!("    n = p->unk4;\n{field}    h(n);\n"), "").is_empty());
        let global = format!("    D_800 = k + 8;\n{field}    h(D_800);\n");
        assert!(moved(&global, "  sw $v0, %lo(D_800)($at)\n  sw $zero, 0x4($a1)\n").is_empty());
        assert!(!moved(&global, "  sw $zero, 0x4($a1)\n  sw $v0, %lo(D_800)($at)\n").is_empty());
        // a label ends the run
        assert!(moved("    n = k + 1;\n    g(k);\nloop_1:\n    h(n);\n", "").is_empty());
    }

    #[test]
    fn two_calls_change_places_only_in_the_listings_order() {
        let body = "    a(p);\n    b(p);\n    n = a(p);\n    b(p);\n    b(p);\n    a(p);\n";
        assert!(moved(body, "").is_empty());
    }
}
