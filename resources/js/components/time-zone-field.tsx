import { useId, type ComponentProps } from 'react';

import { Field } from '@/components/field';
import { timeZones } from '@/lib/maintenance';

interface Props extends Omit<ComponentProps<typeof Field>, 'onChange' | 'value' | 'list'> {
    value: string;
    onChange: (zone: string) => void;
}

/** An IANA time zone, typed or picked from the ones the browser knows. */
export function TimeZoneField({ value, onChange, ...field }: Props) {
    const listId = useId();

    return (
        <>
            <Field
                {...field}
                value={value}
                list={listId}
                autoComplete="off"
                spellCheck={false}
                onChange={(event) => onChange(event.target.value)}
            />
            <datalist id={listId}>
                {timeZones().map((zone) => (
                    <option key={zone} value={zone} />
                ))}
            </datalist>
        </>
    );
}
