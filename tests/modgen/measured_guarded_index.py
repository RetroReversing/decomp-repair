"""Generators for measured_guarded_index (tests/module_diff.py): the inverted entry test in assembly rows and in C."""
from .wave5_l_common import ASM_NOISE, wrap

NAME = "func_80001234"


def rows(rng):
    c, i, s, b = rng.choice(["v0", "t0"]), rng.choice(["a1", "v1"]), rng.choice(["a2", "t1"]), rng.choice(["a0", "s0"])
    left = ["slti $%s, $%s, 2" % (c, i), "xori $%s, $%s, 1" % (c, c), "beqz $%s, .L80001040" % c, "move $v1, $zero", "sll $%s, $%s, 2" % (s, i),
            "addu $t2, $%s, $%s" % (s, b)]
    right = ["slti $%s, $%s, 2" % (c, i), "bnez $%s, .L80001040" % c, "addu $t2, $%s, $%s" % (b, s)]
    if rng.random() < .1:
        left[3] = "move $v1, $v0"
    if rng.random() < .1:
        right[1] = "beqz $%s, .L80001040" % c
    if rng.random() < .1:
        right[2] = "addu $t2, $%s, $%s" % (s, b)
    out = [(" ", rng.choice(ASM_NOISE), rng.choice(ASM_NOISE)) for _ in range(rng.randint(10, 40) if rng.random() < .95 else 3)]
    p = rng.randint(0, len(out))
    for k, l in enumerate(left):
        out.insert(p + k, ("|", l, rng.choice(["", right[k % 3]])))
    q = rng.randint(0, len(out))
    for k, r in enumerate(right):
        out.insert(q + k, ("|", "", r))
    return out


def make(rng):
    idx = rng.choice(["idx", "i", "n"])
    dst = rng.choice(["dst", "out", "p"])
    bs = rng.choice(["base", "src"])
    test = rng.choice(["if (%s >= 2) {", "if ( %s >=2 ) {", "if (%s > 2) {", "if (%s >= 3) {"]) % idx
    expr = rng.choice(["%s = (%s * 4) + %s;", "%s = ( %s * 4 ) + %s ;", "%s = %s * 4 + %s;"]) % ((dst, idx, bs) if rng.random() < .93 else (idx, idx, bs))
    body = ["    %s %s;" % (rng.choice(["s32", "s32", "u32"]), idx), "    void *%s;" % dst, "    " + test, "        " + expr, "    }", "    return;"]
    if rng.random() < .08:
        body.insert(3, "    /* c */")
    if rng.random() < .05:
        body.insert(1, "    volatile int z;")
    args = rng.choice(["void *%s" % bs, "void *%s" % bs, "s32 a, void * %s" % bs, "s32 *%s" % bs])
    src = wrap(rng, NAME, "\n".join(body), "", "void", args)
    return [src, NAME if rng.random() < .96 else "other", "", rows(rng)]


FUNCTIONS = {"measured_guarded_index.variants": make}
