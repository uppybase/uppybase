import { useCallback, useState } from 'react';

import type { Graph } from '@/types/automations';

interface History {
    graph: Graph;
    past: Graph[];
    future: Graph[];
    key: string | null;
    at: number;
}

const limit = 100;

/**
 * The graph with its own undo stack. Changes that share a `key` within a moment (typing in one
 * field) or a drag (`drag:` keys) become one step, so undo goes back the way a person thinks.
 */
export function useGraphHistory(initial: Graph) {
    const [history, setHistory] = useState<History>({ graph: initial, past: [], future: [], key: null, at: 0 });

    const change = useCallback((update: (graph: Graph) => Graph, key: string | null = null) => {
        setHistory((current) => {
            const graph = update(current.graph);

            if (graph === current.graph) {
                return current;
            }

            const now = Date.now();
            const merges = key !== null && key === current.key && (key.startsWith('drag:') || now - current.at < 1200);

            return {
                graph,
                past: merges ? current.past : [...current.past.slice(-limit + 1), current.graph],
                future: [],
                key,
                at: now,
            };
        });
    }, []);

    const undo = useCallback(() => {
        setHistory((current) =>
            current.past.length === 0
                ? current
                : {
                      graph: current.past[current.past.length - 1],
                      past: current.past.slice(0, -1),
                      future: [current.graph, ...current.future],
                      key: null,
                      at: 0,
                  },
        );
    }, []);

    const redo = useCallback(() => {
        setHistory((current) =>
            current.future.length === 0
                ? current
                : {
                      graph: current.future[0],
                      past: [...current.past, current.graph],
                      future: current.future.slice(1),
                      key: null,
                      at: 0,
                  },
        );
    }, []);

    /** Starts over from a graph the server sent, such as a restored version. */
    const reset = useCallback((graph: Graph) => setHistory({ graph, past: [], future: [], key: null, at: 0 }), []);

    return {
        graph: history.graph,
        canUndo: history.past.length > 0,
        canRedo: history.future.length > 0,
        change,
        undo,
        redo,
        reset,
    };
}
