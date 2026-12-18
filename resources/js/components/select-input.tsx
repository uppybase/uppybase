import type { ComponentProps } from 'react';

import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select';

/** Radix keeps the empty string for "nothing chosen", so an option without a value travels under this name. */
const NONE = '__none';

interface Props<Value extends string> extends Omit<
    ComponentProps<typeof SelectTrigger>,
    'value' | 'onChange' | 'children'
> {
    value: Value;
    onChange: (value: Value) => void;
    options: readonly { value: Value; label: string }[];
    /** Sends the value along with a plain form post. */
    name?: string;
    contentClassName?: string;
}

/** One choice from a short list: what a `<select>` does, drawn like the rest of the app. */
export function SelectInput<Value extends string>({
    value,
    onChange,
    options,
    name,
    disabled,
    contentClassName,
    ...trigger
}: Props<Value>) {
    return (
        <Select
            name={name}
            value={value === '' ? NONE : value}
            disabled={disabled}
            onValueChange={(next) => onChange((next === NONE ? '' : next) as Value)}
        >
            <SelectTrigger {...trigger}>
                <SelectValue />
            </SelectTrigger>
            <SelectContent className={contentClassName}>
                {options.map((option) => (
                    <SelectItem key={option.value} value={option.value === '' ? NONE : option.value}>
                        {option.label}
                    </SelectItem>
                ))}
            </SelectContent>
        </Select>
    );
}
