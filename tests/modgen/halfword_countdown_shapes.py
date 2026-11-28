"""Generators for halfword_countdown_shapes (tests/module_diff.py): the three edits of the module and the signed-entry shape."""
NAME = "func_80001234"
UNS = ["u32", "unsigned int", "unsigned", "(u32)"]
WORDS = ["s32", "int", "u32", "unsigned int", "signed int", "signed"]
HALF = ["s16", "short", "signed short"]


def successor(rng):
    t = rng.choice(["t", "timer", "cnt"])
    u = rng.choice(["u32", "unsigned int", "unsigned"])
    e = rng.choice(["((%s) %s)", "(%s) %s", "( ( %s ) %s )"]) % (u, t)
    return "    if ((%s + 1) %s n) {\n        foo();\n    }" % (e, rng.choice(["<=", ">", "<=", ">="]))


def counter(rng):
    v = rng.choice(["v", "i", "cnt"])
    w = rng.choice(WORDS)
    mask = rng.choice(["0xFFFF", "0xffff", "0xFFfF", "0xFF"])
    decl = "    %s %s;" % (w, v)
    lines = ["    %s = %s;" % (v, rng.choice(["0", "1", "x"] if rng.random() < .15 else ["0", "1"]))]
    lines.append(rng.choice(["    %s += 1;", "    %s++;", "    %s = %s + 1;", "    ++%s;"]).replace("%s = %s", "%s = " + v).replace("%s", v, 1)
                 if rng.random() < .85 else "    %s--;" % v)
    lines.append("    while ((%s & %s) < n) {\n        %s++;\n    }" % (v, mask, v))
    if rng.random() < .2:
        lines.append("    y = %s;" % v)
    return decl + "\n" + "\n".join(lines)


def countdown(rng):
    t, u = rng.choice([("t", "u"), ("temp", "temp2"), ("a", "b")])
    f = rng.choice(["*((s16 *) (p + 4))", "*((short *) (q->x))", "*((signed short *)(s))", "* ( ( s16 * ) ( p ) )"])
    h = rng.choice(HALF)
    operand = rng.choice(["((%s) %s)" % (h, t), "(%s) %s" % (h, t), t])
    f2 = f if rng.random() < .92 else f.replace("p", "r")
    cast = rng.choice(["", "(s32) ", "(u32)", "(int) "])
    shift = rng.choice(["0x10", "0x10", "16"])
    ind = rng.choice(["    ", "  "])
    text = "%s%s = %s;\n%sif (%s > 0) {\n%s    %s = %s - 1;\n%s    %s = %s%s;\n%s    if ((%s << %s) == 0) {\n%s        foo();\n%s    }\n%s}" % (
        ind, t, f, ind, operand, ind, u, t, ind, f2, cast, u, ind, u, shift, ind, ind, ind)
    decls = "".join("    s32 %s;\n" % x for x in (t, u) if rng.random() < .8)
    return decls + text + ("\n    z = %s;" % rng.choice([t, u, "1"]) if rng.random() < .15 else "")


def entry(rng):
    timer, idx, bound, sym = rng.choice([("timer", "i", "lim", "G"), ("t", "k", "b", "limit")])
    s = rng.choice(["s32", "int", "signed int", "signed"])
    u = rng.choice(["u32", "unsigned int"])
    decls = ["    %s %s;" % (s, timer), "    %s %s;" % (s, idx), "    %s *%s;" % (s, bound)]
    decls = [d for d in decls if rng.random() < .95]
    arm = "    if (flag) {\n        foo();\n    } else {\n        foo();\n    }\n" if rng.random() < .5 else ""
    if rng.random() < .3:
        arm = arm.replace("flag", timer if rng.random() < .8 else "other")
    guard = "((%s) %s) < ((%s) (*%s))" % (u, timer, u, bound)
    mid = "    %s = 0;\n" % idx
    if rng.random() < .1:
        mid += "    %s++;\n" % idx
    loop = "while ((%s & 0xFFFF) < n) {\n            %s++;\n        }" % (idx, idx) if rng.random() < .9 else "foo();"
    body = "\n".join(decls) + "\n" + arm + "    if (%s == 0) {\n%s    %s = &%s;\n        if (%s) {\n        %s\n        }\n    }\n" % (
        timer, mid, bound, sym, guard, loop)
    if rng.random() < .1:
        body += "    p = &%s;\n" % timer
    pre = "extern %s %s;\n" % (s, sym) if rng.random() < .93 else ""
    return pre, body


def variants(rng):
    parts, pre = [], ""
    kinds = rng.sample(["s", "c", "d", "e"], rng.randint(1, 4))
    for k in kinds:
        if k == "e":
            pre, b = entry(rng)
            parts.append(b)
        else:
            parts.append({"s": successor, "c": counter, "d": countdown}[k](rng))
    body = "\n".join(parts)
    src = pre + "void %s(void) {\n%s\n}\n" % (NAME, body)
    arch = rng.choice([None, None, "mips", "mips", "arm"])
    return [src, NAME if rng.random() < .95 else "nothere", arch]


FUNCTIONS = {"halfword_countdown_shapes.variants": variants}
