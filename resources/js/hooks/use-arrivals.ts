import { useState } from 'react';

/** Tells rows that came in through a live update from the ones the page opened with, so only those animate in. */
export function useArrivals(ids: string[]): (id: string) => boolean {
    const [initial] = useState(() => new Set(ids));

    return (id) => !initial.has(id);
}
