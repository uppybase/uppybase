import { BellOff } from 'lucide-react';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import type { ServiceStatus } from '@/types/services';

const colors: Record<ServiceStatus, string> = {
    up: 'bg-status-up',
    down: 'bg-status-down',
    degraded: 'bg-status-degraded',
    // At risk shares the color of degraded but stays hollow, since nothing is wrong for visitors yet.
    at_risk: 'border-2 border-status-degraded',
    maintenance: 'bg-status-maintenance',
    paused: 'bg-status-paused',
    pending: 'bg-status-paused',
};

const tones: Record<ServiceStatus, string> = {
    up: 'text-status-up',
    down: 'text-status-down',
    degraded: 'text-status-degraded',
    at_risk: 'text-status-degraded',
    maintenance: 'text-status-maintenance',
    paused: 'text-muted-foreground',
    pending: 'text-muted-foreground',
};

export function ServiceStatusDot({ status, className }: { status: ServiceStatus; className?: string }) {
    return <span className={cn('size-2.5 shrink-0 rounded-full', colors[status], className)} />;
}

export function ServiceStatusLabel({ status, className }: { status: ServiceStatus; className?: string }) {
    return (
        <span className={cn('inline-flex items-center gap-2 text-sm font-medium', tones[status], className)}>
            <ServiceStatusDot status={status} />
            {t(`services.status.${status}`)}
        </span>
    );
}

/** Beside the status and not instead of it: a muted service can be down. */
export function MutedLabel() {
    return (
        <span className="inline-flex items-center gap-1 rounded-full border px-2 text-xs leading-5 text-muted-foreground">
            <BellOff className="size-3" />
            {t('services.muted')}
        </span>
    );
}
