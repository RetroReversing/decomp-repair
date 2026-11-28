"""Generators for integer_repair_support (tests/module_diff.py): functions with scalar locals (plain, comma, address-taken,
shadowed, in structs), calls, references, edit lists, literals. The View/Match returning functions go through WRAPPERS."""
import random

from . import common


def function(rng):
    parts = []
    for _ in range(rng.randint(1, 5)):
        r = rng.random()
        ty = rng.choice(["int", "u8", "s16", "unsigned char", "unsigned  short", "signed int", "s32", "char", "u16"])
        nm = rng.choice(["i", "k", "n", "tmp", "val"])
        if r < .3:
            parts.append(f"{ty} {nm};")
        elif r < .4:
            parts.append(f"{ty} {nm}, {rng.choice(['m', 'j'])}, {rng.choice(['q', 'z'])};")
        elif r < .47:
            parts.append(f"struct S {{ {ty} {nm}; int w; }} s;")
        elif r < .53:
            parts.append(f"{nm} = {rng.choice(['0', 'g(&' + nm + ')', '(int) &' + nm, 'a & ' + nm, 'a && ' + nm, 'p->' + nm, 'return &' + nm + ';'])};")
        elif r < .6:
            parts.append(f"for ({ty} {nm} = 0; {nm} < 3; {nm}++) {{ {nm} = 2; }}")
        elif r < .75:
            parts.append(f"{nm} = {rng.choice([nm, 'x'])} + {nm};")
        elif r < .8:
            parts.append(f"{rng.choice(['goto', 'p.', 'p->', 'goto  '])} {nm};")
        elif r < .85:
            parts.append(f"{nm}: {nm} = 1;")
        elif r < .93:
            parts.append(f"{rng.choice(['foo', 'bar', 'f_a'])}({rng.choice([nm, '1, (2)', '', 'g(1), 2'])}); x.{rng.choice(['foo', 'bar'])}(1);")
        else:
            parts.append(common.c_text(rng, 5))
    body = "\n    ".join(parts)
    prefix = rng.choice(["", "", "", "#define N 3\n", "/* int i; */\n", "#define i 5\n"])
    if rng.random() < .1:
        body = "#if 1\n" + body
    return f"{prefix}void f(int a) {{\n    {body}\n}}\n"


def view_args(rng):
    return [function(rng), rng.choice(["f"] * 15 + ["g"])]


def plain_args(rng):
    h = rng.choice(["", "", "#define X 1\n", "#define k 5\n", "#define i (1)\n", "#define Z ((void *) 0)\n", "#define i 0x10u\n", "#define VAL foo(1)\n", "#define a\n", "#include <x.h>\n", "#define tmp   \n"])
    return [function(rng), rng.choice(["f"] * 15 + ["g"]), h]


def split_decls(rng):
    f = function(rng)
    if rng.random() < .5:
        f = f.replace("{", "{\n    int a1, b1, c1;\n    u8 m, n;\n    unsigned char q, r;", 1)
    return [f, "f", rng.choice(["", "", "#define b1 3\n", "#define m 1"])]


def address_taken(rng):
    nm = rng.choice(["x", "val"])
    t = rng.choice(["a = &x;", "a & x", "a && x", "g((int *)&x);", "g((s32)&x)", "return &x;", "(x) & y", "b[2] & x", "f(a) &x", "((u8)&x)", "(&x)", "a + (b) & x", "(const int *) &x", "(unsigned  int)&x", "a = (x)&x;"]).replace("x", nm)
    return [t + common.c_text(rng, 2), nm]


def member(rng):
    t = common.c_text(rng, 8) + rng.choice([" .", " ->", "goto ", "xgoto ", "a.  ", "-> ", "goto\t", "_goto ", "3goto "]) + " name"
    return [t, rng.randint(0, len(t))]


def edit_args(rng):
    src = common.c_text(rng, 10) or "abc"
    n = len(src)
    edits = []
    pos = 0
    for _ in range(rng.randint(0, 5)):
        if rng.random() < .85:
            a = rng.randint(pos, n)
            b = rng.randint(a, n)
            pos = b
        else:
            a = rng.randint(0, n + 2)
            b = rng.randint(0, n + 5)
        edits.append([a, b, rng.choice(["", "X", "zz", "(void)"])])
    rng.shuffle(edits)
    return [src, edits]


def integer(rng):
    return [rng.choice(["10", "0x1F", "0Xff", "12u", "0xFFul", "5UL", "7LL", "0", "00012", "0x10u\n", "12\n", "5U\nU", " 4", "4 ", "-3", "+0x4", "0x", "u", "", "1_0", "1__0", "_1", "0x_1", "0x1_", "1e3", "0b1", "٣", "0x٣f", "-0x1", "12345678901234567890123", "0xffffffffffffffff", "x", "08", "1.5", "0xg", "0x 1", "L", "0x1uL"])]


def split_args(rng):
    parts = [rng.choice(["a", "f(b, c)", "x[1, 2]", "{1, 2}", " ", "g((1,2),3)", "", "p->q", "(a", "b)"]) for _ in range(rng.randint(0, 5))]
    return [rng.choice([", ", ",", " , "]).join(parts) + rng.choice(["", ",", " "])]


def calls(rng):
    f = function(rng)
    return [f, rng.choice(["f"] * 15 + ["g"]), rng.choice(["foo", "bar", "f_a", "x", "g"])]


def _import(name):
    import importlib
    return importlib.import_module("decomprepair.integer_repair_support")


def w_view(source, name):
    p = _import(0).view(source, name)
    return None if p is None else (p.opening, p.end, p.body)


def w_plain(source, name, header):
    p = _import(0).plain_repair_view(source, name, header)
    return None if p is None else (p.opening, p.end, p.body)


def w_locals(source, name):
    m = _import(0)
    p = m.view(source, name)
    return None if p is None else [(d.start(), d.end(), d["name"], d["type"]) for d in m.locals_for(p)]


def w_refs(source, name):
    m = _import(0)
    p = m.view(source, name)
    return None if p is None else [[(h.start(), h.end()) for h in m.refs(p, d)] for d in m.locals_for(p)]


def w_calls(source, name, callee):
    m = _import(0)
    p = m.view(source, name)
    return None if p is None else list(m.calls(p, callee))


def w_split(text):
    return list(_import(0).split_args(text))


def w_edit(source, edits):
    return _import(0).edit(source, [tuple(e) for e in edits])


WRAPPERS = {
    "integer_repair_support.view": w_view,
    "integer_repair_support.plain_repair_view": w_plain,
    "integer_repair_support.locals_for": w_locals,
    "integer_repair_support.refs": w_refs,
    "integer_repair_support.calls": w_calls,
    "integer_repair_support.split_args": w_split,
    "integer_repair_support.edit": w_edit,
}

FUNCTIONS = {
    "integer_repair_support.view": view_args,
    "integer_repair_support.plain_repair_view": plain_args,
    "integer_repair_support.locals_for": view_args,
    "integer_repair_support.refs": view_args,
    "integer_repair_support.calls": calls,
    "integer_repair_support.split_plain_declarations": split_decls,
    "integer_repair_support._address_taken": address_taken,
    "integer_repair_support._member_or_goto_before": member,
    "integer_repair_support.edit": edit_args,
    "integer_repair_support.integer": integer,
    "integer_repair_support.split_args": split_args,
}
