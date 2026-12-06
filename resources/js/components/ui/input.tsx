import * as React from 'react';
import { cn, noPasswordManager } from '@/lib/utils';

interface Props extends React.ComponentProps<'input'> {
    /** Lets password managers offer to fill the field: for sign-in credentials only. */
    passwordManager?: boolean;
}

function Input({ className, type, passwordManager = false, ...props }: Props) {
    return (
        <input
            type={type}
            data-slot="input"
            className={cn(
                'h-9 w-full min-w-0 rounded-md border border-input bg-transparent px-3 py-1 text-base shadow-xs transition-[color,box-shadow] outline-none selection:bg-primary selection:text-primary-foreground file:inline-flex file:h-7 file:border-0 file:bg-transparent file:text-sm file:font-medium file:text-foreground placeholder:text-muted-foreground disabled:pointer-events-none disabled:cursor-not-allowed disabled:opacity-50 md:text-sm dark:bg-input/30',
                'focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50',
                'aria-invalid:border-destructive aria-invalid:ring-destructive/20 dark:aria-invalid:ring-destructive/40',
                className,
            )}
            {...(passwordManager ? {} : noPasswordManager)}
            {...props}
        />
    );
}

export { Input };
