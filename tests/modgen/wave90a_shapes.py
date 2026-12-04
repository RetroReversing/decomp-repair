"""Shared builders for the wave90-A generators (no functions of its own): an m2c-layout function (one statement per line,
braces on lines of their own) with leading declarations, plus the perturbations that keep the guards of each module reachable."""

FUNCTIONS = {}

NAMES = ["f", "func_80003000", "handler", "step"]
LOCALS = ["a", "t", "flag", "temp_v0", "var_s0", "i", "n", "x", "acc", "p"]
BASES = ["gState", "D_80002000", "gTable", "ctx"]
OFFSETS = ["0x4", "0x74C", "0x2E", "0x10", "8", "0"]


def func(rng, name, decls, stmts, indent="    ", header=""):
    """A whole function: `decls` and `stmts` are lists of lines already without indentation."""
    out = [header + rng.choice(["void", "s32", "u32"]) + " " + name + "(" + rng.choice(["s32 arg0", "void", "s32 arg0, u8 *arg1", "void *arg0"]) + ")", "{"]
    out += [indent + d for d in decls]
    if decls and rng.random() < .5:
        out.append("")
    out += [indent + s for s in stmts]
    out.append("}")
    return "\n".join(out) + "\n"


def pick_name(rng):
    return rng.choice(NAMES)


def target(rng, name):
    """The name asked for: mostly the function itself, sometimes an absent one."""
    return name if rng.random() < .93 else "absent_fn"


def noise(rng):
    return rng.choice(["x = 1;", "y = func_80001000(arg0);", "if (x != 0)", "{", "}", "return;", "// note", "n++;", "a = b + 1;", "*(u8 *) (p + 4) = 2;"])


def sprinkle(rng, stmts):
    """A few unrelated statements before, between and after the shape."""
    out = list(stmts)
    for _ in range(rng.choice((0, 0, 1, 2))):
        out.insert(rng.randint(0, len(out)), noise(rng))
    return out
