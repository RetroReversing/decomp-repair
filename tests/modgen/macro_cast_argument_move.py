"""Generators for macro_cast_argument_move (tests/module_diff.py)."""
NAME = "func_80001234"
BODIES = ["gDma(pkt, (((s16)(xl) * ((s16)({a}))) >> 7), _SHIFTL({a}, 16, 16) | _SHIFTL({b}, 0, 16))",
          "foo(_SHIFTL({a}, 16, 16), {a}, {b})", "bar(_SHIFTL( ({a}), 4, 4), {b} + {a})", "baz(_SHIFTL(({a}), 2, 2))",
          "q(_SHIFTL(({a} ), 1, 1), _SHIFTL({b}, 1, 1), {b}, x{a})", "r({b}, {a}.f, p->{a})", "s(_SHIFTL(  {a}, 1, 2), (_SHIFTL(({b}), 1, 1) + {b}))"]
CASTS = ["(s16)", "(s16)", "(u16)", "(s8)", "(u8)", "( s16 )", "(s32)", ""]


def arg(rng, x, cast):
    if cast == "same":
        return x
    return rng.choice([cast + " " + x, cast + x, "  " + cast + x, cast + " " + x + " "]) if cast else x


def variants(rng):
    out = []
    for m in range(rng.randint(1, 2)):
        mname = rng.choice(["HIRECT", "RECT", "PLACE"]) + str(m)
        a, b = rng.sample(["dsdx", "dtdy", "w", "h", "xl"], 2)
        params = rng.choice(["{a}, {b}", "pkt, {a}, {b}", "{a},{b}", "{a}"]).format(a=a, b=b)
        body = rng.choice(BODIES).format(a=a, b=b)
        sep = " \\\n    " if rng.random() < .3 else " "
        out.append("#define %s(%s)%s%s" % (mname, params, sep, body))
        pl = [x.strip() for x in params.split(",")]
        cast_a, cast_b = rng.choice(CASTS), rng.choice(CASTS)
        for _ in range(rng.randint(0, 3)):
            xs = []
            for p in pl:
                if p == a:
                    xs.append(arg(rng, rng.choice(["u", "v", "x1", "dsdx"]), cast_a if rng.random() < .9 else rng.choice(CASTS)))
                elif p == b:
                    xs.append(arg(rng, "y", cast_b))
                else:
                    xs.append("PKT")
            if rng.random() < .05:
                xs.append("extra")
            out.append("void %s%d(void) {\n    %s(%s);\n}" % (NAME, len(out), mname, ", ".join(xs)))
    rng.shuffle(out) if rng.random() < .3 else None
    src = "\n".join(out) + "\n"
    return [src, NAME]


FUNCTIONS = {"macro_cast_argument_move.variants": variants}
