"""Generators for guarded_empty_switch_case: a C switch plus the asm of a guarded jump-table dispatch."""
NAME = "func_80001234"


def dispatch(rng, count=None):
    count = count if count is not None else rng.choice([2, 3, 5, 6, 8, 9, 0x10, 300])
    r, i = rng.choice([("a0", "a1"), ("v0", "v1"), ("at", "a0"), ("a0", "a0")])
    t = rng.choice(["jtbl_80001000", "D_80002000"])
    c = hex(count) if rng.random() < .4 else str(count)
    lines = [f"sltiu ${r}, ${i}, {c}", f"beqz ${r}, .L80001040", f"sll ${r}, ${i}, 2", f"lui $at, %hi({t})",
             f"addu $at, $at, ${r}", f"lw $v1, %lo({t})($at)", "jr $v1"]
    if rng.random() < .1:
        lines[rng.randrange(1, 7)] = "nop"
    if rng.random() < .15:
        lines[5] = lines[5].replace("$v1", "$t0")
    sep = rng.choice(["\n", "\n", "\r\n"])
    pre = rng.choice(["glabel func\n", "/* 0 80001000 */ ", "", "  "])
    return pre + sep.join((("/* 1 2 3 */ " if rng.random() < .3 else "") + ("  " if rng.random() < .2 else "") + l) for l in lines) + "\nnop\n"


def label(rng, v):
    return rng.choice([str(v)] * 5 + [hex(v), f"0{v}" if 0 < v < 8 and rng.random() < .05 else str(v)])


def switch(rng, vals, empty=None):
    arms = []
    for v in vals:
        arm = "break;" if v == empty else rng.choice(["x = 1; break;", "return;", "x = 2;", "break;", ""])
        arms.append(f"    case {label(rng, v)}: {arm}")
    default = rng.choice(["    default: y = 2; break;", ""])
    order = arms[:]
    if default and rng.random() < .5:
        order.insert(rng.randrange(len(order) + 1), default)
    else:
        order.append(default)
    return "switch (s) {\n" + "\n".join(order) + "\n}"


def args(rng):
    n = rng.choice([4, 5, 6, 7])
    hi = rng.choice([n - 1, n, n + 1, 8, 12])
    vals = sorted(rng.sample(range(0, max(hi, n) + 1), n))
    empty = vals[-1] if rng.random() < .4 else None
    body = switch(rng, vals, empty)
    if rng.random() < .1:
        body += "\n" + switch(rng, rng.sample(range(0, 9), 4))
    asm = dispatch(rng, rng.choice([None, None, max(vals) + 1, max(vals) + 3, 8, 9]))
    if rng.random() < .4:
        asm += dispatch(rng)
    return [f"void {NAME}(int s) {{\n{body}\n}}\n", NAME if rng.random() < .97 else "zz", asm]


FUNCTIONS = {"guarded_empty_switch_case.variants": args,
             "guarded_empty_switch_case.bounds": lambda rng: [args(rng)[2]]}
