"""Generators for wide_constant_shift_split (tests/module_diff.py): products by constants wider than 32 bits."""
from .wave3_m_common import func

OPERANDS = ["arg0", "(arg0 - (s32) &D_801D9220)", "p->x", "a[3]", "(s32) arg1", "x + 1", "foo(1)", "v", "(u8) arg0", "fv", "vv", "q.w",
            "(arg0 + arg1)", "*p", "(f32) arg0", "arr[i].k", "(s32 *) arg0", "-arg0"]
LITS = ["0x22222222000", "0x11111111000", "0x100000000", "0x200000000", "0x1FFFFFFFF", "0xFFFFFFFF000", "0x80000000000", "0x7F0000000",
        "8589934592", "4294967296", "17179869184", "123", "0x10", "0x123456789", "0x1000000000000", "0x40000000000000000",
        "0x1.5", "1000000000000"]
RARE = ["0xFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF", "010"]  # Python raises (010) or the Rust hands over (over 128 bits)
CONTEXT = ["return (s32) ({e}) >> 0x10;", "x = {e};", "y = ({e});", "foo({e}, 2);", "if ({e} < 3) {{ z = 1; }}", "return {e};", "w = (s32) {e} + 1;",
           "a = b = {e};", "k = -{e};", "m = 3 - {e};", "n = x ** {e};", "t = a & {e};", "u = a * {e} * 3;"]


def expr(rng):
    op, lit = rng.choice(OPERANDS), rng.choice(LITS if rng.random() < .985 else RARE)
    if rng.random() < .25:
        lit = "-" + rng.choice(["", " "]) + lit
    form = rng.random()
    if form < .55:
        return f"{op} * {lit}"
    if form < .8:
        return f"{lit} * {op}"
    if form < .9:
        return f"{op}*{lit}"
    return f"{lit}*{op}"


def variants(rng):
    stmts = []
    for _ in range(rng.randint(1, 4)):
        c = rng.choice(CONTEXT)
        stmts.append("    " + c.format(e=expr(rng)))
    if rng.random() < .15:
        stmts.insert(0, "    /* %s */" % expr(rng))
    if rng.random() < .1:
        stmts.insert(0, "#define M %s" % expr(rng))
    body = "\n".join(stmts)
    src = func(rng, body)
    header = rng.choice(["", "", "f32 fv;\n", "volatile s32 vv;\n", "float fv, g;", "volatile int *vv;"])
    return [src, "func_80001234", rng.choice([header, header, None]) if header else rng.choice(["", None])]


FUNCTIONS = {"wide_constant_shift_split.variants": variants}
