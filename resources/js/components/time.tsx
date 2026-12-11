import type { ReactNode } from 'react';

import { WithTooltip } from '@/components/ui/tooltip';
import { formatClock, formatDateMinute, formatDateTime, formatExact, formatRelative } from '@/lib/format';

const formats = {
    /** "2h ago" */
    relative: formatRelative,
    /** "Dec 11, 14:35:02" */
    datetime: formatDateTime,
    /** "Dec 11, 14:35" */
    minute: formatDateMinute,
    /** "14:35:02", under a heading that has the date */
    clock: formatClock,
} as const;

interface Props {
    /** The moment, as the server sends it. */
    value: string;
    format?: keyof typeof formats;
    className?: string;
    /** The sentence the moment stands in, such as "Expires in 3 days"; without it the moment stands alone. */
    children?: (time: string) => ReactNode;
}

/**
 * A moment, short in the row and exact on hover: a time that reads "2h ago" tells the date, the second and the
 * time zone, and a date tells how long ago it was.
 */
export function Time({ value, format = 'datetime', className, children }: Props) {
    const exact = formatExact(value);
    const time = formats[format](value);

    return (
        <WithTooltip label={format === 'relative' ? exact : `${formatRelative(value)} · ${exact}`}>
            <time dateTime={value} className={className}>
                {children ? children(time) : time}
            </time>
        </WithTooltip>
    );
}
