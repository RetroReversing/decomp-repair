#!/usr/bin/env python3
"""Record what decompdecomp's Python search helpers answer for fixed inputs: tests/golden/search/helpers.json.

The Rust search (src/search.rs) ports the pure ranking and pair-composition helpers of decompdecomp's deep permuter
(app/repair_ranking.py, app/pair_search.py, Search.neutral_frontier). This script replays them in Python so tests/search.rs
can check the Rust against them. It needs a decompdecomp checkout:

    PYTHONPATH=<decompdecomp>/src python3 tools/gen_search_golden.py

Everything here is made-up C; no game data."""
import json
import os
import sys

from decompnet.app import pair_search, repair_ranking
from decompnet.app.deep_permuter import Search

BASE = """int f(int a, int b) {
    int i;
    int s;
    s = 0;
    for (i = 0; i < a; i++) {
        s += b;
        s ^= i;
    }
    g_total = s;
    return s;
}
"""


def edit(text, line, new):
    lines = text.splitlines(True)
    lines[line:line + 1] = new
    return ''.join(lines)


CHILDREN = {
    'one': edit(BASE, 3, ['    s = 0; /* a */\n']),
    'two': edit(BASE, 5, ['        s = s + b;\n']),
    'three': edit(BASE, 8, ['    g_total = s;\n', '    g_other = s;\n']),
    'four': edit(BASE, 9, []),
    'five': edit(BASE, 6, ['        s = s ^ i;\n', '        s++;\n']),
    'overlap': edit(BASE, 5, ['        s += b + 1;\n']),
    'crlf': BASE.replace('\n', '\r\n'),
}


def main():
    out = {}
    pairs = [('a', 'a1'), ('b', 'b1'), ('a', 'a2'), ('c', 'c1'), ('b', 'b2'), ('a', 'a3'), ('callee_array_extent', 'g1'),
             ('mips_debug_break', 'g2'), ('d', 'd1'), ('loop_sentinel_placement', 'g3')]
    out['round_robin_pairs'] = {'input': pairs, 'output': repair_ranking.round_robin_pairs(pairs)}
    labels_all = {c: f for f, c in pairs}
    out['guarded_first'] = {'input': pairs, 'output': [[labels_all[c], c] for c in
                                                       repair_ranking.guarded_first([c for _, c in pairs], labels_all)]}
    out['family_first'] = []
    labels = {c: f for f, c in pairs}
    for fast in (0, 2, 4, 20):
        got = repair_ranking.family_first([c for _, c in pairs], labels, fast)
        out['family_first'].append({'fast': fast, 'input': pairs, 'output': [[labels[c], c] for c in got]})
    out['neutral_frontier'] = []
    for width in (1, 3, 6):
        children = [('x', 'x1'), ('x', 'x2'), ('y', 'y1'), ('z', 'z1'), ('x', 'x3'), ('y', 'y2')]
        out['neutral_frontier'].append({'width': width, 'input': children,
                                        'output': Search.neutral_frontier(children, width)})
    out['hunks'] = {name: pair_search.hunks(BASE, text) for name, text in CHILDREN.items()}
    out['merge'] = []
    names = list(CHILDREN)
    for i, a in enumerate(names):
        for b in names[i:]:
            out['merge'].append({'first': a, 'second': b, 'output': pair_search.merge(BASE, CHILDREN[a], CHILDREN[b])})
    singles = [(30, 'fa', CHILDREN['one']), (10, 'fb', CHILDREN['two']), (20, 'fc', CHILDREN['three']),
               (40, 'fd', CHILDREN['four']), (5, 'fa', CHILDREN['five']), (15, 'fb', CHILDREN['overlap']),
               (25, 'fa', CHILDREN['crlf']), (35, 'fa', CHILDREN['one'] + ' ')]
    out['select'] = []
    for top, per in ((30, 3), (3, 3), (30, 1), (4, 2)):
        out['select'].append({'top': top, 'per_family': per, 'singles': singles,
                              'output': pair_search.select(singles, top, per)})
    out['compose'] = []
    for top, per, budget in ((30, 3, 120), (3, 3, 120), (30, 3, 2), (30, 1, 120)):
        out['compose'].append({'top': top, 'per_family': per, 'budget': budget, 'base': BASE, 'singles': singles,
                               'output': pair_search.compose(BASE, singles, top=top, per_family=per, budget=budget)})
    out['base'] = BASE
    out['children'] = CHILDREN
    out['splitlines'] = {text: text.splitlines(True) for text in ['a\nb', 'a\r\nb\r\n', 'a\rb\x0bc\x0cd\x1ce\x85f g h', '', '\n', 'x']}
    path = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'tests', 'golden', 'search', 'helpers.json')
    with open(path, 'w', encoding='utf-8') as handle:
        json.dump(out, handle, ensure_ascii=False, indent=1, sort_keys=True)
        handle.write('\n')
    print('wrote', os.path.normpath(path))


if __name__ == '__main__':
    sys.exit(main())
