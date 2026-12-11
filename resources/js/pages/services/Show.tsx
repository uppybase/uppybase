import { Head, Link } from '@inertiajs/react';
import { ChevronLeft, Pencil, RefreshCw, TriangleAlert } from 'lucide-react';
import { useState, type ReactNode } from 'react';

import { LogSentence } from '@/components/log-entry';
import { RowActions } from '@/components/row-actions';
import { DeleteServiceDialog, ServiceMenuItems, checkNow } from '@/components/service-actions';
import { RoleChain, RoleDetail, causeText, hasNoMargin } from '@/components/service-roles';
import { ServiceStatusLabel } from '@/components/service-status';
import { Button } from '@/components/ui/button';
import { useIsAdmin } from '@/hooks/use-is-admin';
import { useLive } from '@/hooks/use-live';
import { AppLayout } from '@/layouts/app-layout';
import { formatDateTime, formatRelative } from '@/lib/format';
import { t } from '@/lib/i18n';
import type { LogEntry } from '@/types';
import type { ServiceSummary } from '@/types/services';

interface OpenIncident {
    id: string;
    monitor: string;
    started_at: string;
}

interface Props {
    service: ServiceSummary;
    /** The incidents still open on the service's monitors. */
    incidents: OpenIncident[];
    /** `null` for viewers, who cannot read the log. */
    activity: LogEntry[] | null;
}

export default function Show({ service, incidents, activity }: Props) {
    useLive(['service', 'incidents']);
    const [isDeleting, setIsDeleting] = useState(false);
    const cause = causeText(service);
    const working = service.roles.reduce((sum, role) => sum + role.working, 0);
    const total = service.roles.reduce((sum, role) => sum + role.total, 0);
    const healthyRoles = service.roles.filter((role) => role.status === 'up' || role.status === 'pending').length;
    const isAdmin = useIsAdmin();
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
                        {service.group && <span className="text-sm text-muted-foreground">{service.group}</span>}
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
                            <ServiceMenuItems service={service} onPage onDelete={() => setIsDeleting(true)} />
                        </RowActions>
                        <DeleteServiceDialog service={service} open={isDeleting} onOpenChange={setIsDeleting} />
                    </div>
                )}
            </div>

            <p className="mt-3 max-w-2xl text-sm text-muted-foreground">
                {cause && <span className="font-medium text-foreground">{cause} </span>}
                {t(`services.explain.${service.status}`)}
            </p>

            <dl className="mt-6 grid gap-3 sm:grid-cols-3">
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
                                    {incident.monitor}
                                </Link>
                                <time dateTime={incident.started_at} className="ml-auto text-xs text-muted-foreground">
                                    {formatRelative(incident.started_at)}
                                </time>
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
                                <time
                                    dateTime={entry.created_at}
                                    className="ml-auto font-mono text-xs text-muted-foreground"
                                >
                                    {formatDateTime(entry.created_at)}
                                </time>
                            </li>
                        ))}
                    </ul>
                </section>
            )}
        </>
    );
}

function Stat({ label, value, detail }: { label: string; value: string; detail?: string }) {
    return (
        <div className="rounded-xl border bg-card px-5 py-4">
            <dt className="text-xs font-medium tracking-wide text-subtle uppercase">{label}</dt>
            <dd className="mt-1 flex flex-wrap items-baseline gap-x-2 gap-y-0.5">
                <span className="font-mono text-xl font-medium whitespace-nowrap tabular-nums">{value}</span>
                {detail && <span className="text-xs text-muted-foreground">{detail}</span>}
            </dd>
        </div>
    );
}

Show.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;
