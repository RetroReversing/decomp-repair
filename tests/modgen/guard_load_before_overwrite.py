"""Generators for guard_load_before_overwrite: `o->age++; o->age = 0; if (o->wait == 0)`."""
from .wave5_l_common import wrap, noise

NAME = "func_80001234"


def make(rng):
    o = rng.choice(["o", "self->rec", "a.b"])
    sep = "." if "." in o else "->"
    member = "age"
    inc = rng.choice(["%s%sage++;", "%s%sage += 1;", "++%s%sage;", "%s%sage = 4;", "%s%sage--;", "%s%swait++;"]) % (o, rng.choice([sep, " " + sep + " "]))
    store = "%s%s%s = %s;" % (o, sep, rng.choice(["age", "age", "wait"]), rng.choice(["0", "NULL", "-1", "0x10", "1U", "x"]))
    base = o if rng.random() < .85 else "z"
    guard = rng.choice(["%s%swait == 0", "!%s%swait", "%s%swait", "%s%swait != NULL", "%s%swait > 3", "%s%swait++", "%s%sage == 0", "%s%swait && y", "%s%swait = 1"]) % (base, sep)
    body = [rng.choice(["    ", "\t"]) + inc] + noise(rng, rng.randint(0, 1) if rng.random() < .3 else 0)
    body += ["    " + store, "    if (%s) {" % guard, "        bar();", "    }"] + noise(rng, rng.randint(0, 1))
    if rng.random() < .15:
        body = body + body[:]
    return [wrap(rng, NAME, "\n".join(body)), NAME if rng.random() < .95 else "other", rng.choice(["", "", "typedef int T;\n"])]


FUNCTIONS = {"guard_load_before_overwrite.variants": make}
