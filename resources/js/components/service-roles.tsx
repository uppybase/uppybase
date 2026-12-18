import { Link } from '@inertiajs/react';
import { ArrowRight } from 'lucide-react';
import { Fragment } from 'react';

import { ServiceStatusDot } from '@/components/service-status';
import { StatusDot, statusLabel } from '@/components/status-dot';
import { WithTooltip } from '@/components/ui/tooltip';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import { formatSpan } from '@/lib/format';
import type { RoleMember, ServiceRole, ServiceStatus, ServiceSummary } from '@/types/services';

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
        <li id={`role-${role.id}`} className="grid scroll-mt-24 grid-cols-1 gap-2 px-5 py-4">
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

const chainTones: Partial<Record<ServiceStatus, string>> = {
    down: 'border-status-down/60',
    degraded: 'border-status-degraded/60',
    at_risk: 'border-status-degraded/60',
    maintenance: 'border-status-maintenance/60',
};

/** The roles as the path a request takes: critical ones in a row, supporting ones dashed beside them. */
export function RoleChain({ roles }: { roles: ServiceRole[] }) {
    const critical = roles.filter((role) => role.impact === 'critical');
    const supporting = roles.filter((role) => role.impact === 'supporting');

    return (
        <div className="flex flex-wrap items-stretch gap-2">
            {critical.map((role, index) => (
                <Fragment key={role.id}>
                    {index > 0 && (
                        <ArrowRight aria-hidden className="size-4 shrink-0 self-center text-subtle max-sm:hidden" />
                    )}
                    <ChainLink role={role} />
                </Fragment>
            ))}
            {supporting.map((role) => (
                <ChainLink key={role.id} role={role} />
            ))}
        </div>
    );
}

function ChainLink({ role }: { role: ServiceRole }) {
    return (
        <a
            href={`#role-${role.id}`}
            className={cn(
                'grid min-w-36 flex-1 content-start gap-1.5 rounded-xl border bg-card px-4 py-3 outline-none hover:border-border-strong focus-visible:ring-[3px] focus-visible:ring-ring/50 sm:max-w-64',
                role.impact === 'supporting' && 'border-dashed',
                chainTones[role.status],
            )}
        >
            <span className="truncate text-sm font-medium">{role.name}</span>
            <span className="font-mono text-xs text-muted-foreground tabular-nums">
                {t('services.role.count', { working: role.working, total: role.total, minimum: role.minimum })}
            </span>
            <span className="flex flex-wrap items-center gap-1">
                {role.total > MAX_DOTS ? (
                    <ServiceStatusDot status={role.status} className="size-2" />
                ) : (
                    role.monitors.map((monitor) => (
                        <WithTooltip key={monitor.id} label={`${monitor.name}: ${statusLabel(monitor.status)}`}>
                            <span>
                                <StatusDot status={monitor.status} still className="size-2" />
                            </span>
                        </WithTooltip>
                    ))
                )}
            </span>
        </a>
    );
}

const troubled: RoleMember['status'][] = ['down', 'degraded', 'maintenance', 'paused'];

/** The monitors that explain why a service is not simply up, the most alarming first, each once. */
export function causes(service: ServiceSummary): RoleMember[] {
    const seen = new Map<string, RoleMember>();

    service.roles
        .flatMap((role) => role.monitors)
        .filter((monitor) => troubled.includes(monitor.status))
        .forEach((monitor) => seen.set(monitor.id, monitor));

    return [...seen.values()].sort((a, b) => troubled.indexOf(a.status) - troubled.indexOf(b.status));
}

/** What is wrong, in a sentence: the first cause by name and how many more there are. */
export function causeText(service: ServiceSummary, now = new Date().toISOString()): string | null {
    const [first, ...rest] = causes(service);

    if (!first) {
        return null;
    }

    const sentence =
        first.status === 'down' && first.status_changed_at
            ? t('services.cause.downFor', {
                  name: first.name,
                  duration: formatSpan(first.status_changed_at, now),
              })
            : t(`services.cause.${first.status as 'down' | 'degraded' | 'maintenance' | 'paused'}`, {
                  name: first.name,
              });

    return rest.length > 0 ? `${sentence} ${t('services.cause.more', { count: rest.length })}` : sentence;
}
