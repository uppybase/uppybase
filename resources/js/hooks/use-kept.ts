import { useState } from 'react';

/** The last value a deferred prop had, so what it shows stays in place while a visit fetches it again. */
export function useKept<T>(value: T | undefined): T | undefined {
    const [kept, setKept] = useState(value);

    if (value !== undefined && value !== kept) {
        setKept(value);
    }

    return value ?? kept;
}
