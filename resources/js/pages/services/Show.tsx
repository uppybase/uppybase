import { Head, Link, router } from '@inertiajs/react';
import { ChevronLeft, Pause, Pencil, Play, TriangleAlert } from 'lucide-react';
import type { ReactNode } from 'react';

import { LogSentence } from '@/components/log-entry';
import { RoleChip, RoleDetail, hasNoMargin } from '@/components/service-roles';
import { ServiceStatusLabel } from '@/components/service-status';
import { Button } from '@/components/ui/button';
import { useIsAdmin } from '@/hooks/use-is-admin';
import { useLive } from '@/hooks/use-live';
import { AppLayout } from '@/layouts/app-layout';
import { formatDateTime } from '@/lib/format';
import { t } from '@/lib/i18n';
import type { LogEntry } from '@/types';
import type { ServiceSummary } from '@/types/services';

interface Props {
    service: ServiceSummary;
    /** `null` for viewers, who cannot read the log. */
    activity: LogEntry[] | null;
}

export default function Show({ service, activity }: Props) {
    useLive(['service']);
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
                        {service.paused ? (
                            <Button
                                variant="outline"
                                size="sm"
                                onClick={() => router.delete(`${url}/pause`, { preserveScroll: true })}
                            >
                                <Play /> {t('services.resume')}
                            </Button>
                        ) : (
                            <Button
                                variant="outline"
                                size="sm"
                                onClick={() => router.post(`${url}/pause`, {}, { preserveScroll: true })}
                            >
                                <Pause /> {t('services.pause')}
                            </Button>
                        )}
                        <Button asChild size="sm" variant="outline">
                            <Link href={`${url}/edit`}>
                                <Pencil /> {t('services.edit')}
                            </Link>
                        </Button>
                    </div>
                )}
            </div>

            <p className="mt-3 max-w-2xl text-sm text-muted-foreground">{t(`services.explain.${service.status}`)}</p>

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

            <div className="mt-6 flex flex-wrap items-center gap-2">
                {service.roles.map((role) => (
                    <RoleChip key={role.id} role={role} />
                ))}
            </div>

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

Show.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;
