import type { ComponentProps } from 'react';

import { Field } from '@/components/field';

/** A field for the 6-digit code an authenticator app shows, which phones can fill in from a message too. */
export function CodeField(props: ComponentProps<typeof Field>) {
    return (
        <Field
            inputMode="numeric"
            autoComplete="one-time-code"
            passwordManager
            pattern="[0-9 ]*"
            maxLength={7}
            className="h-11 text-center font-mono text-lg tracking-[0.4em]"
            {...props}
        />
    );
}
