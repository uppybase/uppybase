import { useState } from 'react';

/**
 * How often the value changed since the component mounted. Used as a `key` it replays an
 * animation on every live update, while the first render stays still.
 */
export function useChangeCount(value: unknown): number {
    const [seen, setSeen] = useState(value);
    const [count, setCount] = useState(0);

    if (seen !== value) {
        setSeen(value);
        setCount(count + 1);
    }

    return count;
}
