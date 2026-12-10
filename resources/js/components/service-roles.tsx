import { Link } from '@inertiajs/react';

import { ServiceStatusDot } from '@/components/service-status';
import { StatusDot, statusLabel } from '@/components/status-dot';
import { WithTooltip } from '@/components/ui/tooltip';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import type { ServiceRole } from '@/types/services';

/** Past this many monitors a role shows a count instead of a dot for each. */
const MAX_DOTS = 5;

/** Whether a role has lost monitors down to exactly what it needs, so the next failure is an outage. */
export function hasNoMargin(role: ServiceRole): boolean {
    return role.working < role.total && role.working === role.minimum;
}

/** One role as a chip: its name, a dot per monitor, and the numbers once a monitor is out. */
export function RoleChip({ role }: { role: ServiceRole }) {
    const isCounted = role.total > MAX_DOTS || role.working < role.total;

    return (
        <span
            className={cn(
                'inline-flex items-center gap-2 rounded-md border px-2 py-1 text-xs',
                role.impact === 'supporting' && 'border-dashed',
            )}
        >
            <span className="font-medium">{role.name}</span>
            {role.total > MAX_DOTS ? (
                <ServiceStatusDot status={role.status} className="size-2" />
            ) : (
                <span className="flex items-center gap-1">
                    {role.monitors.map((monitor) => (
                        <WithTooltip key={monitor.id} label={`${monitor.name}: ${statusLabel(monitor.status)}`}>
                            <span>
                                <StatusDot status={monitor.status} still className="size-2" />
                            </span>
                        </WithTooltip>
                    ))}
                </span>
            )}
            {isCounted && (
                <span className="font-mono text-subtle tabular-nums">
                    {t('services.role.count', { working: role.working, total: role.total, minimum: role.minimum })}
                </span>
            )}
        </span>
    );
}

/** A role with its monitors listed, for the service page and an expanded row. */
export function RoleDetail({ role }: { role: ServiceRole }) {
    return (
        <li className="grid grid-cols-1 gap-2 px-5 py-4">
            <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
                <ServiceStatusDot status={role.status} />
                <span className="font-medium">{role.name}</span>
                <span className="font-mono text-xs text-subtle">
                    {t(`services.impact.${role.impact}`)}
                    {role.external && ` · ${t('services.role.external')}`}
                </span>
                <span className="ml-auto font-mono text-xs text-muted-foreground tabular-nums">
                    {t('services.role.working', { working: role.working, total: role.total, minimum: role.minimum })}
                </span>
            </div>
            <ul className="grid grid-cols-1 gap-1 pl-5">
                {role.monitors.map((monitor) => (
                    <li key={monitor.id} className="flex min-w-0 items-center gap-3 text-sm">
                        <StatusDot status={monitor.status} className="size-2" />
                        <Link
                            href={`/monitors/${monitor.id}`}
                            className="shrink-0 truncate font-medium hover:underline max-sm:max-w-[50%]"
                        >
                            {monitor.name}
                        </Link>
                        {monitor.primary && (
                            <span className="rounded-sm bg-brand-soft px-1.5 py-0.5 text-[11px] font-medium text-brand">
                                {t('services.form.primary')}
                            </span>
                        )}
                        <span className="truncate font-mono text-xs text-subtle">{monitor.target}</span>
                        <span className="ml-auto shrink-0 text-xs text-muted-foreground">
                            {statusLabel(monitor.status)}
                        </span>
                    </li>
                ))}
            </ul>
        </li>
    );
}
