"""Generators for phase_lifetime_repairs (tests/module_diff.py): the integer_lifetime_repairs functions plus phases of
float and pointer locals; `reaching` and `python_set_order` run through wrappers."""
from .integer_lifetime_repairs import args, args2, function, pick, NAME


def reaching_args(rng):
    src = function(rng)
    return [src, NAME, pick(rng, ["phase", "value", "tmp", "i", "flag", "color", "earlier", "phase_1", "tmp_2", "fx", "cur"])]


def _reaching(source, name, variable):
    from decomprepair import local_flow, phase_lifetime_repairs as m
    from decomprepair.allocator_call_guards import dominators
    flow = local_flow.analyze(source, name)
    if not flow:
        return None
    got = m.reaching(flow, variable, set(dominators(flow)))
    return [(k, sorted(v)) for k, v in sorted(got.items())]


def set_args(rng):
    n = rng.choice([1, 3, 6, 10, 20, 40, 100])
    keys = rng.sample(range(0, rng.choice([n, 2 * n, 8 * n, 300])), n) if rng.random() < .5 else sorted(rng.sample(range(0, 3 * n + 5), n))
    return [keys]


def _set_order(keys):
    return list(set({k: 1 for k in keys}))


def splits_args(rng):
    return args(rng)


FUNCTIONS = {
    "phase_lifetime_repairs.variants": args,
    "phase_lifetime_repairs.splits": splits_args,
    "phase_lifetime_repairs.reaching": reaching_args,
    "phase_lifetime_repairs.python_set_order": set_args,
}
WRAPPERS = {"phase_lifetime_repairs.reaching": _reaching, "phase_lifetime_repairs.python_set_order": _set_order}
