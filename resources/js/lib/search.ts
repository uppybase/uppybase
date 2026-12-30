/** Whether every word someone typed is somewhere in these texts, in any order. The server searches by the same rule. */
export function matchesWords(term: string, texts: (string | null | undefined)[]): boolean {
    const all = texts.filter(Boolean).join(' ').toLowerCase();

    return term
        .toLowerCase()
        .split(/\s+/)
        .every((word) => all.includes(word));
}
