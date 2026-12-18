import { Search } from 'lucide-react';
import type { ComponentProps } from 'react';

import { Input } from '@/components/ui/input';
import { cn } from '@/lib/utils';

interface Props extends Omit<ComponentProps<typeof Input>, 'type' | 'onChange' | 'value'> {
    /** What is searched; it is the placeholder and the name screen readers hear. */
    label: string;
    value: string;
    onChange: (term: string) => void;
}

/** The small pill-shaped search field that sits in a row of filters. */
export function SearchInput({ label, value, onChange, className, ...input }: Props) {
    return (
        <div className="relative">
            <Search className="pointer-events-none absolute top-1/2 left-2.5 size-3.5 -translate-y-1/2 text-subtle" />
            <Input
                type="search"
                value={value}
                onChange={(event) => onChange(event.target.value)}
                placeholder={label}
                aria-label={label}
                className={cn('h-7 w-52 rounded-full pl-8 text-xs', className)}
                {...input}
            />
        </div>
    );
}
