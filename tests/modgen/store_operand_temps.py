"""Generators for store_operand_temps: stores whose value reads two (or other numbers of) array elements."""
from .wave5_l_common import wrap

NAMES = ["f", "func_80001234", "decode"]
STORES = ["sb[y] = (sym[k] << 7) + len[k];", "sb [ y ] = ( sym[ k ] << 7 ) + len[k];", "out[i] = a[i] + b[i];", "out[i] = a[i] * a[i];",
          "out[i] = a[i] + b[i] + c[i];", "out[i] = a[i] + g(b[i]);", "out[i] = a[i] ? b[i] : 0;", "out[i] = a[i] + b[i]++;",
          "out[i] = a[i] == b[i];", "x = a[i] + b[i];", "p->q[i] = a[i] + b[i];", "out[i] = a[i] + 1;", "out[i] = a[ i + 1 ] - a[i];",
          "out[i] = a[i] /* c */ + b[i];", "out[i] = x.a[i] + b[i];", "out[i + 1] = a[j] | b[k];"]


def args(rng):
    name = rng.choice(NAMES)
    body = []
    for _ in range(rng.randint(1, 3)):
        body.append("    " + rng.choice(STORES))
    if rng.random() < .1:
        body.insert(0, "    #define Q 1")
    src = wrap(rng, name if rng.random() < .95 else "other", "\n".join(body))
    return [src, name]


FUNCTIONS = {"store_operand_temps.variants": args}
