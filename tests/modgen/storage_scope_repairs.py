"""Generators for storage_scope_repairs (tests/module_diff.py): an if/else whose arms load a `void *` local, with a do/while(0) scope."""
from . import common

VARS = ["p", "ptr", "base"]
FLAGS = [["-g"], ["-g2"], ["-g3"], ["-O2", "-g1"], ["-O2"], [], ["-g4"], ["-gx"], ["-g", "-O1"]]


def stmts(rng, n):
    return " ".join(f"{rng.choice(['a', 'b', 'c', 'x'])} = {rng.choice(['1', 'a + 2', 'q[3]', '0x10', 'b'])};" for _ in range(n))


def source(rng):
    v = rng.choice(VARS)
    ind = rng.choice(["    ", "\t"])
    use = rng.choice([f"b = *(int *)((char *) {v} + 4);", f"sink((char*){v});", f"c = ((char *){v})[2];", f"x = {v};" if rng.random() < .2 else f"a = 1;"])
    load1 = f"{v} = *(void **) (q + {rng.choice([4, 8, 'i'])});"
    if rng.random() < .1:
        load1 = f"{v} = *(void **) (q++);"
    load2 = f"{v} = *(void **) (r + 8);"
    scope = rng.choice(["do { z = 1; } while (0);"] * 14 + ["do { } while (0);", "z = 1;"])
    tail = stmts(rng, rng.choice([2, 2, 3, 3, 4, 5, 6, 6, 7]))
    if rng.random() < .1:
        tail += rng.choice([" if (a) { b = 1; }", " foo(a);", " a++;", " return;"])
    out = ["void f(int a) {"]
    out.append(f"{ind}void *{v};" if rng.random() < .95 else f"{ind}void *{v}, *w;")
    if rng.random() < .1:
        out.append(f"{ind}void *{v};")
    if rng.random() < .1:
        out.append(f"{ind}{v} = 0;")
    out.append(f"{ind}if (a > {rng.randint(0, 3)}) {{ {load1} {use} {scope} }}")
    out.append(f"{ind}{rng.choice(['else', 'else', 'else if (b) {} else', 'if (b) {}'])} {{ {load2} {tail} }}")
    if rng.random() < .1:
        out.append(f"{ind}{rng.choice([f'{v} = 0;', f'sink(&{v});'])}")
    if rng.random() < .05:
        out.append(f"{ind}" + rng.choice(["asm(\"nop\");", "volatile int k;", "#define K 1", "s = \"x\";"]))
    out.append("}")
    text = "\n".join(out)
    if rng.random() < .1:
        text = common.c_text(rng, 4) + "\n" + text
    return text


def variants(rng):
    flags = rng.choice(FLAGS if rng.random() < .25 else FLAGS[:4])
    return [source(rng), rng.choice(["f"] * 19 + ["g"]), rng.choice(["mips"] * 40 + ["arm", None]), flags]


FUNCTIONS = {"storage_scope_repairs.variants": variants}
