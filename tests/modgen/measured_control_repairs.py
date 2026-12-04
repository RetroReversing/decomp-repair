"""Generators for measured_control_repairs (tests/module_diff.py): post-call initialisers, field-first guards, loop tail bounds."""
from decomprepair import measured_control_repairs as control
from decomprepair.integer_repair_support import view

LITS = ["0", "1", "-1", "5", "0x10", "010", "7u", "-0x2", "00", "12L"]


def selector(rng):
    lit = rng.choice(LITS)
    typ = rng.choice(["int", "s32", "unsigned int", "u8", "short"])
    decl_in = rng.random() < .55
    init = f"{typ} m = {lit};" if decl_in else f"m = {lit};"
    head = "" if decl_in else f"{typ} m; "
    middle = rng.choice(["state->x = x;"] * 6 + ["expose(&m);", "x = x + 1;", "if (x) y = 2;", "", "{ k = 1; }", "m2 = 3;", "return;", "label: y = 1;"])
    callname = rng.choice(["helper"] * 6 + ["other", "Helper"])
    call = rng.choice([f"x = {callname}(x);"] * 5 + [f"{callname}(x);", f"if (x) x = {callname}(x);", f"x = {callname}(x+m);", f"{callname}(x) ;"])
    use = rng.choice(["return m + x;"] * 5 + ["return x;", "return m;", "if (m) x = 1; return x;", "return a.m;"])
    pre = rng.choice(["", "", "int k; ", "int m2; "])
    src = f"int f(int x) {{ {pre}{head}{init} {middle} {call} {use} }}"
    if rng.random() < .15:
        src = src.replace(init, f"{init} {init}", 1)
    val = {"0": 0, "1": 1, "-1": -1, "5": 5, "0x10": 16, "010": 10, "7u": 7, "-0x2": -2, "00": 0, "12L": 12}[lit]
    sites = [[rng.choice(["helper", "helper", "other", "x"]), val if rng.random() < .8 else rng.choice([0, 1, -1, 5])] for _ in range(rng.randint(0, 3))]
    if rng.random() < .6:
        sites.append(["helper", val])
    return [src, "f" if rng.random() < .96 else "g", rng.choice(["", "", "#define helper(x) 1\n"]), sites]


def field(rng):
    lead = rng.choice(["p != 0", "p!=0", "p != NULL", "0 != p"])
    first = rng.choice(["(p!=other)", "p != other", "other != p", "q != p", "p == other", "x"])
    off = rng.choice(["0x78", "0x44", "0x78u", "120", "0X78"])
    typed = rng.random() < .3
    fld = f"p->kind == {rng.choice(['1', '-1', '0x2'])}" if typed else f"*(short *)((char *)p + {off}) == {rng.choice(['1', '2', '-3'])}"
    rest = rng.choice(["cond(p)", "cond(p) && z", "a || b", "x ? y : z", "x = 1", "(a)", "a[1]"])
    terms = rng.choice([[first, f"({fld})", rest], [f"({fld})", first, rest], [first, fld], [fld, first], [first, rest, f"({fld})"]])
    cond = " && ".join(terms)
    entry = rng.choice([f"if ({lead}) do {{", f"if ({lead}) {{ do {{", f"while ({lead}) {{", "if (p!=0) ordinary(); do {", f"if ({lead}) do {{ p = q;"])
    close = rng.choice(["} while (p!=0); }", "} while (p != NULL); }", "} while (true); }", "} }", "} while (p!=0);"])
    elsepart = rng.choice(["", "", " else { z(); }"])
    body = f"{entry} if ({cond}) {{ use(p); }}{elsepart} p = next(p); {close}"
    if "ordinary" in entry:
        body = body.replace("do {", "do {", 1)
    src = f"void f(char *p,char *other) {{ {body} }}"
    offs = rng.choice([[0x78], [0x44], [], [0x78, 0x44], [120]])
    return [src, "f" if rng.random() < .96 else "g", rng.choice(["", ""]), offs]


def tail(rng):
    expr = rng.choice(["(int)(unsigned short)length-3", "length-3", "length - 3", "(int) length - 0x3", "length-3"] * 3 + ["length+3", "i-3", "limit-3", "length-3u", "length-03", "(s32)length-3"])
    inner = rng.choice(["update(i);"] * 8 + ["length++;", "if(i) continue;", "update(&length);", "update(&(length));", "lab: update(i);", "limit = 1;", "update(length);"])
    cond = rng.choice(["i<limit"] * 4 + ["i < limit", "i<n", "limit"])
    decl = rng.choice(["int i; int limit;"] * 6 + ["int i; int limit; int n;", "int i;", "int i; static int limit;"])
    pre = rng.choice(["i=0;", "i=0; length = 1;", ""])
    src = f"void f(int length) {{ {decl} {pre} if(length>3) {{ limit={expr}; do {{ {inner} i++; }} while ({cond}); }} }}"
    if rng.random() < .1:
        src = src.replace("void f(int length)", "void f(int n, int length)")
    imm = rng.choice([[-3]] * 6 + [[3], [-3, 3], [], [-1], [3, 4]])
    return [src, "f" if rng.random() < .96 else "g", "", imm]


def auto(rng):
    src, name, _, _ = tail(rng)
    return [src, name]


def _auto(source, name):
    part = view(source, name)
    return sorted(control.automatic_integers(part, name)) if part else []


FUNCTIONS = {"measured_control_repairs.selector_after_call": selector, "measured_control_repairs.field_first": field,
             "measured_control_repairs.loop_tail_bound": tail, "measured_control_repairs.automatic_integers": auto}
WRAPPERS = {"measured_control_repairs.automatic_integers": _auto}
