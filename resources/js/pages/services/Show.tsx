import { Time } from '@/components/time';
import { Head, Link } from '@inertiajs/react';
import { BellOff, ChevronLeft, Pencil, RefreshCw, TriangleAlert } from 'lucide-react';
import { useState, type ReactNode } from 'react';

import { LogSentence } from '@/components/log-entry';
import { ManagedByBadge } from '@/components/managed-by';
import { ReportIncidentDialog } from '@/components/incident-report';
import { RowActions } from '@/components/row-actions';
import { DeleteServiceDialog, ServiceMenuItems, checkNow } from '@/components/service-actions';
import { RoleChain, RoleDetail, causeText, hasNoMargin } from '@/components/service-roles';
import { MutedLabel, ServiceStatusDot, ServiceStatusLabel } from '@/components/service-status';
import { Stat } from '@/components/stat';
import { Button } from '@/components/ui/button';
import { useIsAdmin } from '@/hooks/use-is-admin';
import { useLive } from '@/hooks/use-live';
import { AppLayout } from '@/layouts/app-layout';
import { formatDay, formatUptime } from '@/lib/format';
import { t } from '@/lib/i18n';
import type { LogEntry } from '@/types';
import type { ServiceNeighbour, ServiceSummary } from '@/types/services';

interface OpenIncident {
    id: string;
    /** The monitor that is down, or null when a service is. */
    monitor: string | null;
    /** This service, or the one that drags it along. */
    service: string | null;
    cause: string | null;
    started_at: string;
}

interface Props {
    service: ServiceSummary;
    /** What is going on here: its own incident, those that drag it along, and loose ones of its monitors. */
    incidents: OpenIncident[];
    /** `null` for viewers, who cannot read the log. */
    activity: LogEntry[] | null;
    /** How many subscribers of status pages an email about the service would reach. */
    reach: number;
}

export default function Show({ service, incidents, activity, reach }: Props) {
    useLive(['service', 'incidents']);
    const [isDeleting, setIsDeleting] = useState(false);
    const [isReporting, setIsReporting] = useState(false);
    const isAsReported = service.reported_status !== null && service.reported_status === service.own_status;
    const cause = causeText(service);
    const working = service.roles.reduce((sum, role) => sum + role.working, 0);
    const total = service.roles.reduce((sum, role) => sum + role.total, 0);
    const healthyRoles = service.roles.filter((role) => role.status === 'up' || role.status === 'pending').length;
    const isAdmin = useIsAdmin();
    // Before 30 days are measured, the figure is about less than it says.
    const isNew = Date.now() - new Date(service.measured_since).getTime() < 30 * 24 * 60 * 60 * 1000;
    const url = `/services/${service.id}`;
    const withoutMargin = service.roles.filter(hasNoMargin);

    return (
        <>
            <Head title={service.name} />

            <Link
                href="/services"
                className="inline-flex items-center gap-1 text-sm text-muted-foreground transition-colors hover:text-foreground"
            >
                <ChevronLeft className="size-4" /> {t('services.back')}
            </Link>

            <div className="mt-2 flex flex-wrap items-start justify-between gap-4">
                <div className="grid gap-2">
                    <h1 className="text-2xl font-semibold tracking-tight">{service.name}</h1>
                    <div className="flex flex-wrap items-center gap-3">
                        <ServiceStatusLabel status={service.status} />
                        {service.muted_at && <MutedLabel />}
                        {service.group && <span className="text-sm text-muted-foreground">{service.group}</span>}
                        <ManagedByBadge managedBy={service.managed_by} />
                    </div>
                </div>
                {isAdmin && (
                    <div className="flex flex-wrap items-center gap-2">
                        <Button variant="outline" size="sm" disabled={service.paused} onClick={() => checkNow(service)}>
                            <RefreshCw /> {t('services.checkNow')}
                        </Button>
                        <Button asChild size="sm" variant="outline">
                            <Link href={`${url}/edit`}>
                                <Pencil /> {t('services.edit')}
                            </Link>
                        </Button>
                        <RowActions label={t('services.more', { name: service.name })}>
                            <ServiceMenuItems
                                service={service}
                                onPage
                                onReport={() => setIsReporting(true)}
                                onDelete={() => setIsDeleting(true)}
                            />
                        </RowActions>
                        <ReportIncidentDialog
                            service={service}
                            reach={reach}
                            open={isReporting}
                            onOpenChange={setIsReporting}
                        />
                        <DeleteServiceDialog service={service} open={isDeleting} onOpenChange={setIsDeleting} />
                    </div>
                )}
            </div>

            <p className="mt-3 max-w-2xl text-sm text-muted-foreground">
                {service.cause ? (
                    <>
                        <span className="font-medium text-foreground">
                            {t(`services.because.${service.status === 'down' ? 'down' : 'degraded'}`)}{' '}
                            <Link href={`/services/${service.cause.id}`} className="underline underline-offset-4">
                                {service.cause.name}
                            </Link>
                            .{' '}
                        </span>
                        {t(`services.becauseExplain.${service.status === 'down' ? 'down' : 'degraded'}`)}
                        {cause && ` ${cause}`}
                    </>
                ) : (
                    <>
                        {cause && <span className="font-medium text-foreground">{cause} </span>}
                        {t(isAsReported ? 'services.explain.reported' : `services.explain.${service.status}`)}
                    </>
                )}
            </p>

            <dl className="mt-6 grid gap-3 sm:grid-cols-2 lg:grid-cols-4">
                <Stat
                    label={t('services.stats.uptime')}
                    value={formatUptime(service.uptime)}
                    detail={isNew && t('services.stats.since', { date: formatDay(service.measured_since) })}
                />
                <Stat
                    label={t('services.stats.working')}
                    value={t('services.stats.workingValue', { working, total })}
                />
                <Stat label={t('services.stats.incidents')} value={String(incidents.length)} />
                <Stat
                    label={t('services.stats.roles')}
                    value={t('services.stats.workingValue', { working: healthyRoles, total: service.roles.length })}
                />
            </dl>

            {service.muted_at && (
                <p className="mt-4 flex items-start gap-2 rounded-xl border bg-card px-4 py-3 text-sm text-muted-foreground">
                    <BellOff className="mt-0.5 size-4 shrink-0" />
                    <span>
                        {t('services.mutedSince')} <Time value={service.muted_at} />. {t('services.mutedExplain')}
                    </span>
                </p>
            )}

            {withoutMargin.length > 0 && service.status !== 'down' && (
                <p className="mt-4 flex items-start gap-2 rounded-xl border border-status-degraded/40 bg-status-degraded/10 px-4 py-3 text-sm">
                    <TriangleAlert className="mt-0.5 size-4 shrink-0 text-status-degraded" />
                    {t('services.noMargin', { roles: withoutMargin.map((role) => role.name).join(', ') })}
                </p>
            )}

            {service.environments.length > 1 && (
                <p className="mt-4 flex items-start gap-2 rounded-xl border border-status-degraded/40 bg-status-degraded/10 px-4 py-3 text-sm">
                    <TriangleAlert className="mt-0.5 size-4 shrink-0 text-status-degraded" />
                    {t('services.form.mixedEnvironments', { names: service.environments.join(', ') })}
                </p>
            )}

            <section className="mt-6">
                <h2 className="mb-2 text-xs font-medium tracking-wide text-subtle uppercase">{t('services.chain')}</h2>
                <RoleChain roles={service.roles} />
            </section>

            {incidents.length > 0 && (
                <section className="mt-6">
                    <h2 className="mb-2 text-xs font-medium tracking-wide text-subtle uppercase">
                        {t('services.stats.incidents')}
                    </h2>
                    <ul className="divide-y rounded-xl border bg-card">
                        {incidents.map((incident) => (
                            <li key={incident.id} className="flex flex-wrap items-baseline gap-x-3 px-5 py-3 text-sm">
                                <Link href={`/incidents/${incident.id}`} className="font-medium hover:underline">
                                    {incident.monitor ?? incident.service}
                                </Link>
                                {incident.cause && (
                                    <span className="min-w-0 truncate text-muted-foreground">{incident.cause}</span>
                                )}
                                <Time
                                    value={incident.started_at}
                                    format="relative"
                                    className="ml-auto text-xs text-muted-foreground"
                                />
                            </li>
                        ))}
                    </ul>
                </section>
            )}

            <section className="mt-6">
                <h2 className="mb-2 text-xs font-medium tracking-wide text-subtle uppercase">
                    {t('services.form.roles')}
                </h2>
                <ul className="divide-y rounded-xl border bg-card">
                    {service.roles.map((role) => (
                        <RoleDetail key={role.id} role={role} />
                    ))}
                </ul>
            </section>

            {(service.depends_on.length > 0 || service.used_by.length > 0) && (
                <div className="mt-6 grid gap-6 sm:grid-cols-2">
                    <Neighbours
                        title={t('services.dependencies.dependsOn')}
                        empty={t('services.dependencies.dependsOnNone')}
                        services={service.depends_on}
                    />
                    <Neighbours
                        title={t('services.dependencies.usedBy')}
                        empty={t('services.dependencies.usedByNone')}
                        services={service.used_by}
                    />
                </div>
            )}

            {activity && activity.length > 0 && (
                <section className="mt-6">
                    <h2 className="mb-2 text-xs font-medium tracking-wide text-subtle uppercase">
                        {t('services.activity')}
                    </h2>
                    <ul className="divide-y rounded-xl border bg-card">
                        {activity.map((entry) => (
                            <li
                                key={entry.id}
                                className="flex flex-wrap items-baseline gap-x-3 gap-y-1 px-5 py-3 text-sm"
                            >
                                <span>
                                    <LogSentence entry={entry} canOpen={false} />
                                </span>
                                <span className="text-xs text-muted-foreground">{entry.actor_name}</span>
                                <Time
                                    value={entry.created_at}
                                    className="ml-auto font-mono text-xs text-muted-foreground"
                                />
                            </li>
                        ))}
                    </ul>
                </section>
            )}
        </>
    );
}

Show.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;

function Neighbours({ title, empty, services }: { title: string; empty: string; services: ServiceNeighbour[] }) {
    return (
        <section>
            <h2 className="mb-2 text-xs font-medium tracking-wide text-subtle uppercase">{title}</h2>
            {services.length === 0 ? (
                <p className="rounded-xl border border-dashed px-5 py-3 text-sm text-muted-foreground">{empty}</p>
            ) : (
                <ul className="divide-y rounded-xl border bg-card">
                    {services.map((other) => (
                        <li key={other.id} className="flex items-center gap-3 px-5 py-3 text-sm">
                            <ServiceStatusDot status={other.status} />
                            <Link
                                href={`/services/${other.id}`}
                                className="min-w-0 truncate font-medium hover:underline"
                            >
                                {other.name}
                            </Link>
                            <span className="ml-auto shrink-0 font-mono text-xs text-muted-foreground">
                                {t(`services.dependencies.${other.impact}`)}
                            </span>
                        </li>
                    ))}
                </ul>
            )}
        </section>
    );
}
