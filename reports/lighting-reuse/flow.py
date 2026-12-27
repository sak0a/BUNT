"""Dominators and natural loops of a small control-flow graph."""


def reachable(graph, entry, without=None):
    seen, todo = set(), [entry]
    while todo:
        n = todo.pop()
        if n in seen or n == without:
            continue
        seen.add(n)
        todo += graph[n]
    return seen


def dominators(graph, entry):
    """node -> set of its dominators, for the nodes reached from entry."""
    live = reachable(graph, entry)
    back = {n: [p for p in live if n in graph[p]] for n in live}
    dom = {n: set(live) for n in live}
    dom[entry] = {entry}
    changed = True
    while changed:
        changed = False
        for n in live - {entry}:
            new = set.intersection(*(dom[p] for p in back[n])) | {n}
            if new != dom[n]:
                dom[n], changed = new, True
    return dom


def loops(graph, entry):
    """header -> blocks of its natural loop. Raises on an irreducible cycle, which has no such header."""
    dom = dominators(graph, entry)
    back = {n: [p for p in dom if n in graph[p]] for n in dom}
    found, closing = {}, set()
    for tail in dom:
        for head in graph[tail]:
            if head in dom[tail]:
                closing.add((tail, head))
                body, todo = found.setdefault(head, {head}), [tail]
                while todo:
                    n = todo.pop()
                    if n not in body:
                        body.add(n)
                        todo += back[n]
    # Without the closing edges a reducible graph has no cycle left.
    state = {}

    def visit(root):
        stack = [(root, iter(graph[root]))]
        state[root] = 1
        while stack:
            n, rest = stack[-1]
            for s in rest:
                if (n, s) in closing:
                    continue
                if state.get(s) == 1:
                    raise ValueError("irreducible control flow")
                if s not in state:
                    state[s] = 1
                    stack.append((s, iter(graph[s])))
                    break
            else:
                state[n] = 2
                stack.pop()
    visit(entry)
    return found


def depth(found):
    """node -> number of loops around it."""
    out = {}
    for body in found.values():
        for n in body:
            out[n] = out.get(n, 0) + 1
    return out
