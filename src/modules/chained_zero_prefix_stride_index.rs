//! Retype a stride-scaled `extern u8 arr[]` address expression (`((idx * K) << S) + arr`)
//! into a stride-sized struct array (`&arr[idx]`) and combine it with reverse-chained prefix
//! zero-store runs (`c = b = a = 0;`).
//!
//! On IDO 7.1 `-O2`, neither edit improves `aero-fighters-assaul` `func_8022C838` alone
//! (35 -> 70 for `&gViModeTable[arg3]`, 35 -> 85 for 2-way chain), while combining the
//! 3-way zero-store prefix with `&gViModeTable[arg3]` shifts constant `1` from `$v0` to `$t0`
//! and aligns all remaining `ugen` registers (`$t1..$t4`), reaching score 0 (35 -> 0).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "chained_zero_prefix_stride_index";
const LIMIT: usize = 12;
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 122,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Entry = (usize, usize);

fn parse_u32(slice: &[char]) -> Option<u32> {
    let s: String = slice.iter().collect();
    let s = s.trim();
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16).ok()
    } else {
        s.parse::<u32>().ok()
    }
}

/// Find runs of consecutive `lhs = 0;` statements in the function body.
fn zero_runs(clean: &[char], opening: usize, end: usize) -> Vec<Vec<Entry>> {
    let store = re(r"(?<=[;{}])(\s*)([*(\w][^;{}=!<>?]*?(?:->[^;{}=!<>?]*?)*)(?<![-+*/%&|^])\s*=\s*0[uUlL]*\s*;");
    let declaration = re(r"^(?:(?:const|static|volatile|unsigned|signed|struct)\s+)*[A-Za-z_]\w*(?:\s*\*)*\s+\**[A-Za-z_]");
    let mut out = vec![];
    let mut run: Vec<Entry> = vec![];
    for at in opening..end.min(clean.len()) {
        if !matches!(clean[at], ';' | '{' | '}') {
            continue;
        }
        let Some(hit) = store.match_at(clean, at + 1) else { continue };
        let lhs = super::csource::strip(group(clean, &hit, 2));
        let starts = ["else", "return", "case", "do "]
            .iter()
            .any(|p| lhs.starts_with(&p.chars().collect::<Vec<_>>()[..]));
        let opens = lhs.iter().filter(|&&c| c == '(').count();
        let closes = lhs.iter().filter(|&&c| c == ')').count();
        if declaration.match_at(lhs, 0).is_some() || starts || opens != closes {
            continue;
        }
        let entry = (span(&hit, 2).0, hit[1].unwrap());
        if !run.is_empty() && run.last().unwrap().1 == at + 1 {
            run.push(entry);
        } else {
            if run.len() > 1 {
                out.push(std::mem::take(&mut run));
            }
            run = vec![entry];
        }
    }
    if run.len() > 1 {
        out.push(run);
    }
    out
}

/// Build an edit that reverse-chains `picked` zero-store entries: `lhs_k = ... = lhs_0 = 0;`.
fn chain_edit(source: &[char], clean: &[char], picked: &[Entry]) -> Edit {
    let mut names: Vec<Text> = Vec::with_capacity(picked.len());
    for &(a, b) in picked {
        let seg = &clean[a..b];
        let cut = seg.iter().rposition(|&c| c == '=').unwrap_or(0);
        let t = super::csource::strip(&seg[..cut]);
        names.push(source[a..a + t.len()].to_vec());
    }
    let mut chain: Text = Vec::new();
    for (i, n) in names.iter().rev().enumerate() {
        if i > 0 {
            chain.extend(" = ".chars());
        }
        chain.extend_from_slice(n);
    }
    chain.extend(" = 0;".chars());
    (picked[0].0, picked.last().unwrap().1, chain)
}

/// Find `extern (u8|s8|char) sym[];` paired with `((idx * K) << S) + sym` (or `sym + ...`).
fn stride_array_edits(source: &[char], clean: &[char], opening: usize, end: usize) -> Vec<Vec<Edit>> {
    let extern_pat = re_m(&format!(
        r"^[ \t]*extern[ \t]+(?:u8|s8|char)[ \t]+({IDENT})[ \t]*\[[ \t]*\][ \t]*;"
    ));
    let mut out = Vec::new();
    for dm in finditer(&extern_pat, clean, 0, opening) {
        let (d0, d1) = span(&dm, 0);
        let sym: String = group(clean, &dm, 1).iter().collect();
        if clean[d0..d1] != source[d0..d1] {
            continue;
        }
        // Match `((idx * K) << S) + sym` or `sym + ((idx * K) << S)`.
        let left_shift = re(&format!(
            r"\(\s*\(\s*({IDENT})\s*\*\s*(0[xX][0-9a-fA-F]+|\d+)\s*\)\s*<<\s*(0[xX][0-9a-fA-F]+|\d+)\s*\)\s*\+\s*{sym}\b"
        ));
        let right_shift = re(&format!(
            r"\b{sym}\s*\+\s*\(\s*\(\s*({IDENT})\s*\*\s*(0[xX][0-9a-fA-F]+|\d+)\s*\)\s*<<\s*(0[xX][0-9a-fA-F]+|\d+)\s*\)"
        ));
        let mut expr_edits: Vec<(usize, usize, u32, String)> = Vec::new();
        for pat in [&left_shift, &right_shift] {
            for em in finditer(pat, clean, opening + 1, end) {
                let (e0, e1) = span(&em, 0);
                if clean[e0..e1] != source[e0..e1] {
                    continue;
                }
                let idx: String = group(clean, &em, 1).iter().collect();
                let Some(k) = parse_u32(group(clean, &em, 2)) else { continue };
                let Some(s) = parse_u32(group(clean, &em, 3)) else { continue };
                if s >= 16 {
                    continue;
                }
                let stride = k.saturating_mul(1u32 << s);
                if (2..=4096).contains(&stride) {
                    expr_edits.push((e0, e1, stride, idx));
                }
            }
        }
        if expr_edits.is_empty() {
            continue;
        }
        let stride = expr_edits[0].2;
        if !expr_edits.iter().all(|e| e.2 == stride) {
            continue;
        }
        let ty_name = format!("__repair_stride_{sym}");
        let decl = format!("typedef struct {{ u8 pad[{stride}]; }} {ty_name};\nextern {ty_name} {sym}[];");
        let mut edits: Vec<Edit> = Vec::with_capacity(expr_edits.len() + 1);
        edits.push((d0, d1, cs(&decl)));
        for (e0, e1, _, idx) in expr_edits {
            edits.push((e0, e1, cs(&format!("&{sym}[{idx}]"))));
        }
        out.push(edits);
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let runs = zero_runs(&part.clean, part.opening, part.end);
    let strides = stride_array_edits(source, &part.clean, part.opening, part.end);

    let mut prefix_chains: Vec<Edit> = Vec::new();
    for run in &runs {
        for &len in &[3usize, 2, 4] {
            if run.len() >= len {
                prefix_chains.push(chain_edit(source, &part.clean, &run[..len]));
            }
        }
    }

    let mut out: Vec<(String, Text)> = Vec::new();
    // Combined children first: stride-struct retype + prefix zero-store chain.
    for se in &strides {
        for ce in &prefix_chains {
            let mut combined = se.clone();
            combined.push(ce.clone());
            out.push((FAMILY.to_string(), edit(source, &combined)));
            if out.len() >= LIMIT {
                return out;
            }
        }
    }
    // Standalone prefix zero-store chains.
    for ce in &prefix_chains {
        out.push((FAMILY.to_string(), edit(source, std::slice::from_ref(ce))));
        if out.len() >= LIMIT {
            return out;
        }
    }
    // Standalone stride-struct retype.
    for se in &strides {
        out.push((FAMILY.to_string(), edit(source, se)));
        if out.len() >= LIMIT {
            return out;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "chained_zero_prefix_stride_index.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emits_combined_prefix_zero_chain_and_stride_struct_index() {
        let src = r#"void osViSetMode(void *);
extern u8 gViModeTable[];
extern s32 gRspTaskPending;
extern s32 gRspTaskPtrs;
extern s8 gRspTaskSentFlag;
extern s32 gRspLogRingValid;

void func_8022C838(u8 *arg0, s32 arg1, s32 arg2, u8 arg3, u8 arg4) {
    *(s32 *)((s8 *)&gRspTaskPtrs + 4) = 0;
    *(s32 *)((s8 *)&gRspTaskPtrs + 0) = 0;
    gRspTaskPending = 0;
    gRspTaskSentFlag = 0;
    gRspLogRingValid = 1;
    osViSetMode(((arg3 * 5) << 4) + gViModeTable);
}
"#;
        let out = variants(&cs(src), &cs("func_8022C838"));
        assert!(!out.is_empty());
        let first: String = out[0].1.iter().collect();
        assert!(first.contains("typedef struct { u8 pad[80]; } __repair_stride_gViModeTable;"));
        assert!(first.contains("extern __repair_stride_gViModeTable gViModeTable[];"));
        assert!(first.contains("osViSetMode(&gViModeTable[arg3]);"));
        assert!(first.contains(
            "gRspTaskPending = *(s32 *)((s8 *)&gRspTaskPtrs + 0) = *(s32 *)((s8 *)&gRspTaskPtrs + 4) = 0;"
        ));
        assert!(first.contains("gRspTaskSentFlag = 0;"));
    }
}
