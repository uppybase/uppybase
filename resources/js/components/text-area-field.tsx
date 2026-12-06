import type { ComponentProps } from 'react';

import { Label } from '@/components/ui/label';
import { cn, noPasswordManager } from '@/lib/utils';

interface Props extends ComponentProps<'textarea'> {
    name: string;
    label: string;
    hint?: string;
    error?: string;
}

export function TextAreaField({ name, label, hint, error, className, ...textarea }: Props) {
    const describedBy = error ? `${name}-error` : hint ? `${name}-hint` : undefined;

    return (
        <div className="grid content-start gap-2">
            <Label htmlFor={name}>{label}</Label>
            <textarea
                id={name}
                name={name}
                rows={4}
                aria-invalid={Boolean(error)}
                aria-describedby={describedBy}
                className={cn(
                    'w-full min-w-0 rounded-md border border-input bg-transparent px-3 py-2 text-base shadow-xs transition-[color,box-shadow] outline-none placeholder:text-muted-foreground md:text-sm dark:bg-input/30',
                    'focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50',
                    'aria-invalid:border-destructive aria-invalid:ring-destructive/20 dark:aria-invalid:ring-destructive/40',
                    className,
                )}
                {...noPasswordManager}
                {...textarea}
            />
            {error ? (
                <p id={`${name}-error`} className="text-sm text-destructive">
                    {error}
                </p>
            ) : (
                hint && (
                    <p id={`${name}-hint`} className="text-sm text-muted-foreground">
                        {hint}
                    </p>
                )
            )}
        </div>
    );
}
