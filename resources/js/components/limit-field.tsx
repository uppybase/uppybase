import { useEffect, useId, useState, type ReactNode } from 'react';

import { Input } from '@/components/ui/input';
import { Switch } from '@/components/ui/switch';
import { formatCount } from '@/lib/format';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';

/** A whole number typed into a short field; only values within bounds reach `onChange`. */
export function CountInput({
    id,
    value,
    onChange,
    min = 1,
    max = 100_000,
    label,
    className,
}: {
    id?: string;
    value: number;
    onChange: (value: number) => void;
    min?: number;
    max?: number;
    label?: string;
    className?: string;
}) {
    const fallbackId = useId();
    const inputId = id ?? fallbackId;
    const [text, setText] = useState(String(value));
    const parsed = /^\d+$/.test(text.trim()) ? Number(text.trim()) : null;
    const isValid = parsed !== null && parsed >= min && parsed <= max;

    // Undo or a reset can change the value underneath; follow it unless it is what was typed.
    useEffect(() => {
        setText((current) => (Number(current) === value ? current : String(value)));
    }, [value]);

    const errorId = `${inputId}-range`;

    return (
        <>
            <Input
                id={inputId}
                value={text}
                inputMode="numeric"
                autoComplete="off"
                aria-label={label}
                aria-invalid={!isValid}
                aria-describedby={isValid ? undefined : errorId}
                onChange={(event) => {
                    const next = event.target.value;
                    const number = /^\d+$/.test(next.trim()) ? Number(next.trim()) : null;

                    setText(next);

                    if (number !== null && number >= min && number <= max) {
                        onChange(number);
                    }
                }}
                onBlur={() => !isValid && setText(String(value))}
                className={cn('h-8 w-20 text-center font-mono tabular-nums', className)}
            />
            {!isValid && (
                // The input sits inside a sentence; the message takes its own line below it.
                <span id={errorId} role="alert" className="order-last basis-full text-xs text-destructive">
                    {t('limits.range', { min: formatCount(min), max: formatCount(max) })}
                </span>
            )}
        </>
    );
}

/** A limit that can be switched off; its controls only show while it is on. */
export function LimitToggle({
    title,
    description,
    enabled,
    onEnabledChange,
    off,
    children,
}: {
    title: string;
    description?: string;
    enabled: boolean;
    onEnabledChange: (enabled: boolean) => void;
    /** Shown in place of the controls while the limit is off. */
    off?: ReactNode;
    children: ReactNode;
}) {
    const id = useId();

    return (
        <div className="grid gap-3">
            <div className="flex items-start gap-3">
                <Switch
                    id={id}
                    checked={enabled}
                    onCheckedChange={onEnabledChange}
                    aria-describedby={description ? `${id}-hint` : undefined}
                    className="mt-0.5"
                />
                <label htmlFor={id} className="grid gap-0.5">
                    <span className="text-sm font-medium">{title}</span>
                    {description && (
                        <span id={`${id}-hint`} className="text-xs text-muted-foreground">
                            {description}
                        </span>
                    )}
                </label>
            </div>
            {enabled ? (
                <div className="flex flex-wrap items-center gap-x-2 gap-y-2 pl-12 text-sm">{children}</div>
            ) : (
                off && <p className="pl-12 text-xs text-muted-foreground">{off}</p>
            )}
        </div>
    );
}
