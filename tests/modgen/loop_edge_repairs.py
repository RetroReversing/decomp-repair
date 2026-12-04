"""Generators for loop_edge_repairs (tests/module_diff.py): sources shaped like each repair's site, with random mutations."""
from .common import mutate

STEPS = [[18], [4], [1], [4, 8], [12, 18], [2], []]


def pick(rng, xs):
    return rng.choice(xs)


def sink(rng):
    v = pick(rng, ["i", "n", "k"])
    typ = pick(rng, ["int", "s32", "u8", "unsigned int"])
    kind = pick(rng, ["do", "for", "while"])
    upd = pick(rng, [f"{v} += 4;", f"{v}++;", f"{v} += 8;", f"{v} += 0x10;"])
    decl = f"{typ} {v};" if rng.random() < .7 else ""
    init = f"{v} = 0;" if decl else f"{typ} {v} = 0;"
    pre = pick(rng, ["", "int q = a;", "s32 q = a; int r = b;"])
    setup = pick(rng, ["", "p = &a;", "p = q;"])
    guard = pick(rng, ["if (a) {", "if (a != 0) {", "if (b > 3) {"])
    loop = {"do": "do { use(p); %s } while (a);", "for": "for (;a;) { use(p); %s }", "while": "while (a) { use(p); %s }"}[kind] % upd
    after = pick(rng, ["", "", f"use({v});", "x = 1;"])
    src = f"void f(int a, int b) {{ {decl} int *p; {init} {pre} {guard} {setup} {loop} }} {after} }}"
    src = mutate(rng, src, [("goto", "goto"), (f"{v}++", f"{v}+=2"), ("{ do", "{ x: do"), ("(int a", "(volatile int a"), ("  ", " ")])
    return [src, pick(rng, ["f"] * 9 + ["g"]), pick(rng, ["", "", "#define i 3\n", "volatile int n;\n"]), pick(rng, STEPS)]


def retry(rng):
    count, off, n = pick(rng, [("count", "off", "n"), ("c", "o", "n"), ("count", "count", "n")])
    step = pick(rng, [18, 18, 4, 12])
    src = (f"void f(int {count}, int bound) {{ int {n},{off}; {n}=0; retry: {off}=0; {count}=0; "
           f"do {{ probe({off}); {count}++; {off}+={step}; }} while ({count}<2); if({count}!=bound) goto retry; finish({n}); }}")
    src = mutate(rng, src, [("n=0;", "if(n) goto retry;"), ("probe(off)", "probe(&(off))"), (f"{count}++", f"{count}+=1;"),
                            ("goto retry", "goto done"), ("do {", "do{"), ("int n,off;", "volatile int n,off;")])
    return [src, pick(rng, ["f"] * 9 + ["h"]), pick(rng, ["", "", "#define off 4\n"]), pick(rng, STEPS)]


def backedge(rng):
    q = pick(rng, ["volatile ", "volatile ", ""])
    loop = pick(rng, ["for (;;) { if(n) break; n=%s; }", "while (n) { n=%s; }", "do { g(); n=%s; } while (n);"])
    read = f"*({q}u8 *)&((State*)p)->limit"
    src = (f"typedef struct {{ u8 limit; }} State; void f(void *p) {{ u8 n={read}; " + loop % read + " }")
    src = mutate(rng, src, [("{ u8 limit;", "{ volatile u8 limit;"), ("limit; }", "other; }"), ("State*", "Foo*"),
                            ("&((State*)p)->limit; }", "0x1000; }"), ("typedef struct", "typedef struct S"), ("unsigned char", "u8"),
                            ("u8 *", "unsigned char *")])
    return [src, pick(rng, ["f"] * 9 + ["h"]), pick(rng, ["", ""])]


def remask(rng):
    key, out = pick(rng, [("k", "o"), ("x", "y"), ("k", "k")])
    lo = pick(rng, [0, 16, 100, 0x10])
    hi = lo + pick(rng, [10, 255, 4])
    op = pick(rng, [">", ">="])
    hv = hi if op == ">=" else hi - 1
    b1, b2 = pick(rng, [("{", "}"), ("", ""), ("{", "")])
    els = pick(rng, ["else ", ""])
    src = (f"void f(void) {{ int {key}; int {out}; {key}=a(); if ({key} < {lo}) {b1} {out} = {lo}; {b1 and '}'} {els}if ({key} {op} {hi if op == '>=' else hv}) "
           f"{b2} {out} = {hi - 1}; {b2 and '}'} {key} = (unsigned short){out}; }}")
    src = mutate(rng, src, [("int k;", "volatile int k;"), ("(unsigned short)", "(u16)"), ("= 0;", "= 1;"), ("if (", "if(")])
    bounds = [[lo, hi + (1 if op == ">" else 0)] for _ in range(1)] if rng.random() < .8 else [[lo, hi + 3]]
    if rng.random() < .3:
        bounds.append([0, 9])
    return [src, pick(rng, ["f"] * 9 + ["h"]), pick(rng, ["", "", f"#define {key} 1\n"]), bounds]


def guard(rng):
    ptr = pick(rng, ["p", "q"])
    off = pick(rng, [(0, 1), (4, 5), (4, 8), (1, 2)])
    val = pick(rng, [0, 1, 0xff])
    cast = pick(rng, ["s8", "u8", "signed char", "unsigned char"])
    cond = pick(rng, ["!= NULL", "!= 0", "== 0"])
    other = pick(rng, ["", " *(u8 *)(q + 3) = 7;", " goto L;", " L: x = 1;"])
    els = pick(rng, ["", "", " else { y = 2; }"])
    val_text = pick(rng, [str(val), hex(val), f"{val}u"])
    src = (f"void f(u8 *p, u8 *q) {{ if ({ptr} {cond}) {{ *({cast} *)({ptr} + {off[0]}) = {val_text}; "
           f"*({cast} *)(({ptr}) + {off[1]}) = {val}; {other} }}{els} }}")
    src = mutate(rng, src, [("repair_guard_byte", "repair_guard_byte"), ("+ 1)", "+ 9)")])
    ev = [[val, [off[0], off[1]]], [val + 1, [off[0]]]] if rng.random() < .8 else [[val, [off[0]]]]
    header = pick(rng, ["", "", "int repair_guard_byte;"])
    return [src, pick(rng, ["f"] * 9 + ["h"]), header, ev]


FUNCTIONS = {
    "loop_edge_repairs.sink_entry_initializer": sink,
    "loop_edge_repairs.reset_retry_counter": retry,
    "loop_edge_repairs.ordinary_backedge_read": backedge,
    "loop_edge_repairs.shared_remask": remask,
    "loop_edge_repairs.null_guard_constant": guard,
}


def _py(fn, convert):
    from decomprepair import loop_edge_repairs as m
    return lambda source, name, header, arg: getattr(m, fn)(source, name, header, convert(arg))


WRAPPERS = {
    "loop_edge_repairs.sink_entry_initializer": _py("sink_entry_initializer", set),
    "loop_edge_repairs.reset_retry_counter": _py("reset_retry_counter", set),
    "loop_edge_repairs.shared_remask": _py("shared_remask", lambda b: {tuple(x) for x in b}),
    "loop_edge_repairs.null_guard_constant": _py("null_guard_constant", lambda e: [(v, set(o)) for v, o in e]),
}
