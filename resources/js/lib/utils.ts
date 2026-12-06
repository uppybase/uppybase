import { clsx, type ClassValue } from 'clsx';
import { twMerge } from 'tailwind-merge';

export function cn(...inputs: ClassValue[]) {
    return twMerge(clsx(inputs));
}

/** Keeps password managers (1Password, LastPass, Bitwarden, Dashlane, Proton Pass) from drawing their fill button in a field. */
export const noPasswordManager = {
    'data-1p-ignore': true,
    'data-lpignore': 'true',
    'data-bwignore': true,
    'data-form-type': 'other',
    'data-protonpass-ignore': 'true',
} as const;
