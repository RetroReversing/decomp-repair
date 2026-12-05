//! Shared dispatcher for all 75 `_scan` kernels, used by `ffi::decomprepair_scan_dispatch` and `bin/diff`.
use crate::modules::fmt::{s, text};
use crate::scan::*;

fn int(a: &str) -> isize { a.parse().unwrap() }
fn oo(r: Option<Option<usize>>) -> String {
    match r { None => "ni".into(), Some(None) => "none".into(), Some(Some(i)) => format!("i:{i}") }
}
fn oi<T: std::fmt::Display>(r: Option<T>) -> String { r.map_or("ni".into(), |v| format!("i:{v}")) }
fn list<T>(r: Option<Vec<T>>, f: impl Fn(&T) -> String) -> String {
    r.map_or("ni".into(), |v| format!("[{}]", v.iter().map(f).collect::<Vec<_>>().join(",")))
}
fn span(p: &(usize, usize)) -> String { format!("({},{})", p.0, p.1) }
fn span_kv(p: &(usize, usize)) -> String { format!("({},{})", p.0, p.1) }
fn span_i(p: &(usize, i64)) -> String { format!("({},{})", p.0, p.1) }

/// Dispatch a scan kernel by `name` with `fmt`-encoded arguments (`args[0]` is the text).
pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    if args.is_empty() {
        return None;
    }
    let t = text(args[0]);
    let r = match name {
        "close" => oo(close(&t, int(args[1]), &text(args[2]), &text(args[3]))),
        "c_close" => oi(c_close(&t, int(args[1]), &text(args[2]), &text(args[3]))),
        "c_enclosing_block" => oi(c_enclosing_block(&t, int(args[1]), int(args[2]))),
        "c_header_before" => c_header_before(&t, int(args[1])).map_or("ni".into(), |h| s(&h.chars().collect::<Vec<_>>())),
        "brace_depths" => list(brace_depths(&t, int(args[1]), int(args[2])), |d| d.to_string()),
        "top_split" => list(top_split(&t, int(args[1]), int(args[2]), &text(args[3])), |d| d.to_string()),
        "boundaries" => format!("[{}]", boundaries(&t).iter().map(|d| d.to_string()).collect::<Vec<_>>().join(",")),
        "brace_balance" => oi(brace_balance(&t, int(args[1]), int(args[2]))),
        "next_argument" => oi(next_argument(&t, int(args[1]))),
        "close_if" => oo(close_if(&t, int(args[1]), &text(args[2]), &text(args[3]))),
        "close_every" => oo(close_every(&t, int(args[1]), &text(args[2]), &text(args[3]), args[4] == "1")),
        "close_if_past" => oo(close_if_past(&t, int(args[1]), &text(args[2]), &text(args[3]))),
        "enclosing_end" => oo(enclosing_end(&t, int(args[1]), int(args[2]))),
        "open_if" => oo(open_if(&t, int(args[1]), &text(args[2]), &text(args[3]))),
        "open_every" => oo(open_every(&t, int(args[1]), &text(args[2]), &text(args[3]))),
        "enclosing_open" => oo(enclosing_open(&t, int(args[1]), int(args[2]))),
        "statement_end" => oo(statement_end(&t, int(args[1]), int(args[2]), &text(args[3]), &text(args[4]), args[5] == "1", args[6] == "1")),
        "last_statement_start" => oi(last_statement_start(&t, int(args[1]), int(args[2]))),
        "split_statements" => list(split_statements(&t, int(args[1]), int(args[2])), span),
        "segments" => list(segments(&t, int(args[1]), int(args[2])), |x| format!("({},{},{})", x.0, x.1, s(&[x.2]))),
        "argument_spans" => list(argument_spans(&t, int(args[1]), int(args[2])), span),
        "top_level_flags" => list(top_level_flags(&t, int(args[1])), |b| (*b as u8).to_string()),
        "top_statements" => list(top_statements(&t, int(args[1]), int(args[2])), span),
        "split_top" => list(split_top(&t, &text(args[1]), args[2] == "1"), |p| s(p)),
        "statements_mixed" => list(statements_mixed(&t, int(args[1]), int(args[2])), span),
        "paren_depth_table" => list(paren_depth_table(&t, int(args[1]), int(args[2])), span_i),
        "conjuncts" => list(conjuncts(&t, int(args[1]), int(args[2])), span),
        "statement_start_before" => oi(statement_start_before(&t, int(args[1]), int(args[2]))),
        "unmatched_close" => oo(unmatched_close(&t, int(args[1]), &text(args[2]), &text(args[3]))),
        "unwrap_parens" => s(&unwrap_parens(&t)),
        "close_pairs" => oo(close_pairs(&t, int(args[1]), &text(args[2]), &text(args[3]), args[4] == "1", args[5] == "1")),
        "brace_groups" => list(brace_groups(&t, int(args[1]), int(args[2])), span),
        "last_operand" => last_operand(&t, &text(args[1])).map_or("ni".into(), |v| s(&v)),
        "open_if_floor" => oo(open_if_floor(&t, int(args[1]), int(args[2]), &text(args[3]), &text(args[4]))),
        "simple_statement_end" => oo(simple_statement_end(&t, int(args[1]))),
        "statement_end_nonpositive" => oo(statement_end_nonpositive(&t, int(args[1]), int(args[2]))),
        "index_end" => oo(index_end(&t, int(args[1]))),
        "top_plus" => list(top_plus(&t, int(args[1]), int(args[2])), span),
        "split_args_paren" => list(split_args_paren(&t, int(args[1]), int(args[2])), span),
        "argument_spans_all" => list(argument_spans_all(&t, int(args[1]), int(args[2])), span),
        "sum_operands" => list(sum_operands(&t, int(args[1]), int(args[2])), span),
        "first_top" => oi(first_top(&t, int(args[1]), int(args[2]), &text(args[3]))),
        "top_level_equal" => top_level_equal(&t).map_or("none".into(), |v| format!("i:{v}")),
        "arm_end" => oi(arm_end(&t, int(args[1]))),
        "and_cuts" => format!("[{}]", and_cuts(&t).iter().map(|d| d.to_string()).collect::<Vec<_>>().join(",")),
        "depth_text" => depth_text(&t, int(args[1]), int(args[2])).map_or("ni".into(), |v| s(&v)),
        "left_boundary" => oi(left_boundary(&t, int(args[1]), int(args[2]))),
        "right_boundary" => oi(right_boundary(&t, int(args[1]), int(args[2]))),
        "blocks_two_deep" => list(blocks_two_deep(&t, int(args[1]), int(args[2])), span),
        "macro_arguments" => macro_arguments(&t, int(args[1])).map_or("ni".into(), |(e, v)| {
            format!("({},[{}])", e.map_or("none".into(), |e| e.to_string()), v.iter().map(span).collect::<Vec<_>>().join(","))
        }),
        "brace_pairs_strict" => match brace_pairs_strict(&t, int(args[1]), int(args[2])) {
            None => "ni".into(), Some(None) => "none".into(), Some(Some(v)) => list(Some(v), span_kv),
        },
        "block_pairs" => list(block_pairs(&t, int(args[1]), int(args[2])), span),
        "open_stack" => list(open_stack(&t, int(args[1]), int(args[2])), |d| d.to_string()),
        "top_plus_index" => format!("i:{}", top_plus_index(&t)),
        "line_starts_at_depth_one" => list(Some(line_starts_at_depth_one(&t)), |d| d.to_string()),
        "statements_brace_reset" => list(statements_brace_reset(&t, int(args[1]), int(args[2])), span),
        "split_spaced_operator" => oi(split_spaced_operator(&t, &text(args[1]))),
        "call_argument_count" => match call_argument_count(&t, int(args[1])) {
            None => "ni".into(), Some(None) => "none".into(), Some(Some((a, b))) => format!("({a},{b})"),
        },
        "statements_record_init" => list(statements_record_init(&t, int(args[1]), int(args[2])), span),
        "statements_scheduling" => list(statements_scheduling(&t, int(args[1]), int(args[2])), span),
        "statements_skip_join" => list(statements_skip_join(&t, int(args[1]), int(args[2])), span),
        "statements_counter_split" => list(statements_counter_split(&t, int(args[1]), int(args[2])), span),
        "statements_pair_share" => list(statements_pair_share(&t, int(args[1]), int(args[2])), span),
        "statements_arm_roles" => match statements_arm_roles(&t, int(args[1]), int(args[2])) {
            None => "ni".into(), Some(None) => "none".into(),
            Some(Some(v)) => format!("[{}]", v.iter().map(|x| x.as_ref().map_or("none".into(), span)).collect::<Vec<_>>().join(",")),
        },
        "top_statement_starts" => list(top_statement_starts(&t, int(args[1]), int(args[2])), |d| d.to_string()),
        "split_operator" => list(split_operator(&t, &text(args[1])), |p| s(p)),
        "parameter_texts" => list(parameter_texts(&t, int(args[1]), int(args[2])), |p| s(p)),
        "block_chains" => list(block_chains(&t, int(args[1]), int(args[2])), |(o, c, st)| {
            format!("({o},{c},({}))", st.iter().map(|d| d.to_string()).collect::<Vec<_>>().join(","))
        }),
        "open_stack_strict" => list(open_stack_strict(&t, int(args[1]), int(args[2])), |d| d.to_string()),
        "bracket_chains" => list(bracket_chains(&t, int(args[1]), int(args[2])), span),
        "operator_cuts" => format!("[{}]", operator_cuts(&t, &text(args[1])).iter().map(|(i, c)| format!("({i},{})", s(&[*c]))).collect::<Vec<_>>().join(",")),
        "statement_start_in_block" => oi(statement_start_in_block(&t, int(args[1]), int(args[2]))),
        "top_offsets" => list(top_offsets(&t, &text(args[1]), int(args[2]) as i64), |d| d.to_string()),
        "top_pieces" => list(top_pieces(&t, &text(args[1]), int(args[2]) as i64), |p| s(p)),
        "c_own_loop_statements" => list(c_own_loop_statements(&t, int(args[1]), int(args[2]), &text(args[3])), |d| d.to_string()),
        _ => return None,
    };
    Some(r)
}
