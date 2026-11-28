//! masked_stride_fold.py: fold a bounded masked-index stride whose first product was staged.
//! Texts are `&[char]` (Python code points), every index a code-point offset.
//! Returns `None` (`"ni"`) when wire args are missing/null (`source`, `name`, `header`, or a visited `flags` entry is `None`).
use super::arm_block_support::brace_pairs;
use super::csource::blank;
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{find_text, finditer, group, re, re_m, slice, Edit};
use super::wave10_p_util::{gn, gspan};
use super::{cs, escape, rx};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "masked_stride_fold";
const LIMIT: usize = 8;
const BLOCKED_FLAGS: [&str; 6] = ["-D", "-include", "-imacros", "-Wp,", "-Xpreprocessor", "@"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn checked_variants(
    source: Option<&[char]>,
    name: Option<&[char]>,
    header: Option<&[char]>,
    flags: &[Option<Text>],
) -> Option<Vec<(Text, Text)>> {
    for item in flags {
        let flag = item.as_ref()?;
        if BLOCKED_FLAGS.iter().any(|p| flag.starts_with(&cs(p))) {
            return Some(vec![]);
        }
    }
    let source = source?;
    let header = header?;
    let mut context = source.to_vec();
    context.push('\n');
    context.extend_from_slice(header);
    if re_m(r"^\s*#\s*(?:include(?:_next)?|import)\b|\b(?:volatile|_Atomic)\b")
        .search(&context, 0)
        .is_some()
    {
        return Some(vec![]);
    }
    let name = name?;
    let Some(part) = view(source, name) else {
        return Some(vec![]);
    };
    let clean = &part.clean;
    let body = slice(clean, part.opening + 1, part.end);
    if re_m(r"^\s*#\s*(?:if|ifdef|ifndef|elif|else|endif)\b")
        .search(body, 0)
        .is_some()
        || re(r"\b(?:asm|__asm__|setjmp|longjmp|__builtin_\w*)\b")
            .search(body, 0)
            .is_some()
    {
        return Some(vec![]);
    }
    let mut directives = Text::new();
    for (idx, m) in re_m(r"^\s*#.*(?:\\\n.*)*")
        .find_all(&context)
        .iter()
        .enumerate()
    {
        if idx > 0 {
            directives.push('\n');
        }
        directives.extend_from_slice(&context[m[0].unwrap()..m[1].unwrap()]);
    }
    let def_re = re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b"));
    let macros: BTreeSet<Text> = def_re
        .find_all(&directives)
        .into_iter()
        .map(|m| group(&directives, &m, 1).to_vec())
        .collect();
    if (!macros.is_empty()
        && re(IDENT)
            .find_all(body)
            .into_iter()
            .any(|m| macros.contains(&body[m[0].unwrap()..m[1].unwrap()])))
        || macros.contains(&cs("s32"))
        || macros.contains(name)
    {
        return Some(vec![]);
    }
    if re(&format!(
        r"\b(?!(?:return|else|case|goto)\b){IDENT}(?:\s+|\s*\*+\s*){IDENT}\s*\([^;{{}}]*\)\s*\{{"
    ))
    .search(body, 0)
    .is_some()
    {
        return Some(vec![]);
    }
    if scalar(&cs("s32"), &blank(&context), Some(&cs("mips")), &[]) != Some((32, true)) {
        return Some(vec![]);
    }
    let Some(Some(pairs)) = brace_pairs(clean, part.opening as isize, part.end as isize) else {
        return Some(vec![]);
    };
    let esc_name = escape(name);
    let signatures =
        rx(&[&cs(r"\b"), &esc_name, &cs(r"\s*\(")], 0).find_all(&clean[..part.opening]);
    if signatures.is_empty() {
        return Some(vec![]);
    }
    let signature = signatures.last().unwrap()[0].unwrap();
    let param_re = re(&format!(r"\b(?:s32|int)\s+({IDENT})(?=\s*[,)]\s*)"));
    let params: BTreeSet<Text> = param_re
        .find_all(&clean[signature..part.opening])
        .into_iter()
        .map(|m| group(&clean[signature..part.opening], &m, 1).to_vec())
        .collect();
    let assignment = re_m(&format!(
        r"^[ \t]*(?P<temp>{IDENT})\s*=\s*\(\s*(?P<arg>{IDENT})\s*&\s*0[xX][fF]{{4}}\s*\)\s*\*\s*2\s*;"
    ));
    let mut sites: Vec<Vec<Edit>> = vec![];
    for hit in finditer(&assignment, clean, part.opening + 1, part.end) {
        let temp = gn(clean, &hit, &assignment, "temp");
        let arg = gn(clean, &hit, &assignment, "arg");
        if !params.contains(&arg) || arg == temp {
            continue;
        }
        let esc_arg = escape(&arg);
        let esc_temp = escape(&temp);
        let esc_arg_s = st(&esc_arg);
        let esc_temp_s = st(&esc_temp);
        if re(&format!(
            r"(?<![\w.>]){esc_arg_s}\s*\)*\s*(?:\+\+|--|(?:<<|>>|[+\-*/%&|^])?=(?!=))|(?:\+\+|--)\s*\(*\s*\b{esc_arg_s}\b|(?<!&)\&(?!&)\s*\(*\s*{esc_arg_s}\b"
        ))
        .search(body, 0)
        .is_some()
        {
            continue;
        }
        if re(&format!(r"(?<!&)\&(?!&)\s*\(*\s*{esc_temp_s}\b"))
            .search(body, 0)
            .is_some()
        {
            continue;
        }
        let decl_re = re_m(&format!(r"^[ \t]*s32\s+(?P<name>{esc_temp_s})\s*;[ \t]*$"));
        let declarations = decl_re.find_all(body);
        if declarations.len() != 1 {
            continue;
        }
        let decl_at = part.opening + 1 + gspan(&declarations[0], &decl_re, "name").unwrap().0;
        let region = &clean[signature..part.end];
        let shadow_re = re(&format!(
            r"\b(?:(?:const|volatile|static|struct|unsigned|signed|long|short)\s+)*{IDENT}\s*(?:\*\s*|\s+)(?P<name>{esc_temp_s}|{esc_arg_s})\s*(?:[;=,\[)]|$)"
        ));
        let shadows = shadow_re.find_all(region);
        if shadows.len() != 2
            || !shadows
                .iter()
                .any(|m| signature + gspan(m, &shadow_re, "name").unwrap().0 == decl_at)
        {
            continue;
        }
        let multi_re = re(&format!(
            r"\b{IDENT}\s+[^;{{}}()]*,\s*\**\s*(?:{esc_temp_s}|{esc_arg_s})\s*(?:[;=,\[])"
        ));
        if multi_re.search(region, 0).is_some() {
            continue;
        }
        let masked = format!(r"\(\s*{esc_arg_s}\s*&\s*0[xX][fF]{{4}}\s*\)");
        let expanded = re(&format!(
            r"\(\s*\(\s*\(\s*\(\s*{esc_temp_s}\s*\+\s*{masked}\s*\)\s*\*\s*8\s*\)\s*\+\s*{masked}\s*\)\s*\*\s*4\s*\)"
        ));
        let hit_end = hit[1].unwrap();
        let uses = finditer(&expanded, clean, hit_end, part.end);
        if uses.len() != 1 {
            continue;
        }
        let use_m = &uses[0];
        let (use_s, use_e) = (use_m[0].unwrap(), use_m[1].unwrap());
        let occ_re = re(&format!(r"(?<![\w.>]){esc_temp_s}\b"));
        let occ_set: BTreeSet<usize> = occ_re
            .find_all(body)
            .into_iter()
            .map(|m| part.opening + 1 + m[0].unwrap())
            .collect();
        let temp_start = gspan(&hit, &assignment, "temp").unwrap().0;
        let temp_in_use = use_s + find_text(&clean[use_s..use_e], &temp, 0)?;
        let expected = BTreeSet::from([decl_at, temp_start, temp_in_use]);
        if occ_set != expected {
            continue;
        }
        let Some((a, b)) = pairs
            .iter()
            .copied()
            .filter(|&(a, b)| a < decl_at && decl_at < b)
            .max()
        else {
            continue;
        };
        let hit_start = hit[0].unwrap();
        if !(a < hit_start && hit_start < use_e && use_e < b) {
            continue;
        }
        let decl_start = part.opening + 1 + declarations[0][0].unwrap();
        let decl_end = part.opening + 1 + declarations[0][1].unwrap();
        sites.push(vec![
            (decl_start, decl_end, vec![]),
            (temp_start, hit_end, cs("(void) 0;")),
            (
                use_s,
                use_e,
                cs(&format!("(({} & 0xFFFF) * 100)", st(&arg))),
            ),
        ]);
        if sites.len() >= LIMIT {
            break;
        }
    }
    let mut result: Vec<(Text, Text)> = sites
        .iter()
        .map(|site| (cs(FAMILY), edit(source, site)))
        .collect();
    if sites.len() > 1 {
        let combined: Vec<Edit> = sites.into_iter().flatten().collect();
        result.push((cs(FAMILY), edit(source, &combined)));
    }
    Some(result)
}

/// `variants(source, name, header='', flags=())`.
pub fn variants(
    source: &[char],
    name: &[char],
    header: &[char],
    flags: &[Text],
) -> Vec<(Text, Text)> {
    let wrapped: Vec<Option<Text>> = flags.iter().cloned().map(Some).collect();
    checked_variants(Some(source), Some(name), Some(header), &wrapped).unwrap_or_default()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "masked_stride_fold.variants" => {
            if a.len() < 2 {
                return Some("ni".into());
            }
            let source = (a[0] != "none").then(|| text(a[0]));
            let fn_name = (a[1] != "none").then(|| text(a[1]));
            let header = if a.len() <= 2 {
                Some(vec![])
            } else if a[2] == "none" {
                None
            } else {
                Some(text(a[2]))
            };
            let flags: Vec<Option<Text>> = if a.len() <= 3 || a[3] == "none" {
                vec![]
            } else {
                items(a[3])
                    .into_iter()
                    .map(|x| (x != "none").then(|| text(x)))
                    .collect()
            };
            Some(
                match checked_variants(
                    source.as_deref(),
                    fn_name.as_deref(),
                    header.as_deref(),
                    &flags,
                ) {
                    None => "ni".into(),
                    Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
                },
            )
        }
        _ => None,
    }
}
