//! Recover a counted delay whose backedge tests a predicate computed before the increment.
//! The two counter phases have different exit values, so both locals must be private to the region.
use super::call_lifetime_repairs::block_path;
use super::csource::blank;
use super::integer_repair_support::{edit, integer, locals_for, view, IDENT};
use super::jutil::named;
use super::pattern_repairs::{re, re_m, span};
use super::target_guarded_record_byte_offset::plain_alias;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "counted_delay_goto";
const LIMIT: &str = r"(?:0[xX][0-9a-fA-F]+|[1-9][0-9]*)";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header", "flags"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char], header: &[char], flags: &[Text]) -> Vec<(Text, Text)> {
    if flags.iter().any(|f| super::wave25a_util::bad_flag(f)) {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let context = blank(&[header, &['\n'], source].concat());
    if !plain_alias(&context, "s32", r"(?:signed\s+)?int")
        || re_m(r"^[ \t]*#\s*(?:include(?:_next)?|import)\b|\\[ \t]*\n|\b(?:asm|__asm__|__COUNTER__|__LINE__)\b")
            .search(&context, 0).is_some()
    {
        return vec![];
    }
    let shape = re_m(&format!(concat!(
        r"^(?P<indent>[ \t]+)(?P<count>{id})\s*=\s*1\s*;\s*",
        r"(?P<label>{id}):\s*(?P<test>{id})\s*=\s*(?P=count)\s*<\s*(?P<limit>{num})\s*;\s*",
        r"(?P=count)\s*\+=\s*1\s*;\s*if\s*\(\s*(?P=test)\s*!=\s*0\s*\)\s*\{{\s*",
        r"goto\s+(?P=label)\s*;\s*\}}",
    ), id = IDENT, num = LIMIT));
    let body = part.body();
    let locals = locals_for(&part);
    let directives = re_m(r"^[ \t]*#[^\n]*").find_all(&context);
    let mut result = vec![];
    for hit in shape.find_all(body) {
        let g = |key| named(&shape, body, &hit, key).unwrap();
        let (count, test, label, indent, limit) = (g("count"), g("test"), g("label"), g("indent"), g("limit"));
        if count == test || label == count || label == test
            || !integer(limit).is_some_and(|n| (2..i128::from(i32::MAX)).contains(&n))
        {
            continue;
        }
        let (start, end) = span(&hit, 0);
        let start = start + part.opening + 1;
        let end = end + part.opening + 1;
        let before = &part.clean[part.opening + 1..start];
        if before.iter().rfind(|c| !c.is_whitespace()).is_some_and(|c| !";{}".contains(*c)) {
            continue;
        }
        let word = |token: &[char]| re(&format!(r"\b{}\b", token.iter().collect::<String>()));
        let private = |token: &[char], occurrences: usize| {
            let token_re = word(token);
            token_re.find_all(body).len() == occurrences
                && locals.iter().any(|d| d.name(&part) == token && d.type_(&part) == cs("s32")
                    && d.end <= start && block_path(&part, d.start) == vec![part.opening])
                && directives.iter().all(|m| token_re.search(&context[m[0].unwrap()..m[1].unwrap()], 0).is_none())
        };
        if !private(count, 4) || !private(test, 3) || word(label).find_all(body).len() != 2
            || directives.iter().any(|m| {
                let line = &context[m[0].unwrap()..m[1].unwrap()];
                word(label).search(line, 0).is_some() || re(r"##|\bgoto\b|\bs32\b(?=\s+(?:volatile|static))").search(line, 0).is_some()
                    || re(r"^\s*#\s*(?:define|undef)\s+s32\b").search(line, 0).is_some()
            })
        {
            continue;
        }
        let s = |t: &[char]| t.iter().collect::<String>();
        let (count, test, indent, limit) = (s(count), s(test), s(indent), s(limit));
        let replacement = format!(
            "{indent}{count} = 0;\n{indent}do {{\n{indent}    {count} += 1;\n{indent}    {test} = {count} < {limit};\n{indent}}} while ({test} != 0);"
        );
        result.push((cs(FAMILY), edit(source, &[(start, end, cs(&replacement))])));
    }
    result
}

pub fn dispatch(function: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if function != "counted_delay_goto.variants" {
        return None;
    }
    let flags = args.get(3).filter(|s| s.starts_with('[')).map(|s| items(s)).unwrap_or_default();
    let flags: Vec<_> = flags.iter().map(|s| text(s)).collect();
    let out = variants(&text(args[0]), &text(args[1]), &text(args[2]), &flags);
    Some(list(&out, |(family, source)| tuple(&[s(family), s(source)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "typedef signed int s32;";
    const SOURCE: &str = "void wait(void) {
    s32 i;
    s32 again;
    i = 1;
count:
    again = i < 10;
    i += 1;
    if (again != 0) {
        goto count;
    }
    service();
}
";

    fn proposals(source: &str) -> Vec<(Text, Text)> {
        variants(&cs(source), &cs("wait"), &cs(HEADER), &[])
    }

    #[test]
    fn preserves_the_delay_count_and_keeps_the_explicit_predicate() {
        let found = proposals(SOURCE);
        assert_eq!(found.len(), 1);
        let c: String = found[0].1.iter().collect();
        assert!(c.contains("i = 0;\n    do {\n        i += 1;\n        again = i < 10;\n    } while (again != 0);"));
        for limit in [2, 10, 99] {
            let mut prior = 1;
            let mut current = 0;
            loop {
                let prior_test = prior < limit;
                prior += 1;
                current += 1;
                assert_eq!(prior_test, current < limit);
                if !prior_test { break; }
            }
            assert_eq!(prior, limit + 1);
            assert_eq!(current, limit);
        }
    }

    #[test]
    fn declines_observed_state_external_entries_and_signed_overflow() {
        for source in [
            SOURCE.replace("service();", "service(i);"),
            SOURCE.replace("service();", "service(again);"),
            SOURCE.replace("i = 1;", "if (resume) goto count;\n    i = 1;"),
            SOURCE.replace("i < 10", "i < 2147483647"),
            SOURCE.replace("i < 10", "i < 1"),
        ] {
            assert!(proposals(&source).is_empty(), "{source}");
        }
    }
}
