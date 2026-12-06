import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import type { MonitorStatus } from '@/types';

export type DisplayStatus = MonitorStatus | 'paused' | 'maintenance' | 'degraded';

const colors: Record<DisplayStatus, string> = {
    up: 'bg-status-up',
    down: 'bg-status-down',
    pending: 'bg-status-paused',
    paused: 'bg-status-paused',
    maintenance: 'bg-status-maintenance',
    degraded: 'bg-status-degraded',
};

/**
 * What the dashboard shows: a paused monitor reads as paused, and one under maintenance as such, whatever it
 * last reported. One that is up but answering slower than its threshold reads as degraded.
 */
export function displayStatus(monitor: {
    status: MonitorStatus;
    paused: boolean;
    maintenance: boolean;
    degraded?: boolean;
}): DisplayStatus {
    if (monitor.paused) {
        return 'paused';
    }

    if (monitor.maintenance) {
        return 'maintenance';
    }

    return monitor.status === 'up' && monitor.degraded ? 'degraded' : monitor.status;
}

export function statusLabel(status: DisplayStatus): string {
    return status === 'maintenance' ? t('maintenance.status') : t(`monitors.status.${status}`);
}

interface Props {
    status: DisplayStatus;
    className?: string;
    /** Skips the pulse, for dots that mark a past moment rather than live state. */
    still?: boolean;
}

export function StatusDot({ status, className, still = false }: Props) {
    return (
        <span className={cn('relative flex size-2.5 shrink-0', className)}>
            {status === 'up' && !still && (
                <span className="absolute inset-0 rounded-full bg-status-up motion-safe:animate-status-pulse" />
            )}
            <span
                className={cn(
                    'relative size-full rounded-full transition-colors duration-500 motion-reduce:transition-none',
                    colors[status],
                )}
            />
        </span>
    );
}
