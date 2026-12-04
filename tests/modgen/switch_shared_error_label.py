"""Generators for switch_shared_error_label (tests/module_diff.py): a state machine whose non-switch arm holds a labelled
constant indexed store and a counter increment, and a switch arm that jumps back to it."""
from .wave3_m_common import func


def store(rng):
    st = rng.choice(["status[idx] = 5;", "tbl[i] = 0x10;", "err[ n ] = 3 ;", "a[b]=1;", "do { status[idx] = 5; } while (0);", "do { do { x[y] = 2; } while (0); } while (0);",
                     "status[idx] = other;", "status = 5;", "x[y] = f(1);", "{ x[y] = 1; }"])
    return st


def body(rng):
    tag = rng.choice(["error", "L_fail", "bad"])
    inc = rng.choice(["count++;", "count ++ ;", "n++;", "count += 1;", "tag2++;", "count--;"])
    lines = ["    if (mode == 0) {", "        x = 1;", "        return;"] if rng.random() < .8 else ["    if (mode == 0) {"]
    lines += [f"{tag}:" if rng.random() < .95 else "default:", "        " + store(rng), "        " + inc]
    arm = rng.choice(["    } else {", "    } else {", "    }else{", "    } else if (q) {", "    }"])
    lines.append(arm)
    cases = []
    sw = rng.choice(["switch (state) {", "switch (state)\n    {", "switch (state) { "])
    nc = rng.randint(1, 3)
    for k in range(nc):
        j = rng.random()
        if j < .5:
            cases.append(f"        case {k}: goto {tag};")
        elif j < .6:
            cases.append(f"        case 0x{k}: do {{ goto {tag}; }} while (0);")
        elif j < .7:
            cases.append(f"        case {k}: x = 1; break;")
        else:
            cases.append(f"        case {k}: goto {tag if rng.random() < .8 else 'other'};")
    if rng.random() < .08:
        cases.insert(0, rng.choice(["        int tmp;", "        s32 *p = 0;", "        if (z) { goto %s; }" % tag, "        { case 7: goto %s; }" % tag]))
    lines.append("        " + sw)
    lines += cases
    lines.append("        }")
    lines.append(rng.choice(["    }", "    }", "    } x = 3;"]))
    if rng.random() < .1:
        lines.append(rng.choice([f"    goto {tag};", "    y: z = 1;"]))
    return "\n".join(lines)


def variants(rng):
    src = func(rng, body(rng))
    if rng.random() < .1:
        src = rng.choice(["#define error 1\n", "#undef count\n", "#define status foo\n"]) + src
    name = "func_80001234" if rng.random() < .95 else "missing"
    header = rng.choice(["", "", "#define LINE __LINE__", "#define tag2 1", "extern int status[];"])
    return [src, name, header]


FUNCTIONS = {"switch_shared_error_label.variants": variants}
