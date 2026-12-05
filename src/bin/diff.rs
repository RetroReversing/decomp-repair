//! Differential runner: reads one case per line from stdin, prints one answer per line.
//! Line: `name<TAB>arg<TAB>arg...`; a text/string arg is its code points in hex joined by `.` (`-` is empty), an int is
//! decimal, a bool is 0/1. Answer: `ni` (use the Python twin), `none`, `i:N`, `s:<hex>`, `[a,b]`, `(a,b)`.
//! tests/golden.rs replays the kernels' recorded answers (tests/golden/kernels) through it.
use decomprepair_core::scan::*;
use std::io::{BufRead, Write};

fn text(a: &str) -> Vec<char> {
    if a == "-" { return vec![]; }
    a.split('.').map(|h| char::from_u32(u32::from_str_radix(h, 16).unwrap()).unwrap()).collect()
}
fn int(a: &str) -> isize { a.parse().unwrap() }
fn s(v: &[char]) -> String {
    if v.is_empty() { return "s:-".into(); }
    format!("s:{}", v.iter().map(|c| format!("{:x}", *c as u32)).collect::<Vec<_>>().join("."))
}
fn oo(r: Option<Option<usize>>) -> String {
    match r { None => "ni".into(), Some(None) => "none".into(), Some(Some(i)) => format!("i:{i}") }
}
fn oi<T: std::fmt::Display>(r: Option<T>) -> String { r.map_or("ni".into(), |v| format!("i:{v}")) }
fn list<T>(r: Option<Vec<T>>, f: impl Fn(&T) -> String) -> String {
    r.map_or("ni".into(), |v| format!("[{}]", v.iter().map(f).collect::<Vec<_>>().join(",")))
}
fn span(p: &(usize, usize)) -> String { format!("({},{})", p.0, p.1) }

fn main() {
    let out = std::io::stdout();
    let mut out = std::io::BufWriter::new(out.lock());
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        let f: Vec<&str> = line.split('\t').collect();
        let t = text(f[1]);
        let r = match f[0] {
            "close" => oo(close(&t, int(f[2]), &text(f[3]), &text(f[4]))),
            "c_close" => oi(c_close(&t, int(f[2]), &text(f[3]), &text(f[4]))),
            "c_enclosing_block" => oi(c_enclosing_block(&t, int(f[2]), int(f[3]))),
            "c_header_before" => c_header_before(&t, int(f[2])).map_or("ni".into(), |h| s(&h.chars().collect::<Vec<_>>())),
            "brace_depths" => list(brace_depths(&t, int(f[2]), int(f[3])), |d| d.to_string()),
            "top_split" => list(top_split(&t, int(f[2]), int(f[3]), &text(f[4])), |d| d.to_string()),
            "boundaries" => format!("[{}]", boundaries(&t).iter().map(|d| d.to_string()).collect::<Vec<_>>().join(",")),
            "brace_balance" => oi(brace_balance(&t, int(f[2]), int(f[3]))),
            "next_argument" => oi(next_argument(&t, int(f[2]))),
            "close_if" => oo(close_if(&t, int(f[2]), &text(f[3]), &text(f[4]))),
            "close_every" => oo(close_every(&t, int(f[2]), &text(f[3]), &text(f[4]), f[5] == "1")),
            "close_if_past" => oo(close_if_past(&t, int(f[2]), &text(f[3]), &text(f[4]))),
            "enclosing_end" => oo(enclosing_end(&t, int(f[2]), int(f[3]))),
            "open_if" => oo(open_if(&t, int(f[2]), &text(f[3]), &text(f[4]))),
            "open_every" => oo(open_every(&t, int(f[2]), &text(f[3]), &text(f[4]))),
            "enclosing_open" => oo(enclosing_open(&t, int(f[2]), int(f[3]))),
            "statement_end" => oo(statement_end(&t, int(f[2]), int(f[3]), &text(f[4]), &text(f[5]), f[6] == "1", f[7] == "1")),
            "last_statement_start" => oi(last_statement_start(&t, int(f[2]), int(f[3]))),
            "split_statements" => list(split_statements(&t, int(f[2]), int(f[3])), span),
            "segments" => list(segments(&t, int(f[2]), int(f[3])), |x| format!("({},{},{})", x.0, x.1, s(&[x.2]))),
            "argument_spans" => list(argument_spans(&t, int(f[2]), int(f[3])), span),
            "top_level_flags" => list(top_level_flags(&t, int(f[2])), |b| (*b as u8).to_string()),
            "top_statements" => list(top_statements(&t, int(f[2]), int(f[3])), span),
            "split_top" => list(split_top(&t, &text(f[2]), f[3] == "1"), |p| s(p)),
            "statements_mixed" => list(statements_mixed(&t, int(f[2]), int(f[3])), span),
            "paren_depth_table" => list(paren_depth_table(&t, int(f[2]), int(f[3])), span_i),
            "conjuncts" => list(conjuncts(&t, int(f[2]), int(f[3])), span),
            "statement_start_before" => oi(statement_start_before(&t, int(f[2]), int(f[3]))),
            "unmatched_close" => oo(unmatched_close(&t, int(f[2]), &text(f[3]), &text(f[4]))),
            "unwrap_parens" => s(&unwrap_parens(&t)),
            "close_pairs" => oo(close_pairs(&t, int(f[2]), &text(f[3]), &text(f[4]), f[5] == "1", f[6] == "1")),
            "brace_groups" => list(brace_groups(&t, int(f[2]), int(f[3])), span),
            "last_operand" => last_operand(&t, &text(f[2])).map_or("ni".into(), |v| s(&v)),
            "open_if_floor" => oo(open_if_floor(&t, int(f[2]), int(f[3]), &text(f[4]), &text(f[5]))),
            "simple_statement_end" => oo(simple_statement_end(&t, int(f[2]))),
            "statement_end_nonpositive" => oo(statement_end_nonpositive(&t, int(f[2]), int(f[3]))),
            "index_end" => oo(index_end(&t, int(f[2]))),
            "top_plus" => list(top_plus(&t, int(f[2]), int(f[3])), span),
            "split_args_paren" => list(split_args_paren(&t, int(f[2]), int(f[3])), span),
            "argument_spans_all" => list(argument_spans_all(&t, int(f[2]), int(f[3])), span),
            "sum_operands" => list(sum_operands(&t, int(f[2]), int(f[3])), span),
            "first_top" => oi(first_top(&t, int(f[2]), int(f[3]), &text(f[4]))),
            "top_level_equal" => top_level_equal(&t).map_or("none".into(), |v| format!("i:{v}")),
            "arm_end" => oi(arm_end(&t, int(f[2]))),
            "and_cuts" => format!("[{}]", and_cuts(&t).iter().map(|d| d.to_string()).collect::<Vec<_>>().join(",")),
            "depth_text" => depth_text(&t, int(f[2]), int(f[3])).map_or("ni".into(), |v| s(&v)),
            "left_boundary" => oi(left_boundary(&t, int(f[2]), int(f[3]))),
            "right_boundary" => oi(right_boundary(&t, int(f[2]), int(f[3]))),
            "blocks_two_deep" => list(blocks_two_deep(&t, int(f[2]), int(f[3])), span),
            "macro_arguments" => macro_arguments(&t, int(f[2])).map_or("ni".into(), |(e, v)| {
                format!("({},[{}])", e.map_or("none".into(), |e| e.to_string()), v.iter().map(span).collect::<Vec<_>>().join(","))
            }),
            "brace_pairs_strict" => match brace_pairs_strict(&t, int(f[2]), int(f[3])) {
                None => "ni".into(), Some(None) => "none".into(), Some(Some(v)) => list(Some(v), span_kv),
            },
            "block_pairs" => list(block_pairs(&t, int(f[2]), int(f[3])), span),
            "open_stack" => list(open_stack(&t, int(f[2]), int(f[3])), |d| d.to_string()),
            "top_plus_index" => format!("i:{}", top_plus_index(&t)),
            "line_starts_at_depth_one" => list(Some(line_starts_at_depth_one(&t)), |d| d.to_string()),
            "statements_brace_reset" => list(statements_brace_reset(&t, int(f[2]), int(f[3])), span),
            "split_spaced_operator" => oi(split_spaced_operator(&t, &text(f[2]))),
            "call_argument_count" => match call_argument_count(&t, int(f[2])) {
                None => "ni".into(), Some(None) => "none".into(), Some(Some((a, b))) => format!("({a},{b})"),
            },
            "statements_record_init" => list(statements_record_init(&t, int(f[2]), int(f[3])), span),
            "statements_scheduling" => list(statements_scheduling(&t, int(f[2]), int(f[3])), span),
            "statements_skip_join" => list(statements_skip_join(&t, int(f[2]), int(f[3])), span),
            "statements_counter_split" => list(statements_counter_split(&t, int(f[2]), int(f[3])), span),
            "statements_pair_share" => list(statements_pair_share(&t, int(f[2]), int(f[3])), span),
            "statements_arm_roles" => match statements_arm_roles(&t, int(f[2]), int(f[3])) {
                None => "ni".into(), Some(None) => "none".into(),
                Some(Some(v)) => format!("[{}]", v.iter().map(|x| x.as_ref().map_or("none".into(), span)).collect::<Vec<_>>().join(",")),
            },
            "top_statement_starts" => list(top_statement_starts(&t, int(f[2]), int(f[3])), |d| d.to_string()),
            "split_operator" => list(split_operator(&t, &text(f[2])), |p| s(p)),
            "parameter_texts" => list(parameter_texts(&t, int(f[2]), int(f[3])), |p| s(p)),
            "block_chains" => list(block_chains(&t, int(f[2]), int(f[3])), |(o, c, st)| {
                format!("({o},{c},({}))", st.iter().map(|d| d.to_string()).collect::<Vec<_>>().join(","))
            }),
            "open_stack_strict" => list(open_stack_strict(&t, int(f[2]), int(f[3])), |d| d.to_string()),
            "bracket_chains" => list(bracket_chains(&t, int(f[2]), int(f[3])), span),
            "operator_cuts" => format!("[{}]", operator_cuts(&t, &text(f[2])).iter().map(|(i, c)| format!("({i},{})", s(&[*c]))).collect::<Vec<_>>().join(",")),
            "statement_start_in_block" => oi(statement_start_in_block(&t, int(f[2]), int(f[3]))),
            "top_offsets" => list(top_offsets(&t, &text(f[2]), int(f[3]) as i64), |d| d.to_string()),
            "top_pieces" => list(top_pieces(&t, &text(f[2]), int(f[3]) as i64), |p| s(p)),
            "c_own_loop_statements" => list(c_own_loop_statements(&t, int(f[2]), int(f[3]), &text(f[4])), |d| d.to_string()),
            other => panic!("unknown kernel {other}"),
        };
        writeln!(out, "{r}").unwrap();
    }
}
fn span_kv(p: &(usize, usize)) -> String { format!("({},{})", p.0, p.1) }
fn span_i(p: &(usize, i64)) -> String { format!("({},{})", p.0, p.1) }
