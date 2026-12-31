import { router, usePage } from '@inertiajs/react';
import { useEffect, useRef, useState } from 'react';

/** Long enough that a word is one step, short enough that a copied address is right. */
const TYPING_MS = 300;

export function urlParam(url: string, name: string): string | null {
    return new URLSearchParams(url.split('?')[1] ?? '').get(name);
}

/**
 * A search term that also stands in the address, next to whatever else `hrefFor` puts there. Typing replaces the
 * current entry in the history, so back still leads to the page before, and asks the server for nothing.
 */
export function useSearchInUrl(hrefFor: (term: string | null) => string): [string, (term: string) => void] {
    const { url } = usePage();
    const inUrl = urlParam(url, 'search') ?? '';
    const [term, setTerm] = useState(inUrl);
    const written = useRef(inUrl);
    const current = useRef(url);
    const href = hrefFor(term.trim() || null);

    useEffect(() => {
        current.current = url;
    }, [url]);

    // A link can lead to another term, such as none; what was written here is already on screen.
    useEffect(() => {
        if (inUrl !== written.current) {
            written.current = inUrl;
            setTerm(inUrl);
        }
    }, [inUrl]);

    useEffect(() => {
        const timer = setTimeout(() => {
            if (!isSame(current.current, href)) {
                written.current = urlParam(href, 'search') ?? '';
                router.replace({ url: href, preserveScroll: true, preserveState: true });
            }
        }, TYPING_MS);

        return () => clearTimeout(timer);
    }, [href]);

    return [term, setTerm];
}

function isSame(a: string, b: string): boolean {
    const params = (url: string) => {
        const sorted = new URLSearchParams(url.split('?')[1] ?? '');
        sorted.sort();

        return sorted.toString();
    };

    return params(a) === params(b);
}
