import { useState } from 'react';

import { formatSeconds, formatTimeRange } from '@/lib/format';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import type { ServiceDay } from '@/types';

const DAY = 24 * 60 * 60;

/** A service's history by day. It shows time and not checks, so it says nothing about how many monitors are behind it. */
export function ServiceDaysBar({ days, label, className }: { days: ServiceDay[]; label: string; className?: string }) {
    const [hovered, setHovered] = useState<number | null>(null);
    const day = hovered === null ? undefined : days[hovered];

    return (
        <div className={cn('relative', className)} onPointerLeave={() => setHovered(null)}>
            <div role="img" aria-label={label} className="flex h-7 items-stretch gap-0.5">
                {days.map((day, index) => (
                    <span
                        key={day.starts_at}
                        onPointerEnter={() => setHovered(index)}
                        className={cn(
                            'flex-1 rounded-[2px] transition-[opacity,transform] duration-150 motion-reduce:transition-none',
                            color(day),
                            hovered !== null && hovered !== index && 'opacity-40',
                            hovered === index && 'scale-y-115',
                        )}
                    />
                ))}
            </div>

            {hovered !== null && day && (
                <div
                    role="tooltip"
                    className="pointer-events-none absolute bottom-full z-20 mb-2 -translate-x-1/2 rounded-md border bg-popover px-2.5 py-1.5 font-mono text-xs whitespace-nowrap text-popover-foreground shadow-md"
                    style={{
                        left: `clamp(5.5rem, ${((hovered + 0.5) / days.length) * 100}%, calc(100% - 5.5rem))`,
                    }}
                >
                    <div className="text-muted-foreground">{formatTimeRange(day.starts_at, DAY)}</div>
                    <div className={cn(day.down_seconds > 0 && 'text-status-down')}>{summary(day)}</div>
                </div>
            )}
        </div>
    );
}

function summary(day: ServiceDay): string {
    if (day.measured_seconds === 0) {
        return t('status.day.noData');
    }

    return day.down_seconds === 0
        ? t('status.day.up')
        : t('status.day.down', { duration: formatSeconds(day.down_seconds) });
}

function color(day: ServiceDay): string {
    if (day.measured_seconds === 0) {
        return 'bg-border/40';
    }

    if (day.down_seconds === 0) {
        return 'bg-status-up';
    }

    return day.down_seconds * 2 >= day.measured_seconds ? 'bg-status-down' : 'bg-status-degraded';
}
