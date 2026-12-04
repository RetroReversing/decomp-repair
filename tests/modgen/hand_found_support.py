"""Generators for hand_found_support (tests/module_diff.py). Functions that take a Python `View` are called through WRAPPERS with
`(source, name, ...)`, returning None where the function has no view."""
from . import common
from decomprepair import hand_found_support as hf
from decomprepair.integer_repair_support import view

REGS = ["$v0", "$a0", "$zero", "$s0", "$sp", "$t9", "$f0"]
NUMS = ["0x80", "-0x4", "12", "12u", "0XFFul", " 7 ", "--5", "+3", "0x", "", "abc", "1_0", "0x1G", "-", "9" * 40, "0x" + "f" * 40, "0", "-0", "0x0", "007", "4L", "-8UL"]


VALID = ["0x80", "-0x4", "12", "12u", "0XFFul", " 7 ", "+3", "0", "-0", "0x0", "007", "4L", "-8UL", "0x7fffffff", "255"]


def number(rng):
    return [rng.choice(VALID) if rng.random() < .85 else rng.choice(NUMS)]


def operands(rng):
    parts = [rng.choice(["$a0", "$v0", "0x10($sp)", "%lo(sym)($a0)", "", " 8($t0) ", "(a, b)", "4", "x(y(z,w))", ")", "(("])
             for _ in range(rng.randint(0, 5))]
    return [rng.choice([",", ", ", " ,"]).join(parts)]


def instructions(rng):
    lines = []
    for _ in range(rng.randint(0, 7)):
        lines.append(rng.choice([
            "lw $v0, 0x10($a0)", "/* 1234 5678 */ addu $v0, $a0, $zero", "glabel func_80001000", ".word 0x1", "label:", "  nop  ", "", "jal foo /* c */",
            "/* a */ /* b */ move $s0, $a1", "endlabel x", "dlabel y", "jlabel z", "enddlabel w", "sw $v0, 4($sp) # note", "jr $ra", "x /* open", "addiu $sp, $sp, -0x18",
            "move $a0, $v0", "lw $a0, %lo(D_8000)($at)"]))
    sep = rng.choice(["\n", "\n", "\r\n", "\x0b", " ", "\r"])
    return [sep.join(lines) + rng.choice(["", "\n"])]


def copy_source(rng):
    op = rng.choice(["move", "mov.s", "addu", "or", "daddu", "lw", "subu"])
    n = 2 if op in ("move", "mov.s") else 3
    if rng.random() < .1:
        n = rng.choice([1, 2, 3, 4])
    args = [rng.choice(REGS) for _ in range(n)]
    if n == 3 and rng.random() < .8:
        args[rng.choice([1, 2])] = "$zero"
    return [op, args]


def memory(rng):
    return [rng.choice(["0x80($s0)", "-4($sp)", "($a0)", "%lo(sym)($a0)", "12", "0x10($zero)", "-0x8($s1)", " 8($v0) ", "8u($v0)", "-($a0)", "0x($a0)", "5000000000($a0)",
                        "99999999999999999999999999999999999999999($a0)", "08($a0)", "4($a0", "4 ($a0)", "$a0"])]


def field_size(rng):
    return [rng.choice(["s32 *", "u8 *", "void (**)(void)", "T **", "struct S *", "f32  *", "s16", "unsigned   char *", "double *", "x", "", "u32\n*", "char* ", "s16 * *",
                        "unsigned *", "signed char *", "float *", "u64 *", "const u8 *", "*", " * ", "short*"])]


def m2c_text(rng):
    parts = []
    for _ in range(rng.randint(0, 5)):
        t = rng.choice(["s32 *", "u8 *", "s16 *", "void (**)(void)", "T **", "f32 *", "struct S *", "double *", "u8"])
        parts.append(rng.choice(["x = ", "", "f(", "y = (s32) "]) + "M2C_FIELD(%s, %s, %s)" % (rng.choice(["p", "q", "p+1", "arg0", "a.b", "1p"]), t, rng.choice(["0", "4", "0x10", "8u", "-4", "x", "010"])) + rng.choice([";", "", " + 1;"]))
    return " ".join(parts)


def fields(rng):
    t = m2c_text(rng)
    lo = rng.choice([0, 0, 0, rng.randint(0, len(t) + 2)])
    hi = rng.choice([None, None, rng.randint(0, len(t) + 2), len(t)])
    return [t, lo, hi]


def func_source(rng):
    body = []
    for _ in range(rng.randint(0, 8)):
        body.append(rng.choice(["    s32 a;", "    T *p;", "    u8 *q, r;", "    a = 1;", "    if (a) {", "        p->x = 2;", "    }", "    foo(a);", "    while (1) { a++; }",
                                "    {", "    }", "    return a;", "    s32 b, *c;", "    u8 buf[4];", "    unsigned char z;"]))
    pre = rng.choice(["", "", "extern int x;\n", "#define A 1\n"])
    sig = rng.choice(["void f(s32 arg0)", "s32 f(void)", "void f(void)\n"])
    return pre + sig + "\n{\n" + "\n".join(body) + "\n}\n"


def src_name(rng):
    return [func_source(rng), rng.choice(["f"] * 12 + ["g"])]


def blocks(rng):
    return src_name(rng)


def simple(rng):
    return [rng.choice(["a = 1;", " b = f(x); ", "return 1;", "x: a = 1;", "a = 1", "if (a) b;", "{ a = 1; }", "label:;", "a ? b : c;", "dofoo();", "do_it;", "casex = 1;", "case:", "", ";", "a::b;", "a = 1; } "])]


def calls_in(rng):
    text = " ".join(rng.choice(["f(1)", "a.g(2)", "p->h(3)", "M2C_FIELD(p, s32 *, 4)", "sizeof(x)", "x = foo (y);", "bar", "if (a)", "q(r(s))", "_x1(", "9a(", "(b)"])
                    for _ in range(rng.randint(0, 5)))
    return [text, rng.choice([["M2C_FIELD", "sizeof"], ["f"], [], ["M2C_FIELD", "sizeof", "q"], ["foo", "bar", "g"]])]


def store_target(rng):
    return [rng.choice(["a = 1;", " x = y; ", "a += 1;", "a == b;", "a = b = c;", "*p = 3;", "p->x = f(1,2) ;", "a = ;", "= 1;", "a[0] = 1 ;\n", "a -= 2;", "a != 3;", "a <= 3;",
                        "a = 1; b = 2;", "a = 1", "a>= 1;", "x = a == b;", "a  =  b  ;   ", "a|= 4;", "a  <\n= 3;"])]


def writes(rng):
    n = rng.choice(["a", "p", "x1"])
    text = " ".join(rng.choice([f"{n} = 1;", f"{n} += 2;", f"{n} == 3;", f"&{n}", f"y = &{n};", f"{n}++;", f"--{n};", f"q.{n} = 1;", f"{n} <<= 1;", f"{n}>>=2;", f"f({n});", f"x{n} = 2;", f"a & {n}", f"{n}->z = 1;", f"{n} = = 2;"])
                    for _ in range(rng.randint(0, 3)))
    return [text, n]


def mentions_of(rng):
    n = rng.choice(["a", "p", "x1"])
    text = " ".join(rng.choice([n, f"{n}x", f"x{n}", f".{n}", f">{n}", f"->{n}", f"{n}.", f"({n})", "other"]) for _ in range(rng.randint(0, 6)))
    return [text, n]


def fresh(rng):
    n = rng.choice(["a", "tmp"])
    taken = rng.sample([f"{n}_x", f"{n}_x_", f"{n}_x__", "b", "tmp_y"], rng.randint(0, 4))
    return [n, taken, rng.choice(["x", "y", ""])]


def declare(rng):
    return [func_source(rng), rng.choice(["f"] * 12 + ["g"]), [rng.choice(["s32 a;", "T *p;", "u8 b;"]) for _ in range(rng.choice([0, 1, 1, 2, 3, 1, 2, 1, 2]))]]


def declaring(rng):
    return [rng.choice(["s32", "T *", "T*", " u8  ", "struct S **", "", "char *\n"]), rng.choice(["a", "p", "x1"])]


def local_type(rng):
    return src_name(rng) + [rng.choice(["a", "p", "q", "r", "b", "c", "buf", "z", "nope"])]


def indentation(rng):
    src = func_source(rng)
    return [src, rng.choice([0, 1, rng.randint(0, len(src) + 2), rng.randint(0, len(src)), rng.randint(0, len(src)), rng.randint(0, len(src)), rng.randint(0, len(src)), rng.randint(0, len(src)), rng.randint(0, len(src)), rng.randint(0, len(src)), rng.randint(0, len(src)), rng.randint(0, len(src)), -1, -3])]


def stmts(rng):
    src, name = src_name(rng)
    return [src, name, rng.choice([0, 1, rng.randint(0, len(src)), src.find("{") + 1 if "{" in src else 0]), rng.choice([len(src), rng.randint(0, len(src)), len(src) - 2, len(src), len(src), len(src) + 3])]


FUNCTIONS = {
    "hand_found_support.number": number, "hand_found_support.operands": operands, "hand_found_support.instructions": instructions,
    "hand_found_support.copy_source": copy_source, "hand_found_support.memory": memory, "hand_found_support.field_size": field_size,
    "hand_found_support.fields": fields, "hand_found_support.blocks": blocks, "hand_found_support.simple": simple, "hand_found_support.calls_in": calls_in,
    "hand_found_support.store_target": store_target, "hand_found_support.writes": writes, "hand_found_support.mentions_of": mentions_of,
    "hand_found_support.fresh": fresh, "hand_found_support.declare": declare, "hand_found_support.declaring": declaring,
    "hand_found_support.local_type": local_type, "hand_found_support.indentation": indentation, "hand_found_support.stmts": stmts,
}


def _view_then(fn):
    def run(source, name, *rest):
        part = view(source, name)
        return None if part is None else fn(part, source, *rest)
    return run


def _stmts(source, name, lo, hi):
    part = view(source, name)
    if part is None:
        return None
    if lo < 0 or hi > len(part.clean):
        return NotImplemented
    return hf.stmts(part, lo, hi)


WRAPPERS = {
    "hand_found_support.fields": lambda clean, lo, hi: [(f.start, f.end, f.base, f.kind, f.offset, f.size) for f in hf.fields(clean, lo, hi)],
    "hand_found_support.blocks": _view_then(lambda part, source: hf.blocks(part)),
    "hand_found_support.declare": _view_then(lambda part, source, decls: hf.declare(source, part, decls)),
    "hand_found_support.local_type": _view_then(lambda part, source, local: hf.local_type(part, local)),
    "hand_found_support.stmts": _stmts,
    "hand_found_support.indentation": lambda source, at: hf.indentation(source, at) if at >= 0 else NotImplemented,
}
