import type { ReactNode } from 'react';

import { useChangeCount } from '@/hooks/use-change-count';
import { cn } from '@/lib/utils';

/** One figure in a row of them: a label, the value, and a short note beside it. The value ticks when it changes. */
export function Stat({ label, value, detail }: { label: string; value: string; detail?: ReactNode }) {
    const changes = useChangeCount(value);

    return (
        <div className="rounded-xl border bg-card px-5 py-4">
            <dt className="text-xs font-medium tracking-wide text-subtle uppercase">{label}</dt>
            <dd className="mt-1 flex flex-wrap items-baseline gap-x-2 gap-y-0.5">
                <span
                    key={changes}
                    className={cn(
                        'font-mono text-xl font-medium whitespace-nowrap tabular-nums',
                        changes > 0 && 'inline-block motion-safe:animate-tick',
                    )}
                >
                    {value}
                </span>
                {detail && <span className="truncate text-xs text-muted-foreground">{detail}</span>}
            </dd>
        </div>
    );
}
